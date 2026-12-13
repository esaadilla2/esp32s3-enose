// Sesi panjang (M5): replay D1 berulang tanpa henti, sambung ulang otomatis.
// Jalankan: cargo +esp run --release --bin sesi_azure
// Akhiri dengan MENCABUT USB setelah >= 31 menit, supaya pesan wasiat terbit.
//
// Bukti: T-MQTT-02 (laju), T-MQTT-03 (wasiat), T-MQTT-05 (ts_sync false), T-MQTT-06 (30 menit).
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
    D1_JUMLAH_KELAS, D1_MODEL_ID, D1_MODEL_SHA256,
};
use esp32s3_test::tinyml::d1_vektor_acuan::{
    D1_SUMBER_VEKTOR, D1_VEKTOR_UJI,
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
    println!("*** SESI AZURE ***");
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

    static ACAK: StaticCell<AcakHw> = StaticCell::new();
    let tls = match Tls::new(ACAK.init(AcakHw(Rng::new()))) {
        Ok(t) => t,
        Err(_) => panic!("inisialisasi TLS"),
    };

    let mut jam = Jam { unix: 0, mulai: Instant::now(), sinkron: false };
    let mut st = Status { boot: rng.random(), nomor: 0, sambung_ulang: 0, gagal: 0, urutan: 0, tertunda: None };

    // Pesan ini dibuat SEBELUM jam tersinkron, jadi ts_sync bernilai false.
    // Dikirim belakangan, setelah tersambung (SAS token butuh jam asli).
    st.tertunda = pesan_health(&jam, &mut st).ok().zip(topik("telemetry", "health").ok()).map(|(p, t)| (t, p));

    loop {
        match esp32s3_test::sntp::waktu_unix(stack).await {
            Some(unix) => {
                jam = Jam { unix, mulai: Instant::now(), sinkron: true };
                println!("SNTP OK: {}", unix);
                break;
            }
            None => println!("SNTP gagal, coba lagi..."),
        }
        Timer::after(Duration::from_secs(2)).await;
    }

    let awal = Instant::now();
    loop {
        if let Err(tahap) = jalankan(stack, &tls, &jam, &mut st, awal).await {
            st.sambung_ulang += 1;
            println!("PUTUS di tahap: {} -- sambung ulang ke-{}", tahap, st.sambung_ulang);
        }
        Timer::after(Duration::from_secs(5)).await;
        // Kalau Wi-Fi ikut putus, sambungkan lagi (diabaikan kalau masih tersambung).
        let _ = with_timeout(Duration::from_secs(20), wifi_ctl.connect_async()).await;
    }
}

async fn jalankan(
    stack: embassy_net::Stack<'static>,
    tls: &Tls<'static>,
    jam: &Jam,
    st: &mut Status,
    awal: Instant,
) -> Result<(), &'static str> {
    let sas = SasTokenManager::new(
        AZURE_IOT_HOST,
        AZURE_DEVICE_ID,
        AZURE_DEVICE_KEY,
        jam.sekarang(),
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

    let wasiat = pesan_state(jam, st, "offline", "will")?;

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
    // Pesan yang belum terkonfirmasi dikirim lagi dengan msg_id yang sama.
    if let Some((t, p)) = st.tertunda.clone() {
        kirim(&mut sesi, &mut paket_id, st, t, p).await?;
    }
    let alasan = if st.sambung_ulang == 0 { "boot" } else { "reconnect" };
    let online = pesan_state(jam, st, "online", alasan)?;
    kirim(&mut sesi, &mut paket_id, st, topik_state, online).await?;

    let mut health_terakhir: Option<Instant> = None;
    loop {
        // 58 cuplikan nyata pertama, diulang terus.
        let i = (st.urutan % 58) as usize;
        let mut bagian = D1_SUMBER_VEKTOR[i].split(':');
        if bagian.next() != Some("d1_nyata") {
            return Err("format sumber");
        }
        let exp = bagian.next().ok_or("format sumber")?;

        let t0 = Instant::now();
        let hasil = inferensi_d1(&D1_VEKTOR_UJI[i]).map_err(|_| "inferensi")?;
        let latensi = t0.elapsed().as_micros();
        let skor = semua_skor(&D1_VEKTOR_UJI[i]);

        let mut daftar: HString<200> = HString::new();
        for (k, s) in skor.iter().enumerate() {
            write!(daftar, "{}{:.4}", if k > 0 { "," } else { "" }, s).map_err(|_| "skor")?;
        }
        let pesan = jam.pesan(
            st,
            format_args!(
                "\"model_id\":\"{}\",\"model_sha256\":\"{}\",\"tugas\":\"klasifikasi\",\"label\":\"{}\",\
                 \"label_idx\":{},\"skor\":[{}],\"nilai\":null,\"nilai_satuan\":null,\
                 \"latensi_inferensi_us\":{},\"sumber_cuplikan\":\"d1:{}\"",
                D1_MODEL_ID, D1_MODEL_SHA256, hasil.label, hasil.class_idx, daftar.as_str(), latensi, exp
            ),
        )?;
        st.urutan += 1;
        kirim(&mut sesi, &mut paket_id, st, topik_inferensi.clone(), pesan).await?;

        if health_terakhir.is_none_or(|t| t.elapsed().as_secs() >= JEDA_HEALTH_S) {
            let pesan = pesan_health(jam, st)?;
            kirim(&mut sesi, &mut paket_id, st, topik_health.clone(), pesan).await?;
            health_terakhir = Some(Instant::now());
        }

        let detik = awal.elapsed().as_secs();
        println!(
            "Menit {}:{:02} | inferensi ke-{} {} | sambung ulang {}{}",
            detik / 60,
            detik % 60,
            st.urutan,
            hasil.label,
            st.sambung_ulang,
            if detik >= 31 * 60 { " | SUDAH 31 MENIT, cabut USB" } else { "" }
        );
        Timer::after(Duration::from_secs(JEDA_INFERENSI_S)).await;
    }
}

