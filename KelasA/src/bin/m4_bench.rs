#![no_std]
#![no_main]

//! Binary uji M4 di papan ESP32-S3 (TANPA Wi-Fi / TANPA modul jaringan).
//! Menjalankan:
//!   1. Uji kesetaraan 108 vektor acuan (Python vs papan int8) -> uji_acuan_papan.csv
//!   2. Pengukuran waktu inferensi (1 cold-cache + 1000 warm-cache) -> waktu_inferensi.csv

use core::hint::black_box;

use embassy_executor::Spawner;
use embassy_time::{Duration, Instant, Timer};
use esp_hal::clock::CpuClock;
use esp_hal::interrupt::software::SoftwareInterruptControl;
use esp_hal::timer::timg::TimerGroup;
use esp_println::println;

use esp32s3_test::tinyml::d1_inferensi::inferensi_d1;
use esp32s3_test::tinyml::d1_model::{
    D1_ESTIMASI_BOBOT_BYTE, D1_ESTIMASI_PENYANGGA_BYTE, D1_JUMLAH_KELAS, D1_LABEL_KELAS,
    D1_MODEL_ID, D1_MODEL_SHA256,
};
use esp32s3_test::tinyml::d1_vektor_acuan::{
    D1_JUMLAH_VEKTOR_UJI, D1_LABEL_ACUAN_F32, D1_LABEL_ACUAN_INT8, D1_SKOR_ACUAN_F32,
    D1_SKOR_ACUAN_INT8, D1_SUMBER_VEKTOR, D1_VEKTOR_UJI,
};

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

esp_bootloader_esp_idf::esp_app_desc!();

/// Ambang kesetaraan yang dinyatakan sebelum pengujian (§7.4).
const AMBANG_SELISIH_VS_INT8: f32 = 1e-4;
const AMBANG_SELISIH_VS_F32: f32 = 0.02;
const N_BENCH_WARM: usize = 1000;

