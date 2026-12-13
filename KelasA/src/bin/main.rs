#![no_std]
#![no_main]

extern crate alloc;

// ============================================================================
// ESP32-S3 -> Wi-Fi -> DHCP -> DNS -> MQTT THINGSBOARD CLOUD
// ============================================================================
//
// Tiga task berjalan concurrent lewat Embassy executor:
//   - net_task         : network stack (Wi-Fi + DHCP), tidak pernah selesai.
//   - acquisition_task : menjalankan Acquisition::run_session() (logika ada di
//                        acquisition.rs): 300 sample, 1 Hz, deadline tetap.
//                        Gas: dummy atau ADS1115 (lihat GasSource di main()).
//                        Suhu/RH: DHT22 chamber (+ ambient sebagai cadangan).
//                        Mengirim measurement_id + data_mode SEKALI ke
//                        mqtt_task lewat SESSION_INFO sebelum sesi mulai.
//   - mqtt_task        : resolve DNS mqtt.thingsboard.cloud, connect TCP,
//                        MQTT CONNECT dengan Access Token sebagai username,
//                        tunggu SESSION_INFO sekali, lalu publish tiap
//                        Sample dari Channel ke v1/devices/me/telemetry
//                        (QoS 0), menyertakan measurement_id + data_mode.
//
// OTA (src/ota.rs + src/ota_core.rs): SEKALI per boot, di dalam mqtt_task tepat setelah
// MQTT CONNECT berhasil dan SEBELUM sesi akuisisi dimulai. Memakai koneksi MQTT yang sama
// (tidak ada koneksi kedua). acquisition_task menunggu OTA_GATE supaya update/reboot tidak
// memotong pengukuran 300 sample.
//
// TinyML (src/tinyml): fitur disuap per detik di Acquisition::run_session();
// setelah sesi selesai acquisition_task menjalankan inference SEKALI dan
// mengirim JSON hasilnya lewat ML_RESULT. mqtt_task mem-publish JSON itu
// sebagai pesan TERPISAH (bukan field tambahan di payload per-sample).

use core::sync::atomic::{AtomicU32, Ordering};

use embassy_executor::Spawner;
use embassy_mqtt_lite::{ConnectOptions, MqttClient};
use embassy_net::dns::DnsQueryType;
use embassy_net::tcp::TcpSocket;
use embassy_net::{Config as NetConfig, IpAddress, Runner, StackResources};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer, with_timeout};

use esp_hal::Blocking;
use esp_hal::clock::CpuClock;
use esp_hal::gpio::Flex;
use esp_hal::i2c::master::I2c;
use esp_hal::interrupt::software::SoftwareInterruptControl;
use esp_hal::rng::Rng;
use esp_hal::timer::timg::TimerGroup;

use esp_println::println;

use esp_radio::wifi::sta::StationConfig;
use esp_radio::wifi::{self, Config as WifiConfig};

use esp32s3_test::acquisition::{
    Acquisition, CoffeeIdKind, DataMode, GasSource, MeasurementIdString, MeasurementMetadata,
    MeasurementSample, SessionConfig, build_json_payload, build_measurement_id,
};

use esp32s3_test::tinyml::inference::classify_session;
use esp32s3_test::tinyml::model_params::MODEL;
use esp32s3_test::tinyml::telemetry::write_ml_json;

use esp32s3_test::drivers::dht22::Dht22;
use esp32s3_test::ota::{OtaDevice, Outcome};

use esp_storage::FlashStorage;
use esp32s3_test::provisioning::load_credentials;

use heapless::String as HString;
use static_cell::StaticCell;
use alloc::string::ToString;

// ============================================================================
// KONFIGURASI
// ============================================================================

use esp32s3_test::config::{
    AZURE_DEVICE_ID, AZURE_DEVICE_KEY, AZURE_IOT_HOST, AZURE_SAS_TOKEN_TTL_SECS,
    BASE_EPOCH_TIMESTAMP, TB_ACCESS_TOKEN, WIFI_NETWORKS,
};
use esp32s3_test::azure::{run_auth_self_test, SasTokenManager};

