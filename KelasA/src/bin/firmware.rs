// OTA lewat Azure IoT Hub (M6). Manifes dan potongan dikirim sebagai direct method
// (ota_offer, ota_chunk); status dikirim sebagai telemetri category=ota&sub=status.
//
// Versi diatur saat build:  FW_CODE=2  (opsional FW_FAIL=selftest atau boot, khusus uji rollback).
//
// Batasan: rollback dilakukan oleh aplikasi (bootloader bawaan espflash tidak punya fitur
// rollback), sehingga image yang mati SEBELUM penjaga di awal main tidak bisa dipulihkan.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::collections::VecDeque;
use alloc::string::{String, ToString};
use alloc::vec;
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
use embedded_storage::nor_flash::{NorFlash, ReadNorFlash};

use esp_bootloader_esp_idf::ota::OtaImageState;
use esp_bootloader_esp_idf::ota_updater::OtaUpdater;
use esp_bootloader_esp_idf::partitions::{
    AppPartitionSubType, PARTITION_TABLE_MAX_LEN, PartitionType, read_partition_table,
};
use esp_hal::analog::adc::{Adc, AdcConfig, Attenuation};
use esp_hal::clock::CpuClock;
use esp_hal::interrupt::software::SoftwareInterruptControl;
use esp_hal::rng::Rng;
use esp_hal::rtc_cntl::{Rtc, RwdtStage, RwdtStageAction};
use esp_hal::timer::timg::TimerGroup;
use esp_println::println;
use esp_radio::wifi::sta::StationConfig;
use esp_radio::wifi::{self, Config as WifiConfig};
use esp_storage::FlashStorage;
use heapless::String as HString;
use sha2::{Digest, Sha256};
use static_cell::StaticCell;

use mbedtls_rs::{Certificate, ClientSessionConfig, Session, SessionConfig, Split, Tls, TlsVersion, X509};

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
use esp32s3_test::tinyml::d1_vektor_acuan::{D1_LABEL_ACUAN_INT8, D1_SUMBER_VEKTOR, D1_VEKTOR_UJI};

const TENANT: &str = "iot5";
/// 0 = normal, 1 = gagal uji mandiri, 2 = macet saat boot.
const FAIL: u8 = match option_env!("FW_FAIL") {
    None => 0,
    Some(s) => match s.as_bytes() {
        [b's', ..] => 1,
        [b'b', ..] => 2,
        _ => 0,
    },
};
const FW_CODE: u32 = angka(match option_env!("FW_CODE") {
    Some(s) => s,
    None => "1",
});

const fn angka(s: &str) -> u32 {
    let b = s.as_bytes();
    let (mut i, mut n) = (0, 0u32);
    while i < b.len() {
        assert!(b[i].is_ascii_digit(), "FW_CODE harus angka");
        n = n * 10 + (b[i] - b'0') as u32;
        i += 1;
    }
    n
}

fn versi() -> HString<24> {
    let mut v = HString::new();
    let _ = write!(v, "0.0.{}{}", FW_CODE, if FAIL != 0 { "-failtest" } else { "" });
    v
}

/// Sektor phy_init (tidak dipakai esp-radio) menyimpan catatan kampanye melewati reboot.
const ALAMAT_CATATAN: u32 = 0xF000;
const MAGIC: u32 = 0x4F54_4131;
/// Tenggat watchdog untuk boot pertama + uji mandiri.
const TENGGAT_SELFTEST_S: u64 = 120;
const POTONGAN_MAKS: usize = 2048;
const JEDA_INFERENSI_S: u64 = 5;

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

// ---------------------------------------------------------------- slot & catatan

#[derive(Clone, Copy, PartialEq)]
enum Fase {
    Kosong,
    /// Slot baru sudah ditandai; menunggu konfirmasi.
    Menunggu,
    /// Sudah dikembalikan ke slot lama; tinggal dilaporkan.
    Dibatalkan,
}

#[derive(Clone)]
struct Catatan {
    fase: Fase,
    lama: u8,
    baru: u8,
    /// 0 = belum pernah boot, 1 = sudah boot, 2 = uji mandiri dimulai.
    tahap: u8,
    /// 1 = self_test_gagal, 2 = self_test_timeout, 3 = boot_gagal_watchdog
    alasan: u8,
    kampanye: HString<32>,
    sasaran: HString<24>,
}

impl Catatan {
    fn kosong() -> Self {
        Self {
            fase: Fase::Kosong,
            lama: 0,
            baru: 0,
            tahap: 0,
            alasan: 0,
            kampanye: HString::new(),
            sasaran: HString::new(),
        }
    }

    fn baca(f: &mut FlashStorage<'_>) -> Self {
        let mut b = [0u8; 96];
        let mut c = Self::kosong();
        if ReadNorFlash::read(f, ALAMAT_CATATAN, &mut b).is_err()
            || u32::from_le_bytes([b[0], b[1], b[2], b[3]]) != MAGIC
        {
            return c;
        }
        c.fase = match b[4] {
            1 => Fase::Menunggu,
            2 => Fase::Dibatalkan,
            _ => Fase::Kosong,
        };
        (c.lama, c.baru, c.tahap, c.alasan) = (b[5], b[6], b[7], b[8]);
        let n = (b[9] as usize).min(32);
        if let Ok(s) = core::str::from_utf8(&b[10..10 + n]) {
            let _ = c.kampanye.push_str(s);
        }
        let n = (b[42] as usize).min(24);
        if let Ok(s) = core::str::from_utf8(&b[43..43 + n]) {
            let _ = c.sasaran.push_str(s);
        }
        c
    }

