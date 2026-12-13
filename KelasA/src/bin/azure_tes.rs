// Tes sambungan papan -> Azure IoT Hub: Wi-Fi -> SNTP -> TLS 1.2 -> MQTT -> 5 pesan health.
// Terpisah dari main.rs. Jalankan: cargo +esp run --release --bin azure_tes
#![no_std]
#![no_main]

extern crate alloc;

use alloc::string::ToString;
use alloc::vec::Vec;
use core::convert::Infallible;
use core::ffi::CStr;
use core::fmt::Write as _;

use embassy_executor::Spawner;
use embassy_net::dns::DnsQueryType;
use embassy_net::tcp::TcpSocket;
use embassy_net::{Config as NetConfig, Runner, StackResources};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use embedded_io_async::{Read, Write};

use esp_hal::clock::CpuClock;
use esp_hal::interrupt::software::SoftwareInterruptControl;
use esp_hal::rng::Rng;
use esp_hal::timer::timg::TimerGroup;
use esp_println::println;
use esp_radio::wifi::sta::StationConfig;
use esp_radio::wifi::{self, Config as WifiConfig};
use esp_storage::FlashStorage;
use heapless::String as HString;
use static_cell::StaticCell;

use mbedtls_rs::{
    Certificate, ClientSessionConfig, Session, SessionConfig, Tls, TlsVersion, X509,
};

use esp32s3_test::azure::SasTokenManager;
use esp32s3_test::azure::tls::AZURE_ROOT_CA_PEM;
use esp32s3_test::config::{
    AZURE_DEVICE_ID, AZURE_DEVICE_KEY, AZURE_IOT_HOST, AZURE_SAS_TOKEN_TTL_SECS, WIFI_NETWORKS,
};
use esp32s3_test::provisioning::load_credentials;

/// Ganti sesuai nomor kelompok di kontrak MQTT.
const TENANT: &str = "g01";

/// Angka acak dari perangkat keras. Benar-benar acak selama radio Wi-Fi aktif.
struct AcakHw(Rng);

impl rand_core::TryRng for AcakHw {
    type Error = Infallible;
    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        Ok(self.0.random())
    }
    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        Ok(((self.0.random() as u64) << 32) | self.0.random() as u64)
    }
    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Infallible> {
        for potong in dst.chunks_mut(4) {
            let b = self.0.random().to_le_bytes();
            potong.copy_from_slice(&b[..potong.len()]);
        }
        Ok(())
    }
}
impl rand_core::TryCryptoRng for AcakHw {}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("PANIC: {}", info);
    loop {}
}

esp_bootloader_esp_idf::esp_app_desc!();

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, esp_radio::wifi::Interface<'static>>) -> ! {
    runner.run().await
}

#[esp_rtos::main]
async fn main(spawner: Spawner) {
    println!("*** TES AZURE ***");
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    // TLS butuh heap lebih besar daripada main.rs.
    esp_alloc::heap_allocator!(size: 140 * 1024);

    let mut flash = FlashStorage::new(peripherals.FLASH);
    let tersimpan = load_credentials(&mut flash);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    let sw = SoftwareInterruptControl::new(peripherals.SW_INTERRUPT);
    esp_rtos::start(timg0.timer0, sw.software_interrupt0);

    let (mut wifi_ctl, interfaces) =
        wifi::new(peripherals.WIFI, Default::default()).expect("radio Wi-Fi");

    let rng = Rng::new();
    let seed = ((rng.random() as u64) << 32) | rng.random() as u64;
    static RESOURCES: StaticCell<StackResources<4>> = StaticCell::new();
    let (stack, runner) = embassy_net::new(
        interfaces.station,
        NetConfig::dhcpv4(Default::default()),
        RESOURCES.init(StackResources::new()),
        seed,
    );
    spawner.spawn(net_task(runner).expect("net_task"));

    // Wi-Fi: coba yang tersimpan di NVS, lalu daftar di config.rs.
    'sambung: loop {
        let dari_nvs = tersimpan.iter().map(|(s, p)| (s.as_str(), p.as_str()));
        for (ssid, sandi) in dari_nvs.chain(WIFI_NETWORKS.iter().copied()) {
            println!("Menghubungkan Wi-Fi: {}", ssid);
            let cfg = WifiConfig::Station(
                StationConfig::default()
                    .with_ssid(ssid.to_string())
                    .with_password(sandi.to_string()),
            );
            if wifi_ctl.set_config(&cfg).is_ok() && wifi_ctl.connect_async().await.is_ok() {
                break 'sambung;
            }
        }
        Timer::after(Duration::from_secs(5)).await;
    }
    stack.wait_config_up().await;
    println!("Wi-Fi + DHCP OK");

    match jalankan(stack).await {
        Ok(()) => println!("=== SELESAI: 5 pesan diterima Azure ==="),
        Err(tahap) => println!("=== GAGAL di tahap: {} ===", tahap),
    }

    loop {
        Timer::after(Duration::from_secs(3600)).await;
    }
}