#[esp_rtos::main]
async fn main(_spawner: Spawner) {
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    let sw_interrupt = SoftwareInterruptControl::new(peripherals.SW_INTERRUPT);
    esp_rtos::start(timg0.timer0, sw_interrupt.software_interrupt0);

    // Tunggu sebentar agar USB-Serial/JTAG host siap menangkap baris pertama.
    Timer::after(Duration::from_millis(1500)).await;

    println!("==========================================================");
    println!("=== M4 UJI INFERENSI DI PAPAN ESP32-S3 (TANPA JARINGAN) ===");
    println!("Model ID      : {}", D1_MODEL_ID);
    println!("Model SHA-256 : {}", D1_MODEL_SHA256);
    println!("Frekuensi CPU : CpuClock::max (240 MHz ESP32-S3)");
    println!(
        "Memori statis : bobot={} B, penyangga={} B",
        D1_ESTIMASI_BOBOT_BYTE, D1_ESTIMASI_PENYANGGA_BYTE
    );
    println!(
        "Ambang acuan  : vs_int8 <= {:.6}, vs_f32 <= {:.4}, beda_label_int8 == 0",
        AMBANG_SELISIH_VS_INT8, AMBANG_SELISIH_VS_F32
    );

    // ------------------------------------------------------------------------
    // BAGIAN 1: PENGUKURAN WAKTU INFERENSI (1 COLD + 1000 WARM)
    // Dijalankan sebelum uji acuan agar iterasi ke-0 benar-benar cold cache.
    // ------------------------------------------------------------------------
    let mut durasi_warm_us = [0u64; N_BENCH_WARM];

    println!("=== M4_WAKTU_CSV_START ===");
    println!("iterasi,cache_mode,durasi_us");

    let t0_cold = Instant::now();
    let out_cold = inferensi_d1(black_box(&D1_VEKTOR_UJI[0])).expect("inferensi cold gagal");
    let cold_us = t0_cold.elapsed().as_micros();
    black_box(out_cold);
    println!("0,cold,{}", cold_us);

    for iter in 0..N_BENCH_WARM {
        let vec_ref = &D1_VEKTOR_UJI[iter % D1_JUMLAH_VEKTOR_UJI];
        let t0 = Instant::now();
        let out = inferensi_d1(black_box(vec_ref)).expect("inferensi warm gagal");
        let dt_us = t0.elapsed().as_micros();
        black_box(out);
        durasi_warm_us[iter] = dt_us;
        println!("{},warm,{}", iter + 1, dt_us);
    }
    println!("=== M4_WAKTU_CSV_END ===");

    durasi_warm_us.sort_unstable();
    let median_us = durasi_warm_us[N_BENCH_WARM / 2];
    let p95_us = durasi_warm_us[(N_BENCH_WARM * 95) / 100];
    let max_us = durasi_warm_us[N_BENCH_WARM - 1];
    let min_us = durasi_warm_us[0];

    println!(
        "WAKTU_RINGKASAN: cold_us={}, warm_min_us={}, warm_median_us={}, warm_p95_us={}, warm_max_us={}",
        cold_us, min_us, median_us, p95_us, max_us
    );

    // ------------------------------------------------------------------------
    // BAGIAN 2: UJI KESETARAAN 108 VEKTOR ACUAN (PYTHON vs PAPAN INT8)
    // ------------------------------------------------------------------------
    let mut selisih_maks_int8: f32 = 0.0;
    let mut selisih_sum_int8: f32 = 0.0;
    let mut beda_label_int8: u32 = 0;

    let mut selisih_maks_f32: f32 = 0.0;
    let mut selisih_sum_f32: f32 = 0.0;
    let mut beda_label_f32: u32 = 0;

    println!("=== M4_UJI_ACUAN_CSV_START ===");
    println!("idx,sumber,label_py_f32,label_py_int8,label_papan_int8,skor_py_f32,skor_py_int8,skor_papan_int8,selisih_vs_int8,selisih_vs_f32,cocok_int8,cocok_f32");

    for i in 0..D1_JUMLAH_VEKTOR_UJI {
        let keluaran = inferensi_d1(&D1_VEKTOR_UJI[i]).expect("inferensi acuan gagal");

        let idx_py_i8 = D1_LABEL_ACUAN_INT8[i] as usize;
        let idx_py_f32 = D1_LABEL_ACUAN_F32[i] as usize;
        let lbl_py_i8 = if idx_py_i8 < D1_JUMLAH_KELAS {
            D1_LABEL_KELAS[idx_py_i8]
        } else {
            "INVALID"
        };
        let lbl_py_f32 = if idx_py_f32 < D1_JUMLAH_KELAS {
            D1_LABEL_KELAS[idx_py_f32]
        } else {
            "INVALID"
        };

        let skor_py_i8 = D1_SKOR_ACUAN_INT8[i];
        let skor_py_f32 = D1_SKOR_ACUAN_F32[i];

        let diff_i8 = (keluaran.score - skor_py_i8).abs();
        let diff_f32 = (keluaran.score - skor_py_f32).abs();

        if diff_i8 > selisih_maks_int8 {
            selisih_maks_int8 = diff_i8;
        }
        selisih_sum_int8 += diff_i8;

        if diff_f32 > selisih_maks_f32 {
            selisih_maks_f32 = diff_f32;
        }
        selisih_sum_f32 += diff_f32;

        let cocok_i8 = keluaran.class_idx == idx_py_i8;
        let cocok_f32 = keluaran.class_idx == idx_py_f32;
        if !cocok_i8 {
            beda_label_int8 += 1;
        }
        if !cocok_f32 {
            beda_label_f32 += 1;
        }

        println!(
            "{},{},{},{},{},{:.7},{:.7},{:.7},{:.7},{:.7},{},{}",
            i,
            D1_SUMBER_VEKTOR[i],
            lbl_py_f32,
            lbl_py_i8,
            keluaran.label,
            skor_py_f32,
            skor_py_i8,
            keluaran.score,
            diff_i8,
            diff_f32,
            if cocok_i8 { 1 } else { 0 },
            if cocok_f32 { 1 } else { 0 },
        );
    }
    println!("=== M4_UJI_ACUAN_CSV_END ===");

    let n_f = D1_JUMLAH_VEKTOR_UJI as f32;
    let lolos = selisih_maks_int8 <= AMBANG_SELISIH_VS_INT8
        && selisih_maks_f32 <= AMBANG_SELISIH_VS_F32
        && beda_label_int8 == 0;

    println!(
        "ACUAN_RINGKASAN: n={}, selisih_maks_vs_int8={:.7}, selisih_rata_vs_int8={:.7}, beda_label_int8={}, selisih_maks_vs_f32={:.7}, selisih_rata_vs_f32={:.7}, beda_label_f32={}, status={}",
        D1_JUMLAH_VEKTOR_UJI,
        selisih_maks_int8,
        selisih_sum_int8 / n_f,
        beda_label_int8,
        selisih_maks_f32,
        selisih_sum_f32 / n_f,
        beda_label_f32,
        if lolos { "LULUS" } else { "GAGAL" }
    );
    println!("=== M4 SELESAI ===");

    loop {
        Timer::after(Duration::from_secs(60)).await;
    }
}