    fn simpan(&self, f: &mut FlashStorage<'_>) -> Result<(), &'static str> {
        let mut b = [0u8; 96];
        b[..4].copy_from_slice(&MAGIC.to_le_bytes());
        b[4] = match self.fase {
            Fase::Kosong => 0,
            Fase::Menunggu => 1,
            Fase::Dibatalkan => 2,
        };
        b[5..9].copy_from_slice(&[self.lama, self.baru, self.tahap, self.alasan]);
        b[9] = self.kampanye.len() as u8;
        b[10..10 + self.kampanye.len()].copy_from_slice(self.kampanye.as_bytes());
        b[42] = self.sasaran.len() as u8;
        b[43..43 + self.sasaran.len()].copy_from_slice(self.sasaran.as_bytes());
        NorFlash::erase(f, ALAMAT_CATATAN, ALAMAT_CATATAN + 4096).map_err(|_| "hapus catatan")?;
        NorFlash::write(f, ALAMAT_CATATAN, &b).map_err(|_| "tulis catatan")
    }
}

fn kode_slot(s: AppPartitionSubType) -> u8 {
    match s {
        AppPartitionSubType::Ota0 => 1,
        AppPartitionSubType::Ota1 => 2,
        _ => 0,
    }
}

fn nama_slot(k: u8) -> &'static str {
    match k {
        1 => "A",
        2 => "B",
        _ => "factory",
    }
}

fn slot_berjalan(f: &mut FlashStorage<'static>) -> u8 {
    let mut pt = [0u8; PARTITION_TABLE_MAX_LEN];
    if let Ok(t) = read_partition_table(f, &mut pt)
        && let Ok(Some(p)) = t.booted_partition()
        && let PartitionType::App(s) = p.partition_type()
    {
        return kode_slot(s);
    }
    0
}

fn pilih_slot(f: &mut FlashStorage<'static>, k: u8, keadaan: Option<OtaImageState>) -> Result<(), &'static str> {
    let slot = match k {
        1 => AppPartitionSubType::Ota0,
        2 => AppPartitionSubType::Ota1,
        _ => AppPartitionSubType::Factory,
    };
    let mut pt = [0u8; PARTITION_TABLE_MAX_LEN];
    let mut u = OtaUpdater::new(f, &mut pt).map_err(|_| "tabel partisi")?;
    let mut data = u.ota_data().map_err(|_| "otadata")?;
    data.set_current_app_partition(slot).map_err(|_| "pilih slot")?;
    if let Some(k) = keadaan
        && slot != AppPartitionSubType::Factory
    {
        data.set_current_ota_state(k).map_err(|_| "keadaan slot")?;
    }
    Ok(())
}

fn set_keadaan(f: &mut FlashStorage<'static>, k: OtaImageState) {
    let mut pt = [0u8; PARTITION_TABLE_MAX_LEN];
    if let Ok(mut u) = OtaUpdater::new(f, &mut pt)
        && u.set_current_ota_state(k).is_err()
    {
        println!("OTA: gagal mengubah keadaan slot");
    }
}

/// Kembalikan ke slot lama lalu reboot.
fn batalkan(f: &mut FlashStorage<'static>, c: &mut Catatan, alasan: u8) -> ! {
    println!("ROLLBACK: kembali ke slot {} (alasan {})", nama_slot(c.lama), alasan);
    c.fase = Fase::Dibatalkan;
    c.alasan = alasan;
    let _ = c.simpan(f);
    let _ = pilih_slot(f, c.lama, Some(OtaImageState::Valid));
    esp_hal::system::software_reset()
}

#[esp_rtos::main]
async fn main(spawner: Spawner) {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    esp_alloc::heap_allocator!(size: 140 * 1024);
    println!("*** OTA AZURE, versi {} ***", versi().as_str());

    // ---- penjaga rollback: harus paling awal ----
    let mut flash = FlashStorage::new(peripherals.FLASH);
    let mut rtc = Rtc::new(peripherals.LPWR);
    let berjalan = slot_berjalan(&mut flash);
    let mut catatan = Catatan::baca(&mut flash);
    let mut boot_pertama = false;
    println!("Slot berjalan: {}", nama_slot(berjalan));
    if catatan.fase == Fase::Menunggu {
        if berjalan != catatan.baru {
            catatan.fase = Fase::Dibatalkan;
            catatan.alasan = 3;
            let _ = catatan.simpan(&mut flash);
        } else if catatan.tahap == 0 {
            // Boot pertama image baru: pasang watchdog sebelum apa pun yang bisa macet.
            rtc.rwdt.set_timeout(RwdtStage::Stage0, esp_hal::time::Duration::from_secs(TENGGAT_SELFTEST_S));
            rtc.rwdt.set_stage_action(RwdtStage::Stage0, RwdtStageAction::ResetSystem);
            rtc.rwdt.enable();
            catatan.tahap = 1;
            if catatan.simpan(&mut flash).is_err() {
                batalkan(&mut flash, &mut catatan, 3);
            }
            boot_pertama = true;
        } else {
            // Sudah pernah boot tetapi tidak pernah dikonfirmasi: macet atau crash.
            let alasan = if catatan.tahap >= 2 { 2 } else { 3 };
            batalkan(&mut flash, &mut catatan, alasan);
        }
    }
    if boot_pertama && FAIL == 2 {
        println!("UJI T-OTA-05: firmware sengaja macet, tunggu watchdog...");
        loop {}
    }
    if boot_pertama {
        // Mulai titik ini, macet (mis. jaringan tidak terbentuk) berarti uji mandiri lewat tenggat.
        catatan.tahap = 2;
        let _ = catatan.simpan(&mut flash);
    }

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

    let unix = loop {
        if let Some(t) = esp32s3_test::sntp::waktu_unix(stack).await {
            break t;
        }
        println!("SNTP gagal, coba lagi...");
        Timer::after(Duration::from_secs(2)).await;
    };
    println!("Wi-Fi + jam OK");

    // Uji mandiri 1: ADC merespons. Larik gas belum terpasang, jadi ini hanya uji ADC internal.
    let mut cfg_adc = AdcConfig::new();
    let mut pin = cfg_adc.enable_pin(peripherals.GPIO1, Attenuation::_11dB);
    let mut adc = Adc::new(peripherals.ADC1, cfg_adc);
    let nilai: u16 = nb::block!(adc.read_oneshot(&mut pin)).unwrap_or(u16::MAX);
    let adc_ok = nilai <= 4095;
    // Uji mandiri 2: satu vektor acuan.
    let inferensi_ok = FAIL != 1
        && inferensi_d1(&D1_VEKTOR_UJI[0])
            .is_ok_and(|h| h.class_idx == D1_LABEL_ACUAN_INT8[0] as usize);
    println!("Uji mandiri: ADC={} (nilai {}), inferensi={}", adc_ok, nilai, inferensi_ok);

    static ACAK: StaticCell<AcakHw> = StaticCell::new();
    let tls = match Tls::new(ACAK.init(AcakHw(Rng::new()))) {
        Ok(t) => t,
        Err(_) => panic!("inisialisasi TLS"),
    };

    let mut alat = Alat {
        flash,
        rtc,
        catatan,
        boot_pertama,
        lulus: adc_ok && inferensi_ok,
        berjalan,
        unix,
        mulai: Instant::now(),
        boot_id: rng.random(),
        nomor: 0,
        urutan: 0,
        sesi: 0,
        keadaan: "IDLE",
        kampanye: None,
    };

    loop {
        if let Err(tahap) = sesi_mqtt(stack, &tls, &mut alat).await {
            println!("PUTUS di tahap: {}", tahap);
        }
        Timer::after(Duration::from_secs(5)).await;
        let _ = with_timeout(Duration::from_secs(20), wifi_ctl.connect_async()).await;
    }
}

// ---------------------------------------------------------------- soket

struct Soket<'a>(TcpSocket<'a>);