async fn jalankan(stack: embassy_net::Stack<'static>) -> Result<(), &'static str> {
    let unix = esp32s3_test::sntp::waktu_unix(stack).await.ok_or("SNTP")?;
    let mulai = Instant::now();
    println!("SNTP OK: {}", unix);

    let sas = SasTokenManager::new(
        AZURE_IOT_HOST,
        AZURE_DEVICE_ID,
        AZURE_DEVICE_KEY,
        unix,
        AZURE_SAS_TOKEN_TTL_SECS,
    )
    .map_err(|_| "membuat SAS token")?;

    let alamat = stack
        .dns_query(AZURE_IOT_HOST, DnsQueryType::A)
        .await
        .map_err(|_| "DNS")?;
    let alamat = *alamat.first().ok_or("DNS kosong")?;

    let mut rx = [0u8; 4096];
    let mut tx = [0u8; 4096];
    let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
    socket.set_timeout(Some(Duration::from_secs(30)));
    socket.connect((alamat, 8883)).await.map_err(|_| "TCP port 8883")?;
    println!("TCP OK");

    // PEM dan nama server harus diakhiri byte nol.
    let mut ca: Vec<u8> = AZURE_ROOT_CA_PEM.as_bytes().to_vec();
    ca.push(0);
    let ca = CStr::from_bytes_with_nul(&ca).map_err(|_| "format sertifikat")?;
    let mut host: Vec<u8> = AZURE_IOT_HOST.as_bytes().to_vec();
    host.push(0);
    let host = CStr::from_bytes_with_nul(&host).map_err(|_| "nama host")?;

    static ACAK: StaticCell<AcakHw> = StaticCell::new();
    let tls = Tls::new(ACAK.init(AcakHw(Rng::new()))).map_err(|_| "inisialisasi TLS")?;

    // Rantai dan nama server diperiksa. Tanggal sertifikat TIDAK diperiksa (tanpa hook-wall-clock).
    let mut konfigurasi = ClientSessionConfig::new();
    konfigurasi.ca_chain = Some(Certificate::new(X509::PEM(ca)).map_err(|_| "baca sertifikat")?);
    konfigurasi.server_name = Some(host);
    konfigurasi.min_version = TlsVersion::Tls1_2;
    konfigurasi.max_version = Some(TlsVersion::Tls1_2);

    let mut sesi = Session::new(tls.reference(), socket, &SessionConfig::Client(konfigurasi))
        .map_err(|_| "membuat sesi TLS")?;
    let t0 = Instant::now();
    if let Err(e) = sesi.connect().await {
        println!("Detail TLS: {:?}", e);
        return Err("handshake TLS");
    }
    println!("TLS OK ({} ms)", t0.elapsed().as_millis());

    // --- MQTT CONNECT ---
    let mut isi: Vec<u8> = Vec::new();
    tulis_teks(&mut isi, "MQTT");
    isi.extend_from_slice(&[4, 0xC2, 0, 60]); // v3.1.1, user+password+clean, keepalive 60 s
    tulis_teks(&mut isi, AZURE_DEVICE_ID);
    tulis_teks(&mut isi, sas.username());
    tulis_teks(&mut isi, sas.token());
    kirim_paket(&mut sesi, 0x10, &isi).await?;

    let mut balas = [0u8; 4];
    baca_pas(&mut sesi, &mut balas).await?;
    if balas[0] != 0x20 || balas[3] != 0 {
        println!("Kode CONNACK: {}", balas[3]);
        return Err("MQTT CONNECT (cek device id / key)");
    }
    println!("MQTT OK");

    // --- 5 pesan health, QoS 1 ---
    let mut topik: HString<192> = HString::new();
    write!(
        topik,
        "devices/{}/messages/events/category=telemetry&sub=health&tenant={}&$.ct=application%2Fjson&$.ce=utf-8",
        AZURE_DEVICE_ID, TENANT
    )
    .map_err(|_| "topik terlalu panjang")?;

    for n in 1u16..=5 {
        let detik = unix + mulai.elapsed().as_secs();
        let mut json: HString<448> = HString::new();
        let (y, bl, h, j, m, d) = tanggal(detik);
        write!(
            json,
            "{{\"schema_version\":\"1.0\",\"device_id\":\"{id}\",\"msg_id\":\"{id}-{unix}-{n:06}\",\
             \"ts\":\"{y:04}-{bl:02}-{h:02}T{j:02}:{m:02}:{d:02}Z\",\"ts_sync\":true,\"uptime_ms\":{up},\
             \"fw_version\":\"0.0.0\",\"mode\":\"replay\",\"synthetic\":false,\
             \"heap_bebas_byte\":{heap},\"reconnect_count\":0,\"publish_gagal_count\":0}}",
            id = AZURE_DEVICE_ID,
            up = Instant::now().as_millis(),
            heap = esp_alloc::HEAP.free(),
        )
        .map_err(|_| "JSON terlalu panjang")?;

        let mut isi: Vec<u8> = Vec::new();
        tulis_teks(&mut isi, &topik);
        isi.extend_from_slice(&n.to_be_bytes());
        isi.extend_from_slice(json.as_bytes());
        kirim_paket(&mut sesi, 0x32, &isi).await?;

        let mut ack = [0u8; 4];
        baca_pas(&mut sesi, &mut ack).await?;
        if ack[0] != 0x40 || u16::from_be_bytes([ack[2], ack[3]]) != n {
            return Err("PUBACK");
        }
        println!("Pesan {} diterima Azure: {}", n, json.as_str());
        Timer::after(Duration::from_secs(2)).await;
    }

    kirim_paket(&mut sesi, 0xE0, &[]).await?;
    Ok(())
}

fn tulis_teks(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&(s.len() as u16).to_be_bytes());
    buf.extend_from_slice(s.as_bytes());
}

