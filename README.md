# Platform IoT ESP32-S3: Perangkat (Kelas 5A) dan Cloud (Kelas 5C)

Sistem IoT terintegrasi untuk **klasifikasi gas** pada himpunan data **D1** (tugas **P1**, 12 kelas). Perangkat **ESP32-S3** (firmware **Rust**) mengirim hasil inferensi ke **Azure IoT Hub**. Platform cloud menerima, memvalidasi, menyimpan, dan menampilkan data, lalu mengirim pembaruan firmware **OTA** ke perangkat dari dashboard.

| Kelas | Bagian | Folder |
|---|---|---|
| **5A (edge)** | Firmware ESP32-S3, model D1, klien MQTT, klien OTA | [`KelasA/`](KelasA) |
| **5C (cloud)** | Backend, Cosmos DB, dashboard, layanan OTA, statistik dan laporan otomatis | [`KelasC/`](KelasC) |

> **Batas klaim.** Semua pengujian perangkat memakai mode **replay**: papan memutar ulang vektor fitur D1, bukan membaca sensor gas. Angka ketepatan klasifikasi adalah terhadap label D1, bukan akurasi pada sensor sungguhan.

## Dokumentasi dan laporan

| Dokumen | Tautan |
|---|---|
| Laporan akhir gabungan 5A–5C (PDF) | https://drive.google.com/file/d/1f3rZTk-S8Uk-FdOpd-rpGaIbFh-WhTIN/view |
| Kontrak Antarmuka 5A–5C v1.0 | https://drive.google.com/file/d/17EmdASx1moEZe3OpmmWZ0UEu8jOVXfHW/view|
| Laporan progress | https://drive.google.com/file/d/1faPqN9mEQJcEoNNcXS-VtY8iLRyIR7xJ/view |
| Dashboard (Azure Static Web Apps) | https://orange-mud-073860300.5.azurestaticapps.net |

## Arsitektur

```text
ESP32-S3 (5A) --MQTT/TLS--> Azure IoT Hub --Event Hubs--> Backend Rust/Axum --> Azure Cosmos DB
                                 ^                              |  ^
                                 | direct method                |  | HTTPS API
                                 | ota_offer / ota_chunk        v  |
                                 +------------------------- Dashboard (Vite + TypeScript)
PC pengembang (Python, GNUPlot, LaTeX) --POST /reports/latex--> Backend
```

Antarmuka antarkelas (topik, muatan, OTA) diatur dalam **Kontrak Antarmuka 5A–5C v1.0** ([INSERT LINK KONTRAK]).
Identitas: tenant `iot5`, device `ESP32-001`. Status persetujuan kontrak: [isi: disetujui 5C / menunggu, tanggal].

## Hasil integrasi

| Aspek | Hasil |
|---|---|
| Model D1 | Regresi logistik int8, macro-F1 0,750 ± 0,156 (GroupKFold 5, batch harian) |
| Papan vs Python | 108 dari 108 label sama |
| Uji OTA di sisi perangkat | 7 skenario lulus (T-OTA-01..07) |
| OTA dari dashboard 5C ke papan | 4 kampanye: 2 CONFIRMED (0.0.1 → 0.0.3 → 0.0.4), 2 ditolak perangkat `versi_turun` |
| Validasi pesan di backend | 2879 lolos, 256 ditolak (lihat laporan, Lampiran D.1) |

Belum terbukti: kesamaan berkas yang diunggah di dashboard dengan berkas lokal (hash dan ukuran), persetujuan tertulis kontrak, uji keamanan T-SEC-01 sampai T-SEC-04, pengukuran latensi inferensi formal, dan pembacaan sensor gas sungguhan.

---

# Bagian 5A: Perangkat (`KelasA/`)

Firmware **ESP32-S3** berbasis **Rust** (`no_std`).

## Scope 5A

* Model klasifikasi D1 (regresi logistik int8, `P1-D1-LR-INT8-v1`)
* Klien MQTT 3.1.1 buatan sendiri di atas TLS (`mbedtls-rs`) ke Azure IoT Hub, termasuk pesan wasiat (LWT)
* Inferensi vektor D1 tiap 5 detik, laporan kesehatan tiap 60 detik, alarm, dan status daring
* Klien OTA dengan 10 keadaan: `IDLE`, `OFFERED`, `DOWNLOADING`, `VERIFYING`, `READY_TO_BOOT`, `REBOOTING`, `SELF_TEST`, `CONFIRMED`, `FAILED`, `ROLLED_BACK`
* Potongan firmware 2048 byte, tiap potongan diperiksa SHA-256 dan ditulis idempoten
* Rollback otomatis (uji mandiri gagal atau watchdog RTC 120 detik) dengan dua slot A/B

OTA berjalan **pasif**: perangkat menunggu *direct method* `ota_offer` dan `ota_chunk` dan tidak memeriksa pembaruan sendiri. Perangkat harus online saat pembaruan dikirim.

## 5A

Sudah berjalan:

