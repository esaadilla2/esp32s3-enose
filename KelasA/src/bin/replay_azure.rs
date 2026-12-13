// Mode replay (M5): 58 cuplikan D1 nyata -> inferensi di papan -> Azure IoT Hub.
// Jalankan: cargo +esp run --release --bin replay_azure
//
// Batasan: vektor fitur sudah diekstrak dari UCI (papan hanya melakukan penskalaan), dan
// model akhir dilatih pada ke-58 sampel ini. Kecocokan label BUKAN angka akurasi.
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
use esp32s3_test::tinyml::d1_inferensi::inferensi_d1;
use esp32s3_test::tinyml::d1_model::{
    D1_BIAS, D1_BOBOT_Q, D1_BOBOT_SKALA, D1_FITUR_RERATA, D1_FITUR_SKALA, D1_JUMLAH_FITUR,
    D1_JUMLAH_KELAS, D1_LABEL_KELAS, D1_MODEL_ID, D1_MODEL_SHA256,
};
use esp32s3_test::tinyml::d1_vektor_acuan::{
    D1_JUMLAH_VEKTOR_UJI, D1_LABEL_ACUAN_INT8, D1_SKOR_ACUAN_INT8, D1_SUMBER_VEKTOR, D1_VEKTOR_UJI,
};

/// Ganti sesuai nomor kelompok di kontrak MQTT.
const TENANT: &str = "g01";

/// Batas laju telemetry/inference sesuai kontrak MQTT.
const JEDA_INFERENSI_S: u64 = 5;
/// Batas laju telemetry/health sesuai kontrak MQTT.
const JEDA_HEALTH_S: u64 = 60;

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
    println!("*** REPLAY AZURE ***");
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
        Ok(()) => println!("=== SELESAI ==="),
        Err(tahap) => println!("=== GAGAL di tahap: {} ===", tahap),
    }

    loop {
        Timer::after(Duration::from_secs(3600)).await;
    }
}