async fn kirim_paket<W: Write>(w: &mut W, jenis: u8, isi: &[u8]) -> Result<(), &'static str> {
    let mut paket: Vec<u8> = Vec::new();
    paket.push(jenis);
    let mut sisa = isi.len();
    loop {
        let mut b = (sisa % 128) as u8;
        sisa /= 128;
        if sisa > 0 {
            b |= 0x80;
        }
        paket.push(b);
        if sisa == 0 {
            break;
        }
    }
    paket.extend_from_slice(isi);
    w.write_all(&paket).await.map_err(|_| "kirim data")?;
    w.flush().await.map_err(|_| "kirim data")
}

async fn baca_pas<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<(), &'static str> {
    with_timeout(Duration::from_secs(15), r.read_exact(buf))
        .await
        .map_err(|_| "tunggu balasan (timeout)")?
        .map_err(|_| "baca balasan")
}

/// Unix detik -> (tahun, bulan, hari, jam, menit, detik) UTC.
fn tanggal(t: u64) -> (u64, u64, u64, u64, u64, u64) {
    let z = t / 86_400 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let hari = doy - (153 * mp + 2) / 5 + 1;
    let bulan = if mp < 10 { mp + 3 } else { mp - 9 };
    let tahun = yoe + era * 400 + u64::from(bulan <= 2);
    (tahun, bulan, hari, t / 3600 % 24, t / 60 % 60, t % 60)
}