* Firmware, Wi-Fi, TLS, dan MQTT ke Azure IoT Hub
* Inferensi D1 di papan (cocok dengan Python pada 108 dari 108 vektor acuan)
* Klien OTA lengkap dengan rollback, 7 skenario uji lulus
* Pembaruan firmware dari dashboard 5C

## Project Structure 5A

```text
KelasA/
├── src/
|   ├── azure/
│   ├── bin/
│   │   ├── firmware.rs        
│   │   └── m4_bench.rs        # uji kecepatan inferensi
│   ├── tinyml/
│   │   ├── d1_model.rs        # bobot model (dibangkitkan ml/ekspor_bobot.py)
│   │   └── d1_vektor_acuan.rs # vektor acuan uji papan (dibangkitkan)
│   ├── drivers/               # ADS1115, DHT22
│   ├── acquisition.rs
│   ├── ota.rs                 # klien OTA, state machine, rollback
│   ├── ota_core.rs
│   ├── config.rs              # konfigurasi, TANPA rahasia
│   ├── lib.rs
│   └── logger.rs
├── ml/                        # pelatihan dan ekspor model (Python)
├── hasil/                     # metrik, log OTA, rekaman sesi Azure, hash firmware
├── fw/                        # image .bin hasil build
├── partitions.csv             # factory + ota_0 + ota_1 (3 MB per slot)
├── Cargo.toml
└── Cargo.lock
```

## Check dan Build 5A

```powershell
cd KelasA
cargo +esp check --bin firmware
cargo +esp build --release --bin firmware
```

Flash lewat kabel (cukup sekali untuk versi awal):

```powershell
cargo +esp run --release --bin firmware
```

## Membuat image OTA

`FW_CODE` harus **lebih besar** dari versi yang sedang berjalan, kalau tidak perangkat menolak dengan `versi_turun`. Versi yang dilaporkan perangkat berbentuk `0.0.{FW_CODE}`.

```powershell
$env:FW_CODE="4"
cargo +esp build --release --bin firmware
espflash save-image --chip esp32s3 target\xtensa-esp32s3-none-elf\release\firmware fw\v4.bin
Remove-Item Env:FW_CODE
Get-FileHash fw\v4.bin -Algorithm SHA256
(Get-Item fw\v4.bin).Length
```

File `.bin` diunggah lewat **dashboard 5C**, bukan di-flash ke papan.

## Pengujian OTA 5A

| ID | Skenario | Hasil teramati |
|---|---|---|
| T-OTA-01 | Jalur penuh sampai CONFIRMED | Lulus |
| T-OTA-02 | Hash image salah | `FAILED hash_tidak_cocok` |
| T-OTA-03 | Unduhan tidak lengkap | `FAILED unduh_tidak_lengkap` (60 detik) |
| T-OTA-04 | Uji mandiri gagal | `ROLLED_BACK self_test_gagal` |
| T-OTA-05 | Boot gagal | `ROLLED_BACK boot_gagal_watchdog` |
| T-OTA-06 | Versi turun | `FAILED versi_turun` |
| T-OTA-07 | Potongan ganda dan tidak berurutan | CONFIRMED, hash tetap cocok |

Log tiap uji: `KelasA/hasil/ota_status_T-OTA-0N.log`.

## Pelatihan model

```powershell
python ml\latih.py
```

Data D1 diunduh dari UCI (DOI 10.24432/C5BG7G, CC BY 4.0) dan tidak disimpan di repo.

---

# Bagian 5C: Cloud (`KelasC/`)

Platform **cloud** untuk menerima, menyimpan, menampilkan, dan memperbarui firmware perangkat ESP32-S3 (Kelas 5A). Backend **Rust**, data di **Azure Cosmos DB**, komunikasi perangkat melalui **Azure IoT Hub**.

## Scope 5C

* Penerimaan telemetri dari Azure IoT Hub (endpoint kompatibel Event Hubs)
* Validasi muatan, penolakan pesan beserta alasan, dan pencatatan waktu terima (`received_at`)
* Penyimpanan ke Azure Cosmos DB
* Dashboard monitoring berbasis web
* Pembaruan firmware OTA melalui direct method IoT Hub (`ota_offer` dan `ota_chunk`)
* Statistik dan laporan otomatis (Python, GNUPlot, LaTeX)

## Progress 5C

Sudah berjalan:

* Penerimaan telemetri, validasi, dan penyimpanan ke Cosmos DB
* Perhitungan latensi ujung ke ujung dari `received_at`
* Endpoint statistik dan laporan LaTeX otomatis (unggah dan unduh PDF terbaru)
* Dashboard: panel D1, D3, D4, D5, Laporan LaTeX terbaru, dan Firmware OTA
* Unggah firmware dari dashboard (dilindungi token admin) dan pengiriman OTA ke perangkat
* Kampanye OTA mencapai status `CONFIRMED` pada perangkat (lihat Hasil integrasi)
* Deployment ke Azure melalui GitHub Actions

## Project Structure 5C