impl embedded_io_async::ErrorType for Soket<'_> {
    type Error = embassy_net::tcp::Error;
}
impl Read for Soket<'_> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        self.0.read(buf).await
    }
}
impl Write for Soket<'_> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        self.0.write(buf).await
    }
    async fn flush(&mut self) -> Result<(), Self::Error> {
        self.0.flush().await
    }
}
impl Split for Soket<'_> {
    type Read<'b>
        = embassy_net::tcp::TcpReader<'b>
    where
        Self: 'b;
    type Write<'b>
        = embassy_net::tcp::TcpWriter<'b>
    where
        Self: 'b;
    fn split(&mut self) -> (Self::Read<'_>, Self::Write<'_>) {
        self.0.split()
    }
}

// ---------------------------------------------------------------- MQTT

struct Mqtt<R, W> {
    r: R,
    w: W,
    paket: u16,
    antrean: VecDeque<(String, Vec<u8>)>,
}

impl<R: Read, W: Write> Mqtt<R, W> {
    /// Baca satu paket. `None` bila tidak ada data dalam `tunggu`.
    async fn baca(&mut self, tunggu: Duration) -> Result<Option<(u8, Vec<u8>)>, &'static str> {
        let mut b = [0u8; 1];
        match with_timeout(tunggu, self.r.read_exact(&mut b)).await {
            Err(_) => return Ok(None),
            Ok(r) => r.map_err(|_| "sambungan putus")?,
        }
        let jenis = b[0];
        let (mut panjang, mut geser) = (0usize, 0);
        loop {
            baca_pas(&mut self.r, &mut b).await?;
            panjang |= ((b[0] & 0x7F) as usize) << geser;
            geser += 7;
            if b[0] & 0x80 == 0 {
                break;
            }
            if geser > 21 {
                return Err("panjang paket");
            }
        }
        if panjang > 8192 {
            return Err("paket terlalu besar");
        }
        let mut isi = vec![0u8; panjang];
        baca_pas(&mut self.r, &mut isi).await?;
        Ok(Some((jenis, isi)))
    }

    /// Simpan PUBLISH masuk ke antrean.
    fn antre(&mut self, jenis: u8, isi: &[u8]) {
        if jenis >> 4 != 3 || isi.len() < 2 {
            return;
        }
        let n = u16::from_be_bytes([isi[0], isi[1]]) as usize;
        let mulai = 2 + n + if jenis & 0x06 != 0 { 2 } else { 0 };
        if mulai <= isi.len()
            && let Ok(t) = core::str::from_utf8(&isi[2..2 + n])
        {
            self.antrean.push_back((t.to_string(), isi[mulai..].to_vec()));
        }
    }

    async fn terbit(&mut self, topik: &str, data: &[u8], qos1: bool) -> Result<(), &'static str> {
        let mut isi: Vec<u8> = Vec::new();
        tulis_teks(&mut isi, topik);
        if qos1 {
            self.paket = self.paket.wrapping_add(1).max(1);
            isi.extend_from_slice(&self.paket.to_be_bytes());
        }
        isi.extend_from_slice(data);
        kirim_paket(&mut self.w, if qos1 { 0x32 } else { 0x30 }, &isi).await?;
        if !qos1 {
            return Ok(());
        }
        loop {
            let (jenis, balas) = self.baca(Duration::from_secs(15)).await?.ok_or("tunggu PUBACK")?;
            if jenis == 0x40 && balas.len() == 2 && u16::from_be_bytes([balas[0], balas[1]]) == self.paket {
                return Ok(());
            }
            self.antre(jenis, &balas);
        }
    }
}