// ThingsBoard Cloud. Hostname di-resolve via DNS setiap kali (re)connect.
const TB_HOST: &str = "mqtt.thingsboard.cloud";
const TB_PORT: u16 = 1883;
const TB_TOPIC: &str = "v1/devices/me/telemetry";
const MQTT_CLIENT_ID: &str = "esp32s3-coffee-enose";

/// Tipe bus I2C untuk ADS1115 (dipakai walau mode gas masih Dummy).
type GasI2c = I2c<'static, Blocking>;

// ============================================================================
// CHANNEL + SESSION INFO
// ============================================================================

// acquisition_task (producer) -> mqtt_task (consumer). Satu entri per sample.
// Kapasitas ditingkatkan ke 128 sampel (toleransi buffering >2 menit gangguan jaringan)
// dengan alokasi RAM hanya ~12 kB.
static SAMPLE_CHANNEL: Channel<CriticalSectionRawMutex, MeasurementSample, 128> = Channel::new();

/// Identitas sesi (measurement_id + data_mode), dikirim SEKALI oleh
/// acquisition_task di awal sesi (sebelum run_session dipanggil), dibaca
/// SEKALI oleh mqtt_task sebelum masuk publish loop. `Signal` (bukan
/// `Channel`) dipakai karena nilainya konstan sepanjang sesi -- bukan
/// aliran data per-sample.
struct SessionInfo {
    measurement_id: MeasurementIdString,
    data_mode: &'static str,
}

static SESSION_INFO: Signal<CriticalSectionRawMutex, SessionInfo> = Signal::new();

/// JSON hasil TinyML (satu per sesi), dibangun acquisition_task setelah sesi
/// selesai, dipublish mqtt_task. Maks 256 byte (batas buffer, bukan batas paket).
type MlJson = HString<256>;
static ML_RESULT: Signal<CriticalSectionRawMutex, MlJson> = Signal::new();

// ============================================================================
// OTA GATE
// ============================================================================

// Fase OTA di boot ini. Diubah dengan compare_exchange supaya mqtt_task dan
// acquisition_task tidak pernah sama-sama "menang":
//   PENDING -> RUNNING : mqtt_task mulai memeriksa/mengunduh (acquisition harus menunggu)
//   PENDING -> DONE    : acquisition menyerah menunggu (jaringan tidak ada); OTA dimatikan
//   RUNNING -> DONE    : pemeriksaan selesai/gagal tanpa reboot
const OTA_PENDING: u32 = 0;
const OTA_RUNNING: u32 = 1;
const OTA_DONE: u32 = 2;
static OTA_PHASE: AtomicU32 = AtomicU32::new(OTA_PENDING);

/// Dibunyikan mqtt_task saat keputusan OTA sudah final (tidak ada update / gagal).
static OTA_GATE: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// Lama acquisition menunggu koneksi MQTT + pemeriksaan OTA sebelum memulai sesi tanpa OTA.
/// Hanya berlaku selama fase PENDING; unduhan yang sedang berjalan (RUNNING) selalu ditunggu.
const OTA_GATE_TIMEOUT_S: u64 = 30;

// ============================================================================
// PANIC HANDLER
// ============================================================================

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

esp_bootloader_esp_idf::esp_app_desc!();

// ============================================================================
// MAIN
// ============================================================================