```text
KelasC/
├── backend/
│   ├── Cargo.toml
│   └── src/
│       ├── main.rs        # rute dan konfigurasi server
│       ├── api.rs         # endpoint (firmware, OTA, laporan)
│       └── cosmos.rs      # akses Azure Cosmos DB
├── frontend/
│   └── src/
│       ├── main.ts        # dashboard
│       └── style.css
├── laporan_otomatis/
│   ├── jalankan.ps1       # pembangkit laporan PDF + unggah
│   └── bangkit_tabel.py
└── dok/
    └── laporan.tex        # laporan akhir
.github/workflows/         # build backend dan deploy dashboard
```

## API

| Method | Path | Fungsi | Proteksi |
|---|---|---|---|
| POST | `/firmware/upload` | Unggah firmware (.bin) | Token admin |
| POST | `/ota/start` | Mulai pengiriman OTA (`kirim:false` = pratinjau) | Token admin |
| GET | `/ota/run-status` | Status pengiriman OTA | Terbuka |
| POST | `/ota/ping` | Uji koneksi ke IoT Hub | Token admin |
| GET / POST | `/reports/latex` | Info / unggah laporan terbaru | POST: token admin |
| GET | `/reports/latex/latest.pdf` | Unduh PDF laporan terbaru | Terbuka |

Endpoint statistik dan kesehatan penerimaan: lihat `KelasC/backend/src/main.rs`.

## Variabel Lingkungan

Rahasia **tidak** disimpan di repositori. Buat berkas `.env` di `KelasC/backend` (sudah diabaikan Git).

| Variabel | Keterangan | Rahasia |
|---|---|---|
| `COSMOS_ENDPOINT`, `COSMOS_DATABASE`, `COSMOS_FIRMWARE_CONTAINER` | Akses Cosmos DB | Tidak |
| `COSMOS_KEY` | Kunci Cosmos DB | Ya |
| `IOT_HUB_EVENTHUB_NAME`, `IOT_HUB_EVENTHUB_CONSUMER_GROUP` | Pembacaan telemetri | Tidak |
| `IOT_HUB_EVENTHUB_ENDPOINT` | String koneksi Event Hubs | Ya |
| `IOT_HUB_HOST`, `IOT_HUB_SERVICE_POLICY` | Direct method (OTA) | Tidak |
| `IOT_HUB_SERVICE_KEY` | Kunci kebijakan `service` | Ya |
| `ADMIN_UPLOAD_TOKEN` | Token unggah firmware dan laporan | Ya |
| `AZURE_BLOB_CONTAINER_URL`, `AZURE_BLOB_SAS_TOKEN` | Checkpoint Event Hubs | SAS: Ya |
| `DASHBOARD_ORIGIN`, `PORT` | Asal CORS dan port (bawaan 3000) | Tidak |

Dashboard membaca alamat API dari `VITE_API_BASE_URL`.

## Menjalankan dan Build 5C

Backend:

```bash
cd KelasC/backend
cargo run
cargo check
cargo build
```

Dashboard:

```bash
cd KelasC/frontend
npm install
npm run dev
npx tsc --noEmit
npm run build
```

Laporan otomatis (Windows PowerShell; butuh Python, GNUPlot, dan MiKTeX):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File KelasC\laporan_otomatis\jalankan.ps1 -Label <label> -Unggah
```

Token diminta lewat prompt tersembunyi dan tidak disimpan.

## Deployment

* Backend: Azure Container Apps (citra dibangun oleh GitHub Actions ke Azure Container Registry)
* Dashboard: Azure Static Web Apps (dideploy otomatis saat push ke `main`)

---

# Keamanan (kedua kelas)

* Rahasia hanya di variabel lingkungan atau berkas yang diabaikan Git. **Jangan** menaruh sandi Wi-Fi, SAS token, kunci perangkat, atau connection string (`EVENTHUB_CONN`, `IOT_SERVICE_CONN`) di repo, README, laporan, atau screenshot
* 5A: `KelasA/src/config.rs` tanpa rahasia; isi nilai asli hanya di salinan lokal
* 5C: kebijakan IoT Hub `service` (Service Connect) untuk pengiriman OTA, CORS dibatasi pada asal dashboard, unggah firmware dan laporan memerlukan token admin
* Gunakan `git add` per file, jangan `git add .`

# Teknologi

| Komponen | Teknologi |
|---|---|
| Perangkat | ESP32-S3, Rust `no_std`, `esp-hal` 1.1.2, `mbedtls-rs` 0.4.0 |
| Model | Python (scikit-learn), regresi logistik int8 |
| Backend | Rust, Axum, Tokio |
| Basis data | Azure Cosmos DB |
| Komunikasi perangkat | Azure IoT Hub (MQTT 3.1.1, TLS 1.2, port 8883) |
| Dashboard | Vite + TypeScript |
| Laporan | Python, GNUPlot, LaTeX |
| CI/CD | GitHub Actions |

# Lisensi dan sumber data

* Data: UCI *Gas Sensor Array Under Flow Modulation* (DOI 10.24432/C5BG7G), CC BY 4.0