// ---------------------------------------------------------------- perangkat

struct Kampanye {
    id: HString<32>,
    sasaran: HString<24>,
    hash: [u8; 32],
    ukuran: usize,
    ukuran_potongan: usize,
    diterima: Vec<bool>,
    jumlah: usize,
    sektor_bersih: Vec<bool>,
    tenggat: Instant,
    slot: u8,
}

struct Alat {
    flash: FlashStorage<'static>,
    rtc: Rtc<'static>,
    catatan: Catatan,
    boot_pertama: bool,
    lulus: bool,
    berjalan: u8,
    unix: u64,
    mulai: Instant,
    boot_id: u32,
    nomor: u32,
    urutan: u32,
    sesi: u32,
    keadaan: &'static str,
    kampanye: Option<Kampanye>,
}

impl Alat {
    /// Medan wajib kontrak untuk SEMUA telemetri (bukan untuk balasan direct method).
    fn dasar_t(&mut self) -> HString<320> {
        let d = self.dasar();
        let mut t: HString<320> = HString::new();
        let _ = write!(t, "{},\"fw_version\":\"{}\",\"mode\":\"replay\",\"synthetic\":false", d, versi());
        t
    }

    async fn alarm<R: Read, W: Write>(
        &mut self,
        m: &mut Mqtt<R, W>,
        jenis: &str,
        tingkat: &str,
        pesan: &str,
    ) -> Result<(), &'static str> {
        let d = self.dasar_t();
        let mut j: HString<640> = HString::new();
        write!(
            j,
            "{{{},\"jenis\":\"{}\",\"tingkat\":\"{}\",\"nilai_pemicu\":null,\"ambang\":null,\"pesan\":\"{}\"}}",
            d, jenis, tingkat, pesan
        )
        .map_err(|_| "alarm")?;
        let t = topik("event", "alarm")?;
        m.terbit(&t, j.as_bytes(), true).await?;
        println!("ALARM {} ({})", jenis, tingkat);
        Ok(())
    }

    fn dasar(&mut self) -> HString<256> {
        self.nomor += 1;
        let (y, bl, h, j, m, d) = tanggal(self.unix + self.mulai.elapsed().as_secs());
        let mut t = HString::new();
        let _ = write!(
            t,
            "\"schema_version\":\"1.0\",\"device_id\":\"{id}\",\"msg_id\":\"{id}-{b:08x}-{n:06}\",\
             \"ts\":\"{y:04}-{bl:02}-{h:02}T{j:02}:{m:02}:{d:02}Z\",\"ts_sync\":true,\"uptime_ms\":{up}",
            id = AZURE_DEVICE_ID,
            b = self.boot_id,
            n = self.nomor,
            up = Instant::now().as_millis()
        );
        t
    }

    /// Terbitkan satu transisi ke ota/status.
    async fn status<R: Read, W: Write>(
        &mut self,
        m: &mut Mqtt<R, W>,
        state: &'static str,
        alasan: Option<&str>,
    ) -> Result<(), &'static str> {
        let sebelum = self.keadaan;
        self.keadaan = state;
        let (id, sasaran, jumlah, total, slot) = match &self.kampanye {
            Some(k) => (k.id.as_str(), k.sasaran.clone(), k.jumlah, k.diterima.len(), k.slot),
            None => (self.catatan.kampanye.as_str(), self.catatan.sasaran.clone(), 0, 0, self.catatan.baru),
        };
        let id: HString<32> = id.try_into().unwrap_or_default();
        let mut alasan_json: HString<48> = HString::new();
        let _ = match alasan {
            Some(a) => write!(alasan_json, "\"{}\"", a),
            None => write!(alasan_json, "null"),
        };
        let dasar = self.dasar_t();
        let mut j: HString<768> = HString::new();
        write!(
            j,
            "{{{},\"campaign_id\":\"{}\",\"state\":\"{}\",\"state_sebelumnya\":\"{}\",\"alasan\":{},\
             \"chunk_diterima\":{},\"chunk_total\":{},\"fw_version_berjalan\":\"{}\",\
             \"fw_version_sasaran\":\"{}\",\"slot_aktif\":\"{}\",\"slot_sasaran\":\"{}\"}}",
            dasar, id, state, sebelum, alasan_json, jumlah, total, versi(), sasaran,
            nama_slot(self.berjalan), nama_slot(slot)
        )
        .map_err(|_| "status terlalu panjang")?;
        println!("STATUS {} -> {} {}", sebelum, state, alasan.unwrap_or(""));
        let topik = topik("ota", "status")?;
        m.terbit(&topik, j.as_bytes(), true).await
    }

    async fn gagal<R: Read, W: Write>(&mut self, m: &mut Mqtt<R, W>, alasan: &str) -> Result<(), &'static str> {
        self.status(m, "FAILED", Some(alasan)).await?;
        self.kampanye = None;
        self.status(m, "IDLE", None).await
    }

    /// Setelah tersambung: selesaikan uji mandiri atau laporkan rollback.
    async fn selesaikan_boot<R: Read, W: Write>(&mut self, m: &mut Mqtt<R, W>) -> Result<(), &'static str> {
        if self.boot_pertama {
            self.keadaan = "REBOOTING";
            // Uji mandiri 3: status ini sampai (PUBACK) berarti Wi-Fi + MQTT bekerja.
            self.status(m, "SELF_TEST", None).await?;
            if !self.lulus {
                batalkan(&mut self.flash, &mut self.catatan, 1);
            }
            set_keadaan(&mut self.flash, OtaImageState::Valid);
            self.rtc.rwdt.disable();
            self.boot_pertama = false;
            self.status(m, "CONFIRMED", None).await?;
            self.catatan = Catatan::kosong();
            self.catatan.simpan(&mut self.flash)?;
            return self.status(m, "IDLE", Some("kampanye_selesai")).await;
        }
        if self.catatan.fase == Fase::Dibatalkan {
            let alasan = match self.catatan.alasan {
                1 => "self_test_gagal",
                2 => "self_test_timeout",
                _ => "boot_gagal_watchdog",
            };
            self.keadaan = if self.catatan.alasan == 3 { "REBOOTING" } else { "SELF_TEST" };
            self.status(m, "ROLLED_BACK", Some(alasan)).await?;
            self.status(m, "CONFIRMED", Some("rollback_selesai")).await?;
            self.catatan = Catatan::kosong();
            self.catatan.simpan(&mut self.flash)?;
        }
        self.status(m, "IDLE", None).await
    }

    /// Periksa manifes. Mengembalikan kode jawaban untuk server.
    async fn tawaran<R: Read, W: Write>(
        &mut self,
        m: &mut Mqtt<R, W>,
        j: &str,
        rid: &str,
    ) -> Result<(), &'static str> {
        if self.kampanye.is_some() {
            return jawab(m, rid, 409, "{\"diterima\":false}").await;
        }
        let mut id: HString<32> = HString::new();
        let _ = id.push_str(json_str(j, "campaign_id").unwrap_or(""));
        let mut sasaran: HString<24> = HString::new();
        let _ = sasaran.push_str(json_str(j, "fw_version").unwrap_or(""));
        let kode = json_u64(j, "fw_version_code");
        let ukuran = json_u64(j, "fw_size_byte").unwrap_or(0) as usize;
        let potongan = json_u64(j, "chunk_size_byte").unwrap_or(0) as usize;
        let jumlah = json_u64(j, "chunk_count").unwrap_or(0) as usize;
        let hash = json_str(j, "fw_sha256").and_then(hex32);
        let slot = if self.berjalan == 1 { 2 } else { 1 };

        // Sementara, supaya status OFFERED/FAILED memuat identitas kampanye.
        self.kampanye = Some(Kampanye {
            id: id.clone(),
            sasaran,
            hash: hash.unwrap_or([0; 32]),
            ukuran,
            ukuran_potongan: potongan,
            diterima: Vec::new(),
            jumlah: 0,
            sektor_bersih: Vec::new(),
            tenggat: Instant::now() + Duration::from_secs(json_u64(j, "timeout_unduh_s").unwrap_or(900)),
            slot,
        });
        self.status(m, "OFFERED", None).await?;

        let turun_boleh = j.contains("\"allow_downgrade\":true") || j.contains("\"allow_downgrade\": true");
        let tolak = if id.is_empty()
            || hash.is_none()
            || kode.is_none()
            || json_str(j, "device_id") != Some(AZURE_DEVICE_ID)
            || potongan == 0
            || potongan > POTONGAN_MAKS
            || potongan % 4 != 0
            || jumlah != ukuran.div_ceil(potongan.max(1))
            || ukuran < 64
            || json_u64(j, "min_fw_version_code").unwrap_or(0) > FW_CODE as u64
        {
            Some("manifes_tidak_sah")
        } else if kode.unwrap_or(0) <= FW_CODE as u64 && !turun_boleh {
            Some("versi_turun")
        } else if ukuran > 0x300000 {
            Some("ukuran_melebihi_slot")
        } else {
            None
        };
        if let Some(alasan) = tolak {
            jawab(m, rid, 400, "{\"diterima\":false}").await?;
            return self.gagal(m, alasan).await;
        }
        if let Some(k) = self.kampanye.as_mut() {
            k.diterima = vec![false; jumlah];
            k.sektor_bersih = vec![false; ukuran.div_ceil(4096)];
        }
        self.status(m, "DOWNLOADING", None).await?;
        jawab(m, rid, 200, "{\"diterima\":true}").await
    }

    /// Tulis potongan ke offset seq x ukuran (idempoten).
    fn tulis_potongan(&mut self, j: &str) -> Result<(usize, bool), (usize, bool, &'static str)> {
        let seq = json_u64(j, "seq").map_or(usize::MAX, |v| v as usize);
        let k = self.kampanye.as_mut().ok_or((seq, false, "tidak_ada_kampanye"))?;
        if json_str(j, "campaign_id") != Some(k.id.as_str()) || seq >= k.diterima.len() {
            return Err((seq, false, "kampanye_salah"));
        }
        let data = json_str(j, "data").and_then(base64).ok_or((seq, false, "base64"))?;
        let cocok = json_str(j, "chunk_sha256")
            .and_then(hex32)
            .is_some_and(|h| Sha256::digest(&data).as_slice() == &h[..]);
        let mulai = seq * k.ukuran_potongan;
        if !cocok || data.len() != k.ukuran_potongan.min(k.ukuran - mulai) {
            return Err((seq, cocok, "potongan_rusak"));
        }
        if k.diterima[seq] {
            return Ok((seq, true));
        }
        let mut pt = [0u8; PARTITION_TABLE_MAX_LEN];
        let mut u = OtaUpdater::new(&mut self.flash, &mut pt).map_err(|_| (seq, true, "tulis_flash_gagal"))?;
        let (mut daerah, _) = u.next_partition().map_err(|_| (seq, true, "tulis_flash_gagal"))?;
        for sektor in mulai / 4096..=(mulai + data.len() - 1) / 4096 {
            if !k.sektor_bersih[sektor] {
                let a = (sektor * 4096) as u32;
                daerah.erase(a, a + 4096).map_err(|_| (seq, true, "tulis_flash_gagal"))?;
                k.sektor_bersih[sektor] = true;
            }
        }
        let mut penuh = data;
        while penuh.len() % 4 != 0 {
            penuh.push(0xFF);
        }
        daerah.write(mulai as u32, &penuh).map_err(|_| (seq, true, "tulis_flash_gagal"))?;
        k.diterima[seq] = true;
        k.jumlah += 1;
        Ok((seq, false))
    }

    /// Baca ulang seluruh image dari flash dan cocokkan SHA-256.
    fn periksa(&mut self) -> Result<bool, &'static str> {
        let (ukuran, hash) = self.kampanye.as_ref().map(|k| (k.ukuran, k.hash)).ok_or("kampanye")?;
        let mut pt = [0u8; PARTITION_TABLE_MAX_LEN];
        let mut u = OtaUpdater::new(&mut self.flash, &mut pt).map_err(|_| "tabel partisi")?;
        let (mut daerah, _) = u.next_partition().map_err(|_| "slot")?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 4096];
        let mut pos = 0;
        while pos < ukuran {
            let n = (ukuran - pos).min(4096);
            daerah.read(pos as u32, &mut buf[..(n + 3) & !3]).map_err(|_| "baca flash")?;
            // Byte pertama image ESP harus 0xE9.
            if pos == 0 && buf[0] != 0xE9 {
                return Ok(false);
            }
            h.update(&buf[..n]);
            pos += n;
        }
        Ok(h.finalize().as_slice() == &hash[..])
    }

    async fn potongan<R: Read, W: Write>(
        &mut self,
        m: &mut Mqtt<R, W>,
        j: &str,
        rid: &str,
    ) -> Result<(), &'static str> {
        let hasil = self.tulis_potongan(j);
        let (seq, ok, cocok, sebab) = match hasil {
            Ok((s, _)) => (s, true, true, ""),
            Err((s, c, e)) => (s, false, c, e),
        };
        let dasar = self.dasar();
        let mut ack: HString<448> = HString::new();
        let id = json_str(j, "campaign_id").unwrap_or("");
        write!(
            ack,
            "{{{},\"campaign_id\":\"{}\",\"seq\":{},\"diterima\":{},\"chunk_hash_cocok\":{}}}",
            dasar, id, seq, ok, cocok
        )
        .map_err(|_| "ack terlalu panjang")?;
        jawab(m, rid, if ok { 200 } else { 400 }, &ack).await?;
        if sebab == "tulis_flash_gagal" {
            return self.gagal(m, sebab).await;
        }
        let Some(k) = self.kampanye.as_ref() else { return Ok(()) };
        if ok && k.jumlah % 50 == 0 {
            println!("Potongan {}/{}", k.jumlah, k.diterima.len());
        }
        if !ok || k.jumlah != k.diterima.len() {
            return Ok(());
        }

        let slot = k.slot;
        self.status(m, "VERIFYING", None).await?;
        if !self.periksa()? {
            return self.gagal(m, "hash_tidak_cocok").await;
        }
        let mut c = Catatan::kosong();
        c.fase = Fase::Menunggu;
        c.lama = self.berjalan;
        c.baru = slot;
        if let Some(k) = self.kampanye.as_ref() {
            c.kampanye = k.id.clone();
            c.sasaran = k.sasaran.clone();
        }
        c.simpan(&mut self.flash)?;
        if let Err(e) = pilih_slot(&mut self.flash, slot, Some(OtaImageState::New)) {
            println!("OTA: {}", e);
            return self.gagal(m, "tulis_flash_gagal").await;
        }
        self.status(m, "READY_TO_BOOT", None).await?;
        self.status(m, "REBOOTING", None).await?;
        Timer::after(Duration::from_secs(1)).await;
        esp_hal::system::software_reset()
    }
}