#[esp_rtos::main]
async fn main(spawner: Spawner) {
    println!("*** FIRMWARE V3 ***");
    // 1. ESP HAL INIT
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    // ------------------------------------------------------------------------
    // DHT22 #1 chamber = GPIO10 (dataset utama)
    // Catatan: DHT22 ambient (GPIO11) belum tersedia secara fisik,
    // sehingga jangan diinisialisasi atau dianggap terpasang.
    // ------------------------------------------------------------------------
    let dht22_chamber = Dht22::new(Flex::new(peripherals.GPIO10));

    // ------------------------------------------------------------------------
    // SUMBER GAS (PILIHAN EKSPLISIT: DUMMY ATAU HARDWARE ADS1115)
    // ------------------------------------------------------------------------
    // Konfigurasi pin I2C terencana (mudah diubah jika pin final berbeda):
    //   SDA: GPIO8, SCL: GPIO9
    // Alamat ADS1115 (Unit Kanan #1 @ 0x48, Unit Kiri #2 @ 0x49):
    //   First (0x48):  MQ-6 (A0),   MQ-135 (A1), MQ-7 (A2),    MQ-3 (A3)
    //   Second (0x49): TGS2602 (A0), TGS2620 (A1), TGS2611 (A2), TGS2600 (A3)
    // Mode dummy (USE_HARDWARE_GAS = false): TIDAK ada transaksi I2C.
    // Mode hardware (USE_HARDWARE_GAS = true): inisialisasi I2C0 dan baca ADC fisik.
    const USE_HARDWARE_GAS: bool = false;
    const ADS1115_ADDR_FIRST: u8 = 0x48;
    const ADS1115_ADDR_SECOND: u8 = 0x49;
    const I2C_FREQ_KHZ: u32 = 100;

    let gas_source: GasSource<GasI2c> = if USE_HARDWARE_GAS {
        let i2c = I2c::new(
            peripherals.I2C0,
            esp_hal::i2c::master::Config::default()
                .with_frequency(esp_hal::time::Rate::from_khz(I2C_FREQ_KHZ)),
        )
        .expect("Gagal inisialisasi I2C0")
        .with_sda(peripherals.GPIO8)
        .with_scl(peripherals.GPIO9);
        GasSource::hardware(i2c, ADS1115_ADDR_FIRST, ADS1115_ADDR_SECOND)
    } else {
        GasSource::Dummy
    };

    let acquisition = Acquisition::new(gas_source, Some(dht22_chamber));

    // 2. HEAP ALLOCATOR
    esp_alloc::heap_allocator!(size: 72 * 1024);

   // 2A. FLASH STORAGE + NVS WIFI CREDENTIALS
   // FLASH dibuat satu kali dan dipakai bersama untuk NVS dan OTA.
   let mut flash_storage = FlashStorage::new(peripherals.FLASH);

   let saved_credentials = load_credentials(&mut flash_storage);

   match &saved_credentials {
    Some((ssid, _)) => {
        println!("NVS: kredensial Wi-Fi ditemukan untuk SSID: {}", ssid.as_str());
    }
    None => {
        println!("NVS: kredensial Wi-Fi tidak ditemukan. Menggunakan fallback.");
    }
}

    // ========================================================================
    // TAHAP 1: VERIFIKASI AZURE IOT HUB AUTH & SAS TOKEN
    // ========================================================================
    run_auth_self_test();

    println!("Azure Hub Host : {}", AZURE_IOT_HOST);
    println!("Azure Device ID: {}", AZURE_DEVICE_ID);
    println!("Base Epoch Ref : {}", BASE_EPOCH_TIMESTAMP);
    println!("Token TTL Secs : {}", AZURE_SAS_TOKEN_TTL_SECS);

    match SasTokenManager::new(
        AZURE_IOT_HOST,
        AZURE_DEVICE_ID,
        AZURE_DEVICE_KEY,
        BASE_EPOCH_TIMESTAMP,
        AZURE_SAS_TOKEN_TTL_SECS,
    ) {
        Ok(token_mgr) => {
            println!(
                "SAS Token status: GENERATED_OK (expires at epoch: {})",
                token_mgr.expiry_epoch_s()
            );
            println!("Azure Username  : {}", token_mgr.username());
            // Catatan Keamanan: Kredensial rahasia (device key / token lengkap)
            // TIDAK dicetak ke serial log.
        }
        Err(e) => {
            println!("Gagal menghasilkan SAS Token awal: {:?}", e);
        }
    }

    // 3. TIMER GROUP + 4. SOFTWARE INTERRUPT CONTROL
    let timg0 = TimerGroup::new(peripherals.TIMG0);
    let sw_interrupt = SoftwareInterruptControl::new(peripherals.SW_INTERRUPT);

    // 5. ESP-RTOS START
    esp_rtos::start(timg0.timer0, sw_interrupt.software_interrupt0);

    // 6. WIFI NEW
    let (mut controller, interfaces) =
        wifi::new(peripherals.WIFI, Default::default()).expect("Gagal inisialisasi radio Wi-Fi");

    println!("Wi-Fi controller initialized");

    // Seed acak untuk stack IP (bukan untuk keamanan kriptografis).
    let rng = Rng::new();
    let net_seed = ((rng.random() as u64) << 32) | rng.random() as u64;

    // 8. EMBASSY-NET STACK (3 slot: DHCP + DNS + TCP)
    let net_config = NetConfig::dhcpv4(Default::default());

    static RESOURCES: StaticCell<StackResources<4>> = StaticCell::new();

    let (stack, runner) = embassy_net::new(
        interfaces.station,
        net_config,
        RESOURCES.init(StackResources::new()),
        net_seed,
    );

    // 9. NET TASK
    spawner.spawn(net_task(runner).expect("Gagal membuat net_task"));

    
    // 7. WIFI CREDENTIALS + MULTI-NETWORK FALLBACK
    // Prioritas:
    // 1. Kredensial dari NVS.
    // 2. Daftar WIFI_NETWORKS dari config.rs.

    let mut connected_ssid: Option<HString<32>> = None;

    // --------------------------------------------------------
    // PRIORITAS 1: COBA KREDENSIAL DARI NVS
    // --------------------------------------------------------
    if let Some((saved_ssid, saved_password)) = saved_credentials.as_ref() {
        println!("Mencoba Wi-Fi dari NVS...");

        if try_wifi_network(
            &mut controller,
            saved_ssid.as_str(),
            saved_password.as_str(),
        )
        .await
        {
            connected_ssid = Some(saved_ssid.clone());
            println!("Wi-Fi NVS berhasil digunakan.");
        } else {
            println!("Wi-Fi NVS gagal. Beralih ke jaringan fallback.");
        }
    }

    // --------------------------------------------------------
    // PRIORITAS 2: WIFI_NETWORKS DARI CONFIG.RS
    // --------------------------------------------------------
    if connected_ssid.is_none() {
        for (index, &(ssid, password)) in WIFI_NETWORKS.iter().enumerate() {
            println!(
                "Fallback Wi-Fi {}/{}",
                index + 1,
                WIFI_NETWORKS.len()
            );

            if try_wifi_network(&mut controller, ssid, password).await {
                match HString::<32>::try_from(ssid) {
                    Ok(value) => {
                        connected_ssid = Some(value);
                        break;
                    }
                    Err(_) => {
                        println!("SSID melebihi kapasitas 32 karakter.");
                    }
                }
            }
        }
    }

    // --------------------------------------------------------
    // RETRY JIKA SELURUH JARINGAN GAGAL
    // --------------------------------------------------------
    while connected_ssid.is_none() {
        println!("Semua Wi-Fi gagal. Retry dalam 15 detik...");
        Timer::after(Duration::from_secs(15)).await;

        // Coba kembali NVS.
        if let Some((saved_ssid, saved_password)) = saved_credentials.as_ref() {
            if try_wifi_network(
                &mut controller,
                saved_ssid.as_str(),
                saved_password.as_str(),
            )
            .await
            {
                connected_ssid = Some(saved_ssid.clone());
                continue;
            }
        }

        // Coba kembali seluruh jaringan fallback.
        for (index, &(ssid, password)) in WIFI_NETWORKS.iter().enumerate() {
            println!(
                "Retry fallback Wi-Fi {}/{}",
                index + 1,
                WIFI_NETWORKS.len()
            );

            if try_wifi_network(&mut controller, ssid, password).await {
                match HString::<32>::try_from(ssid) {
                    Ok(value) => {
                        connected_ssid = Some(value);
                        break;
                    }
                    Err(_) => {
                        println!("SSID melebihi kapasitas 32 karakter.");
                    }
                }
            }
        }
    }

    let wifi_ssid =
        connected_ssid.expect("Wi-Fi harus berhasil sebelum lanjut");

    println!("Wi-Fi connected: {}", wifi_ssid.as_str());


    // 11. DHCP
    println!("Menunggu DHCP...");
    stack.wait_config_up().await;

    // 12. IP
    let ip_config = stack.config_v4().expect("config_v4 kosong setelah DHCP");

    println!("IP address: {}", ip_config.address.address());
    println!("DHCP OK");

    // Jam asli dari internet, dipakai nanti untuk SAS token Azure.
    match esp32s3_test::sntp::waktu_unix(stack).await {
        Some(t) => println!("SNTP OK, waktu Unix: {}", t),
        None => println!("SNTP GAGAL"),
    }

    // 13. MQTT TASK + 14. ACQUISITION TASK
    spawner.spawn(
        mqtt_task(stack, flash_storage)
            .expect("Gagal membuat mqtt_task")
    );

    spawner.spawn(acquisition_task(acquisition).expect("Gagal membuat acquisition_task"));

    // 15. IDLE
    loop {
        Timer::after(Duration::from_secs(3600)).await;
    }
}