async fn jalankan(stack: embassy_net::Stack<'static>) -> Result<(), &'static str> {
    let mut jam_net = None; for _ in 0..10 { jam_net = esp32s3_test::sntp::waktu_unix(stack).await; if jam_net.is_some() { break; } println!("SNTP gagal, coba lagi..."); Timer::after(Duration::from_secs(2)).await; } let unix = jam_net.ok_or("SNTP")?;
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

    // --- MQTT CONNECT, dengan pesan wasiat (Will) ---
    let topik_state = topik("state", "online")?;
    let topik_inferensi = topik("telemetry", "inference")?;
    let topik_health = topik("telemetry", "health")?;

    let jam = Jam { unix, mulai };
    let mut nomor: u32 = 0;
    let wasiat = jam.pesan(&mut nomor, format_args!("\"status\":\"offline\",\"alasan\":\"will\",\"slot_aktif\":\"A\""))?;

    let mut isi: Vec<u8> = Vec::new();
    tulis_teks(&mut isi, "MQTT");
    // 0xCE: user + password + will (QoS 1) + clean session; keepalive 60 s
    isi.extend_from_slice(&[4, 0xCE, 0, 60]);
    tulis_teks(&mut isi, AZURE_DEVICE_ID);
    tulis_teks(&mut isi, &topik_state);
    tulis_teks(&mut isi, &wasiat);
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

    let mut paket_id: u16 = 0;
    let online = jam.pesan(&mut nomor, format_args!("\"status\":\"online\",\"alasan\":\"boot\",\"slot_aktif\":\"A\""))?;
    terbitkan(&mut sesi, &mut paket_id, &topik_state, &online).await?;

    println!("CSV,idx,exp,batch,label_acuan,label_prediksi,skor_papan,label_python_int8,skor_python_int8,selisih_skor,latensi_us");

    let mut health_terakhir: Option<Instant> = None;
    let mut jumlah = 0u32;
    let mut sama_acuan = 0u32;
    let mut beda_python = 0u32;

    for i in 0..D1_JUMLAH_VEKTOR_UJI {
        // Format sumber: "d1_nyata:exp<N>:<batch>:<label>". Vektor sintetis dilewati.
        let mut bagian = D1_SUMBER_VEKTOR[i].split(':');
        if bagian.next() != Some("d1_nyata") {
            continue;
        }
        let exp = bagian.next().ok_or("format sumber")?;
        let batch = bagian.next().ok_or("format sumber")?;
        let acuan = bagian.next().ok_or("format sumber")?;

        let t0 = Instant::now();
        let hasil = inferensi_d1(&D1_VEKTOR_UJI[i]).map_err(|_| "inferensi")?;
        let latensi = t0.elapsed().as_micros();

        let skor = semua_skor(&D1_VEKTOR_UJI[i]);
        let label_py = D1_LABEL_KELAS[D1_LABEL_ACUAN_INT8[i] as usize];
        let selisih = (hasil.score - D1_SKOR_ACUAN_INT8[i]).abs();
        jumlah += 1;
        sama_acuan += u32::from(hasil.label == acuan);
        beda_python += u32::from(hasil.class_idx != D1_LABEL_ACUAN_INT8[i] as usize);
        println!(
            "CSV,{},{},{},{},{},{:.7},{},{:.7},{:.7},{}",
            i, exp, batch, acuan, hasil.label, hasil.score, label_py, D1_SKOR_ACUAN_INT8[i], selisih, latensi
        );

        let mut daftar: HString<200> = HString::new();
        for (k, s) in skor.iter().enumerate() {
            write!(daftar, "{}{:.4}", if k > 0 { "," } else { "" }, s).map_err(|_| "skor")?;
        }
        let pesan = jam.pesan(
            &mut nomor,
            format_args!(
                "\"model_id\":\"{}\",\"model_sha256\":\"{}\",\"tugas\":\"klasifikasi\",\"label\":\"{}\",\
                 \"label_idx\":{},\"skor\":[{}],\"nilai\":null,\"nilai_satuan\":null,\
                 \"latensi_inferensi_us\":{},\"sumber_cuplikan\":\"d1:{}\"",
                D1_MODEL_ID, D1_MODEL_SHA256, hasil.label, hasil.class_idx, daftar.as_str(), latensi, exp
            ),
        )?;
        terbitkan(&mut sesi, &mut paket_id, &topik_inferensi, &pesan).await?;

        if health_terakhir.is_none_or(|t| t.elapsed().as_secs() >= JEDA_HEALTH_S) {
            let pesan = jam.pesan(
                &mut nomor,
                format_args!(
                    "\"heap_bebas_byte\":{},\"reconnect_count\":0,\"publish_gagal_count\":0",
                    esp_alloc::HEAP.free()
                ),
            )?;
            terbitkan(&mut sesi, &mut paket_id, &topik_health, &pesan).await?;
            health_terakhir = Some(Instant::now());
        }

        Timer::after(Duration::from_secs(JEDA_INFERENSI_S)).await;
    }

    let offline = jam.pesan(&mut nomor, format_args!("\"status\":\"offline\",\"alasan\":\"shutdown\",\"slot_aktif\":\"A\""))?;
    terbitkan(&mut sesi, &mut paket_id, &topik_state, &offline).await?;
    println!(
        "RINGKASAN: n={}, cocok_label_acuan={} (data latih, bukan akurasi), beda_label_dari_python={}",
        jumlah, sama_acuan, beda_python
    );

    kirim_paket(&mut sesi, 0xE0, &[]).await?;
    Ok(())
}

struct Jam {
    unix: u64,
    mulai: Instant,
}

impl Jam {
    /// Bungkus isi dengan medan wajib kontrak.
    fn pesan(&self, nomor: &mut u32, isi: core::fmt::Arguments<'_>) -> Result<HString<768>, &'static str> {
        *nomor += 1;
        let (y, bl, h, j, m, d) = tanggal(self.unix + self.mulai.elapsed().as_secs());
        let mut json: HString<768> = HString::new();
        write!(
            json,
            "{{\"schema_version\":\"1.0\",\"device_id\":\"{id}\",\"msg_id\":\"{id}-{boot}-{n:06}\",\
             \"ts\":\"{y:04}-{bl:02}-{h:02}T{j:02}:{m:02}:{d:02}Z\",\"ts_sync\":true,\"uptime_ms\":{up},\
             \"fw_version\":\"0.0.0\",\"mode\":\"replay\",\"synthetic\":false,{isi}}}",
            id = AZURE_DEVICE_ID,
            boot = self.unix,
            n = *nomor,
            up = Instant::now().as_millis(),
        )
        .map_err(|_| "JSON terlalu panjang")?;
        Ok(json)
    }
}

fn topik(kategori: &str, sub: &str) -> Result<HString<192>, &'static str> {
    let mut t = HString::new();
    write!(
        t,
        "devices/{}/messages/events/category={}&sub={}&tenant={}&$.ct=application%2Fjson&$.ce=utf-8",
        AZURE_DEVICE_ID, kategori, sub, TENANT
    )
    .map_err(|_| "topik terlalu panjang")?;
    Ok(t)
}

/// Terbitkan QoS 1 lalu tunggu PUBACK.
async fn terbitkan<S: Read + Write>(
    s: &mut S,
    paket_id: &mut u16,
    topik: &str,
    json: &str,
) -> Result<(), &'static str> {
    *paket_id += 1;
    let mut isi: Vec<u8> = Vec::new();
    tulis_teks(&mut isi, topik);
    isi.extend_from_slice(&paket_id.to_be_bytes());
    isi.extend_from_slice(json.as_bytes());
    kirim_paket(s, 0x32, &isi).await?;

    let mut ack = [0u8; 4];
    baca_pas(s, &mut ack).await?;
    if ack[0] != 0x40 || u16::from_be_bytes([ack[2], ack[3]]) != *paket_id {
        return Err("PUBACK");
    }
    println!("Diterima Azure: paket {}", paket_id);
    Ok(())
}

/// Skor softmax semua kelas, aritmetika sama dengan ml/ekspor_bobot.py.
fn semua_skor(x: &[f32; D1_JUMLAH_FITUR]) -> [f32; D1_JUMLAH_KELAS] {
    let mut z = [0f32; D1_JUMLAH_KELAS];
    for (k, zk) in z.iter_mut().enumerate() {
        *zk = D1_BIAS[k];
        for f in 0..D1_JUMLAH_FITUR {
            let xn = (x[f] - D1_FITUR_RERATA[f]) / D1_FITUR_SKALA[f];
            *zk += xn * (D1_BOBOT_Q[k][f] as f32 * D1_BOBOT_SKALA);
        }
    }
    let maks = z.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut jumlah = 0f32;
    for v in z.iter_mut() {
        *v = libm::expf(*v - maks);
        jumlah += *v;
    }
    for v in z.iter_mut() {
        *v /= jumlah;
    }
    z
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