async fn jawab<R: Read, W: Write>(
    m: &mut Mqtt<R, W>,
    rid: &str,
    kode: u16,
    isi: &str,
) -> Result<(), &'static str> {
    let mut t: HString<96> = HString::new();
    write!(t, "$iothub/methods/res/{}/?$rid={}", kode, rid).map_err(|_| "topik jawaban")?;
    m.terbit(&t, isi.as_bytes(), false).await
}

async fn sesi_mqtt(
    stack: embassy_net::Stack<'static>,
    tls: &Tls<'static>,
    alat: &mut Alat,
) -> Result<(), &'static str> {
    let sas = SasTokenManager::new(
        AZURE_IOT_HOST,
        AZURE_DEVICE_ID,
        AZURE_DEVICE_KEY,
        alat.unix + alat.mulai.elapsed().as_secs(),
        AZURE_SAS_TOKEN_TTL_SECS,
    )
    .map_err(|_| "membuat SAS token")?;
    let alamat = stack.dns_query(AZURE_IOT_HOST, DnsQueryType::A).await.map_err(|_| "DNS")?;
    let alamat = *alamat.first().ok_or("DNS kosong")?;

    let mut rx = vec![0u8; 8192];
    let mut tx = vec![0u8; 4096];
    let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
    socket.set_timeout(Some(Duration::from_secs(90)));
    socket.connect((alamat, 8883)).await.map_err(|_| "TCP port 8883")?;

    let mut ca: Vec<u8> = AZURE_ROOT_CA_PEM.as_bytes().to_vec();
    ca.push(0);
    let ca = CStr::from_bytes_with_nul(&ca).map_err(|_| "format sertifikat")?;
    let mut host: Vec<u8> = AZURE_IOT_HOST.as_bytes().to_vec();
    host.push(0);
    let host = CStr::from_bytes_with_nul(&host).map_err(|_| "nama host")?;
    let mut konfigurasi = ClientSessionConfig::new();
    konfigurasi.ca_chain = Some(Certificate::new(X509::PEM(ca)).map_err(|_| "baca sertifikat")?);
    konfigurasi.server_name = Some(host);
    konfigurasi.min_version = TlsVersion::Tls1_2;
    konfigurasi.max_version = Some(TlsVersion::Tls1_2);
    let mut sesi = Session::new(tls.reference(), Soket(socket), &SessionConfig::Client(konfigurasi))
        .map_err(|_| "membuat sesi TLS")?;
    sesi.connect().await.map_err(|_| "handshake TLS")?;

    let mut isi: Vec<u8> = Vec::new();
    tulis_teks(&mut isi, "MQTT");
    // 0xCE: user + password + will (QoS 1) + clean session; keepalive 60 s
    isi.extend_from_slice(&[4, 0xCE, 0, 60]);
    tulis_teks(&mut isi, AZURE_DEVICE_ID);
    let topik_state = topik("state", "online")?;
    let d = alat.dasar_t();
    let mut wasiat: HString<640> = HString::new();
    write!(
        wasiat,
        "{{{},\"status\":\"offline\",\"alasan\":\"will\",\"slot_aktif\":\"{}\"}}",
        d, nama_slot(alat.berjalan)
    )
    .map_err(|_| "wasiat")?;
    tulis_teks(&mut isi, &topik_state);
    tulis_teks(&mut isi, &wasiat);
    tulis_teks(&mut isi, sas.username());
    tulis_teks(&mut isi, sas.token());
    let (r, mut w) = sesi.split().await.map_err(|_| "belah sesi TLS")?;
    kirim_paket(&mut w, 0x10, &isi).await?;
    let mut m = Mqtt { r, w, paket: 0, antrean: VecDeque::new() };
    let (jenis, balas) = m.baca(Duration::from_secs(15)).await?.ok_or("CONNACK")?;
    if jenis != 0x20 || balas.get(1) != Some(&0) {
        return Err("MQTT CONNECT");
    }
    let mut langganan: Vec<u8> = vec![0, 1];
    tulis_teks(&mut langganan, "$iothub/methods/POST/#");
    langganan.push(0);
    kirim_paket(&mut m.w, 0x82, &langganan).await?;
    println!("MQTT OK, menunggu perintah OTA");

    alat.selesaikan_boot(&mut m).await?;
    {
        let d = alat.dasar_t();
        let alasan = if alat.sesi == 0 { "boot" } else { "reconnect" };
        let mut o: HString<640> = HString::new();
        write!(
            o,
            "{{{},\"status\":\"online\",\"alasan\":\"{}\",\"slot_aktif\":\"{}\"}}",
            d, alasan, nama_slot(alat.berjalan)
        )
        .map_err(|_| "online")?;
        m.terbit(&topik_state, o.as_bytes(), true).await?;
        alat.sesi += 1;
        println!("STATE online ({})", alasan);
    }

    let mut kirim_terakhir = Instant::now();
    let mut health_terakhir: Option<Instant> = None;
    let mut inferensi_terakhir: Option<Instant> = None;
    loop {
        while let Some((t, data)) = m.antrean.pop_front() {
            let Some((nama, rid)) = t
                .strip_prefix("$iothub/methods/POST/")
                .and_then(|r| r.split_once("/?$rid="))
            else {
                continue;
            };
            let j = core::str::from_utf8(&data).unwrap_or("");
            match nama {
                "ota_offer" => alat.tawaran(&mut m, j, rid).await?,
                "ota_chunk" => alat.potongan(&mut m, j, rid).await?,
                "uji_alarm" => {
                    jawab(&mut m, rid, 200, "{}").await?;
                    alat.alarm(&mut m, "sensor_gagal", "info", "uji alarm dari direct method").await?;
                }
                _ => jawab(&mut m, rid, 404, "{}").await?,
            }
            kirim_terakhir = Instant::now();
        }
        if alat.kampanye.as_ref().is_some_and(|k| Instant::now() >= k.tenggat) {
            alat.gagal(&mut m, "unduh_tidak_lengkap").await?;
        }
        // Telemetri inferensi (QoS 1) tiap 5 detik, hanya di luar unduhan OTA.
        if alat.kampanye.is_none() && inferensi_terakhir.is_none_or(|t| t.elapsed().as_secs() >= JEDA_INFERENSI_S) {
            let i = (alat.urutan % 58) as usize;
            let mut bagian = D1_SUMBER_VEKTOR[i].split(':');
            if bagian.next() != Some("d1_nyata") {
                return Err("format sumber");
            }
            let exp = bagian.next().ok_or("format sumber")?;
            let t0 = Instant::now();
            let hasil = match inferensi_d1(&D1_VEKTOR_UJI[i]) {
                Ok(h) => h,
                Err(_) => {
                    alat.alarm(&mut m, "inferensi_gagal", "peringatan", "inferensi_d1 mengembalikan galat").await?;
                    alat.urutan += 1;
                    inferensi_terakhir = Some(Instant::now());
                    continue;
                }
            };
            let latensi = t0.elapsed().as_micros();
            let skor = semua_skor(&D1_VEKTOR_UJI[i]);
            let mut daftar: HString<200> = HString::new();
            for (k, v) in skor.iter().enumerate() {
                write!(daftar, "{}{:.4}", if k > 0 { "," } else { "" }, v).map_err(|_| "skor")?;
            }
            let dasar = alat.dasar_t();
            let mut p: HString<768> = HString::new();
            write!(
                p,
                "{{{},\
                 \"model_id\":\"{}\",\"model_sha256\":\"{}\",\"tugas\":\"klasifikasi\",\"label\":\"{}\",\
                 \"label_idx\":{},\"skor\":[{}],\"nilai\":null,\"nilai_satuan\":null,\
                 \"latensi_inferensi_us\":{},\"sumber_cuplikan\":\"d1:{}\"}}",
                dasar, D1_MODEL_ID, D1_MODEL_SHA256, hasil.label, hasil.class_idx,
                daftar.as_str(), latensi, exp
            )
            .map_err(|_| "JSON inferensi")?;
            let t = topik("telemetry", "inference")?;
            m.terbit(&t, p.as_bytes(), true).await?;
            alat.urutan += 1;
            println!("INFERENSI ke-{}: {} ({} us)", alat.urutan, hasil.label, latensi);
            inferensi_terakhir = Some(Instant::now());
            kirim_terakhir = Instant::now();
        }
        // Telemetri health tetap berjalan di luar unduhan.
        if alat.kampanye.is_none() && health_terakhir.is_none_or(|t| t.elapsed().as_secs() >= 60) {
            let dasar = alat.dasar_t();
            let mut h: HString<640> = HString::new();
            write!(
                h,
                "{{{},\"heap_bebas_byte\":{},\"slot_aktif\":\"{}\"}}",
                dasar, esp_alloc::HEAP.free(), nama_slot(alat.berjalan)
            )
            .map_err(|_| "health")?;
            let t = topik("telemetry", "health")?;
            m.terbit(&t, h.as_bytes(), true).await?;
            health_terakhir = Some(Instant::now());
            kirim_terakhir = Instant::now();
        }
        if kirim_terakhir.elapsed().as_secs() >= 30 {
            kirim_paket(&mut m.w, 0xC0, &[]).await?;
            kirim_terakhir = Instant::now();
        }
        if m.antrean.is_empty()
            && let Some((jenis, isi)) = m.baca(Duration::from_secs(1)).await?
        {
            m.antre(jenis, &isi);
        }
    }
}