// Coba satu access point. set_config() mengganti konfigurasi station sebelum
// connect_async() dijalankan. Mengembalikan true hanya jika koneksi berhasil.
async fn try_wifi_network(
    controller: &mut esp_radio::wifi::WifiController<'_>,
    ssid: &str,
    password: &str,
) -> bool {
    println!("Menghubungkan ke Wi-Fi: {}", ssid);

    let station_config = WifiConfig::Station(
        StationConfig::default()
            .with_ssid(ssid.to_string())
            .with_password(password.to_string()),
    );

    if let Err(error) = controller.set_config(&station_config) {
        println!("Gagal menerapkan konfigurasi Wi-Fi {}: {:?}", ssid, error);
        return false;
    }

    match controller.connect_async().await {
        Ok(_) => {
            println!("Berhasil terhubung ke Wi-Fi: {}", ssid);
            true
        }
        Err(error) => {
            println!("Gagal terhubung ke Wi-Fi {}: {:?}", ssid, error);
            false
        }
    }
}

// ============================================================================
// NETWORK TASK
// ============================================================================

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, esp_radio::wifi::Interface<'static>>) -> ! {
    runner.run().await;
}

// ============================================================================
// ACQUISITION TASK
// ============================================================================

/// Seluruh logika (timing deadline 1 Hz, 300 sample, pembacaan sensor,
/// penanganan error) ada di `Acquisition::run_session()` (acquisition.rs).
#[embassy_executor::task]
async fn acquisition_task(mut acquisition: Acquisition<GasI2c>) {
    // Tunggu keputusan OTA (maks OTA_GATE_TIMEOUT_S bila jaringan/cloud tidak tersedia).
    // Sesi tidak boleh dimulai sebelum itu: update menulis flash dan me-reboot perangkat.
    loop {
        match with_timeout(Duration::from_secs(OTA_GATE_TIMEOUT_S), OTA_GATE.wait()).await {
            Ok(()) => break,
            Err(_) => match OTA_PHASE.compare_exchange(
                OTA_PENDING,
                OTA_DONE,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    println!("OTA: cloud tidak terjangkau dalam {} s -- sesi dimulai tanpa OTA", OTA_GATE_TIMEOUT_S);
                    break;
                }
                Err(OTA_RUNNING) => continue, // unduhan berjalan: tunggu sampai selesai/reboot
                Err(_) => break,
            },
        }
    }

    let config = SessionConfig {
        heating_s: 0,
        duration_s: 300,
        fs_hz: 1.0,
        ..SessionConfig::default()
    };

    // Validasi SEBELUM membangun metadata/mengirim SESSION_INFO. Dipakai
    // sample_period_ms() (BUKAN validate() saja) karena sample_period_ms()
    // memanggil validate() lebih dulu LALU mengecek PeriodOverflow --
    // kasus yang lolos validate() tapi tetap gagal dihitung periodenya
    // (fs_hz valid tapi ekstrem kecil). Kalau dicek pakai validate() saja,
    // celah itu baru ketahuan di dalam run_session(), padahal SESSION_INFO
    // sudah kadung dikirim ke mqtt_task.
    if let Err(e) = config.sample_period_ms() {
        println!();
        println!("=== SESSION TIDAK DIMULAI ===");
        println!("SessionConfig tidak valid: {:?}", e);
        println!("Acquisition idle -- perbaiki SessionConfig lalu reboot/reflash.");
        loop {
            Timer::after(Duration::from_secs(3600)).await;
        }
    }

    // Identitas sesi contoh. Ganti sesuai eksperimen yang sebenarnya.
    // heating_s/duration_s/fs_hz/pga_fsr_v/divider_ratio diambil LANGSUNG
    // dari `config` (bukan diketik ulang) supaya metadata tidak pernah
    // bisa berbeda dari config yang benar-benar dipakai run_session().
    let metadata = MeasurementMetadata {
        measurement_id: build_measurement_id(3, 2, CoffeeIdKind::Coffee, 7, 4, 1),
        daq_id: 3,
        batch_id: 2,
        group_id: HString::<16>::try_from("G01").unwrap(),
        coffee_id: HString::<16>::try_from("C07").unwrap(),
        species: HString::<32>::try_from("UNKNOWN").unwrap(),
        bean_state: HString::<32>::try_from("UNKNOWN").unwrap(),
        aliquot_id: 4,
        mass_g: None,
        timestamp: HString::<32>::try_from("PENDING_HOST_TS").unwrap(),
        temperature: None,
        humidity: None,
        room_temp_room_rh: HString::<32>::try_from("UNKNOWN").unwrap(),
        // Pemanasan FISIK (di luar firmware), dalam menit, sesuai arahan
        // dosen -- INFORMASIONAL SAJA, dicatat manual, BUKAN diukur atau
        // dijalankan oleh firmware. TIDAK berkaitan dengan config.heating_s
        // (sekarang 0, artinya firmware tidak melakukan delay pemanasan
        // internal apa pun -- lihat juga dokumentasi SessionConfig).
        warmup_min: 5.0,
        interval_min: 0.0,
        run_order: 1,
        heating_s: config.heating_s,
        duration_s: config.duration_s,
        fs_hz: config.fs_hz,
        pga_fsr_v: config.pga_fsr_v,
        divider_ratio: config.divider_ratio,
        protocol_ver: HString::<16>::try_from("v1").unwrap(),
        operator: HString::<32>::try_from("UNKNOWN").unwrap(),
        qc_flag: HString::<16>::try_from("PENDING").unwrap(),
        notes: HString::<64>::new(),
    };

    // Kirim identitas sesi ke mqtt_task SEKALI, sebelum sesi mulai.
    SESSION_INFO.signal(SessionInfo {
        measurement_id: metadata.measurement_id.clone(),
        data_mode: acquisition.data_mode().as_str(),
    });

    match acquisition
        .run_session(&metadata, config, &SAMPLE_CHANNEL)
        .await
    {
        Ok(()) => {
            println!();
            println!("=== SESSION COMPLETE ===");
            println!(
                "Measurement_ID: {} -- {} sample terkirim ke channel.",
                metadata.measurement_id, config.duration_s
            );

            // ---- TinyML: inference SEKALI setelah sesi selesai (tidak mengganggu
            // timing sampling karena sampling sudah berhenti).
            let data_mode = acquisition.data_mode();
            let outcome = classify_session(
                acquisition.session_features(),
                &MODEL,
                data_mode == DataMode::Dummy,
            );
            match outcome.prediction {
                Some(p) => println!(
                    "ML: status={} class={} score={:.4}",
                    outcome.status.as_str(),
                    p.label,
                    p.score
                ),
                None => println!(
                    "ML: status={} (TIDAK ada prediksi)",
                    outcome.status.as_str()
                ),
            }
            if data_mode == DataMode::Dummy {
                println!("ML: data DUMMY -- hasil hanya uji integrasi, BUKAN klasifikasi aroma.");
            }

            let mut ml_json: MlJson = HString::new();
            match write_ml_json(
                &mut ml_json,
                metadata.measurement_id.as_str(),
                data_mode.as_str(),
                &MODEL,
                &outcome,
                acquisition.session_frames(),
            ) {
                Ok(()) => ML_RESULT.signal(ml_json),
                Err(_) => println!("ML: JSON melebihi buffer -- tidak dikirim"),
            }
        }
        Err(e) => {
            // Secara praktis tidak akan tercapai: config sudah lolos
            // sample_period_ms() di atas, dan run_session() memanggil
            // fungsi murni yang sama terhadap config yang sama persis.
            // Ditangani untuk kelengkapan, bukan jalur yang diharapkan.
            println!();
            println!("=== SESSION GAGAL: konfigurasi tidak valid: {:?} ===", e);
        }
    }

    println!();
    println!("Acquisition task selesai -- TIDAK otomatis mengulang sesi.");
    println!("Alasan: satu sesi terikat ke satu Aliquot/Coffee fisik; mengulang");
    println!("otomatis akan mengukur kondisi fisik yang sama berulang kali tanpa");
    println!("operator mengganti sampel. Belum ada mekanisme trigger (mis. RPC");
    println!("MQTT) untuk memulai sesi baru tanpa reboot.");
    println!("Untuk sesi berikutnya: reboot/reflash ESP32 dengan metadata baru.");

    loop {
        Timer::after(Duration::from_secs(60)).await;
        println!("[heartbeat] Acquisition idle, menunggu reboot untuk sesi baru.");
    }
}