struct Status {
    boot: u32,
    nomor: u32,
    sambung_ulang: u32,
    gagal: u32,
    urutan: u32,
    tertunda: Option<(HString<192>, HString<768>)>,
}

fn pesan_state(jam: &Jam, st: &mut Status, status: &str, alasan: &str) -> Result<HString<768>, &'static str> {
    jam.pesan(st, format_args!("\"status\":\"{}\",\"alasan\":\"{}\",\"slot_aktif\":\"A\"", status, alasan))
}

fn pesan_health(jam: &Jam, st: &mut Status) -> Result<HString<768>, &'static str> {
    let (heap, ulang, gagal) = (esp_alloc::HEAP.free(), st.sambung_ulang, st.gagal);
    jam.pesan(
        st,
        format_args!(
            "\"heap_bebas_byte\":{},\"reconnect_count\":{},\"publish_gagal_count\":{}",
            heap, ulang, gagal
        ),
    )
}

/// Simpan dulu sebagai tertunda, hapus setelah PUBACK.
async fn kirim<S: Read + Write>(
    s: &mut S,
    paket_id: &mut u16,
    st: &mut Status,
    topik: HString<192>,
    json: HString<768>,
) -> Result<(), &'static str> {
    st.tertunda = Some((topik.clone(), json.clone()));
    if let Err(e) = terbitkan(s, paket_id, &topik, &json).await {
        st.gagal += 1;
        return Err(e);
    }
    st.tertunda = None;
    Ok(())
}

struct Jam {
    unix: u64,
    mulai: Instant,
    sinkron: bool,
}

impl Jam {
    fn sekarang(&self) -> u64 {
        self.unix + self.mulai.elapsed().as_secs()
    }

    /// Bungkus isi dengan medan wajib kontrak.
    fn pesan(&self, st: &mut Status, isi: core::fmt::Arguments<'_>) -> Result<HString<768>, &'static str> {
        st.nomor += 1;
        let (y, bl, h, j, m, d) = tanggal(self.sekarang());
        let mut json: HString<768> = HString::new();
        write!(
            json,
            "{{\"schema_version\":\"1.0\",\"device_id\":\"{id}\",\"msg_id\":\"{id}-{boot:08x}-{n:06}\",\
             \"ts\":\"{y:04}-{bl:02}-{h:02}T{j:02}:{m:02}:{d:02}Z\",\"ts_sync\":{sync},\"uptime_ms\":{up},\
             \"fw_version\":\"0.0.0\",\"mode\":\"replay\",\"synthetic\":false,{isi}}}",
            id = AZURE_DEVICE_ID,
            boot = st.boot,
            n = st.nomor,
            sync = self.sinkron,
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