// ---------------------------------------------------------------- bantu

async fn baca_pas<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<(), &'static str> {
    with_timeout(Duration::from_secs(20), r.read_exact(buf))
        .await
        .map_err(|_| "tunggu data")?
        .map_err(|_| "sambungan putus")
}

fn json_mentah<'a>(s: &'a str, kunci: &str) -> Option<&'a str> {
    let mut dari = 0;
    while let Some(rel) = s[dari..].find(kunci) {
        let a = dari + rel;
        let b = a + kunci.len();
        if a > 0
            && s.as_bytes()[a - 1] == b'"'
            && s.as_bytes().get(b) == Some(&b'"')
            && let Some(v) = s[b + 1..].trim_start().strip_prefix(':')
        {
            return Some(v.trim_start());
        }
        dari = b;
    }
    None
}

fn json_str<'a>(s: &'a str, kunci: &str) -> Option<&'a str> {
    let v = json_mentah(s, kunci)?.strip_prefix('"')?;
    Some(&v[..v.find('"')?])
}

fn json_u64(s: &str, kunci: &str) -> Option<u64> {
    let v = json_mentah(s, kunci)?;
    let n = v.bytes().take_while(u8::is_ascii_digit).count();
    v[..n].parse().ok()
}

fn hex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut h = [0u8; 32];
    for (i, x) in h.iter_mut().enumerate() {
        *x = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(h)
}

/// Base64 standar. `\/` hasil serialisasi JSON diabaikan garis miring terbaliknya.
fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bit) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\\' => continue,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bit += 6;
        if bit >= 8 {
            bit -= 8;
            out.push((acc >> bit) as u8);
        }
    }
    Some(out)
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