// ============================================================================
// MQTT TASK
// ============================================================================

#[embassy_executor::task]
async fn mqtt_task(
    stack: embassy_net::Stack<'static>,
    flash_storage: FlashStorage<'static>,
) -> ! {
    println!();
    println!("=== MQTT TASK START ===");

    // Peripheral FLASH dipakai OTA (baca state otadata sekarang; tulis slot hanya saat update).
    let mut ota_dev = OtaDevice::new(flash_storage);

    // Identitas sesi baru ditunggu SETELAH pemeriksaan OTA (acquisition_task menunggu
    // OTA_GATE dulu, jadi SESSION_INFO baru dikirim sesudahnya).
    let mut session_info: Option<SessionInfo> = None;

    let mut json_buf: HString<384> = HString::new();
    let mut pending: Option<MeasurementSample> = None;
    let mut pending_retries: u8 = 0;
    let mut pending_ml: Option<MlJson> = None;
    let mut ml_retries: u8 = 0;

    loop {
        println!();
        println!("DNS resolving {}...", TB_HOST);

        let resolved = match stack.dns_query(TB_HOST, DnsQueryType::A).await {
            Ok(addrs) => addrs,
            Err(e) => {
                println!("DNS resolve gagal: {:?} -- coba lagi dalam 3 detik", e);
                Timer::after(Duration::from_secs(3)).await;
                continue;
            }
        };

        let broker_addr: IpAddress = match resolved.first() {
            Some(addr) => *addr,
            None => {
                println!(
                    "DNS resolve tidak mengembalikan alamat apa pun -- coba lagi dalam 3 detik"
                );
                Timer::after(Duration::from_secs(3)).await;
                continue;
            }
        };

        println!("DNS resolved");
        println!("Connecting to ThingsBoard...");

        // rx 4 KiB: chunk firmware OTA berukuran 4 KiB (lebih besar = unduhan lebih cepat).
        let mut rx_buffer = [0u8; 4096];
        let mut tx_buffer = [0u8; 2048];

        let mut socket = TcpSocket::new(stack, &mut rx_buffer, &mut tx_buffer);
        socket.set_timeout(Some(Duration::from_secs(10)));

        if let Err(e) = socket.connect((broker_addr, TB_PORT)).await {
            println!("MQTT TCP connect gagal: {:?} -- coba lagi dalam 3 detik", e);
            Timer::after(Duration::from_secs(3)).await;
            continue;
        }

        println!("MQTT TCP connected");

        let mut client = MqttClient::new(&mut socket);

        let connect_options = ConnectOptions {
            username: Some(TB_ACCESS_TOKEN),
            password: None,
            last_will: None,
        };

        if let Err(e) = client
            .connect_with_options(MQTT_CLIENT_ID, 60, &connect_options)
            .await
        {
            println!("MQTT CONNECT gagal: {:?} -- coba lagi dalam 3 detik", e);
            Timer::after(Duration::from_secs(3)).await;
            continue;
        }

        println!("MQTT connected");

        // ---- OTA: SEKALI per boot, hanya selama fase PENDING (sebelum sesi akuisisi) ----
        if OTA_PHASE
            .compare_exchange(OTA_PENDING, OTA_RUNNING, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            println!("OTA: memeriksa firmware di ThingsBoard...");
            let rid = (embassy_time::Instant::now().as_millis() % 1_000_000) as u32 + 1;
            // Bila ada update: fungsi ini mengunduh, memverifikasi, mengaktifkan slot, lalu
            // reboot (tidak kembali). Bila tidak ada / gagal: kembali ke sini.
            let outcome = ota_dev.check_and_update(&mut client, rid).await;
            OTA_PHASE.store(OTA_DONE, Ordering::Release);
            OTA_GATE.signal(());
            if let Outcome::Failed(e) = outcome {
                println!("OTA: tidak ada pembaruan ({}). Melanjutkan operasi normal.", e.as_str());
                if e.connection_suspect() {
                    // Aliran MQTT mungkin tidak sinkron (receive() tidak aman dibatalkan):
                    // sambung ulang. OTA tidak diulang di boot yang sama.
                    Timer::after(Duration::from_secs(3)).await;
                    continue;
                }
            }
        }

        if session_info.is_none() {
            println!("Menunggu session info (measurement_id/data_mode) dari acquisition_task...");
            let info = SESSION_INFO.wait().await;
            println!(
                "Session info diterima: measurement_id={}, data_mode={}",
                info.measurement_id, info.data_mode
            );
            session_info = Some(info);
        }
        let Some(session_info) = session_info.as_ref() else {
            continue;
        };

        loop {
            let sample = match pending.take() {
                Some(s) => s,
                None => match with_timeout(Duration::from_secs(2), SAMPLE_CHANNEL.receive()).await {
                    Ok(s) => s,
                    Err(_) => {
                        // Channel kosong >= 2 detik: kirim laporan ML (jika ada).
                        // Sengaja menunggu channel kosong supaya laporan tidak
                        // mendahului sample terakhir sesi.
                        if pending_ml.is_none() {
                            pending_ml = ML_RESULT.try_take();
                        }
                        if let Some(ml) = pending_ml.take() {
                            println!("MQTT ML PAYLOAD: {}", ml.as_str());
                            let res = client.publish(TB_TOPIC, ml.as_bytes()).await;
                            match res {
                                Ok(()) => {
                                    ml_retries = 0;
                                    println!("MQTT publish ML OK");
                                }
                                Err(e) => {
                                    println!("MQTT publish ML gagal: {:?} -- reconnect", e);
                                    if ml_retries < 1 {
                                        ml_retries += 1;
                                        pending_ml = Some(ml);
                                    } else {
                                        ml_retries = 0;
                                        println!("Laporan ML dibuang setelah 1x retry");
                                    }
                                    break;
                                }
                            }
                        }
                        continue;
                    }
                },
            };
            let t_s = sample.t_s;

            if build_json_payload(
                &sample,
                session_info.measurement_id.as_str(),
                session_info.data_mode,
                &mut json_buf,
            )
            .is_err()
            {
                println!("Gagal membangun payload JSON untuk sample={}", t_s);
                continue;
            }

            println!("MQTT PAYLOAD: {}", json_buf.as_str());

            match client.publish(TB_TOPIC, json_buf.as_bytes()).await {
                Ok(()) => {
                    pending_retries = 0;
                    println!("MQTT publish OK: sample={}", t_s);
                }
                Err(e) => {
                    println!("MQTT publish gagal (sample={}): {:?} -- reconnect", t_s, e);
                    // Coba SEKALI lagi setelah reconnect; setelah itu dibuang
                    // supaya sampel yang selalu gagal tidak diulang selamanya.
                    if pending_retries < 1 {
                        pending_retries += 1;
                        pending = Some(sample);
                    } else {
                        pending_retries = 0;
                        println!("sample={} dibuang setelah 1x retry", t_s);
                    }
                    break;
                }
            }
        }

        Timer::after(Duration::from_secs(3)).await;
    }
}
