# Kartu Data D1: Gas Sensor Array Under Flow Modulation

## K1. Identitas
| Butir | Isi |
|---|---|
| Nama resmi | Gas Sensor Array Under Flow Modulation |
| Tautan | https://archive.ics.uci.edu/dataset/308/gas+sensor+array+under+flow+modulation |
| DOI | 10.24432/C5BG7G |
| Donatur | Andrey Ziyatdinov dan Jordi Fonollosa (9 September 2014) |
| Lisensi | CC BY 4.0 |
| Tanggal unduh | 13 Desember 2026 |

## K2. Berkas
| Berkas | Ukuran (byte) | SHA-256 |
|---|---|---|
| gas+sensor+array+under+flow+modulation.zip | 4790478 | 7b062960dbef1a9e8aefc62bc7dbac09bdadb8cbb40793cf2b8e122da1862f90 |
| features.csv | 206294 | 2bb992aded17f698e84dc34c86dfdb17e7bdbae64ae7ef60d8c3eb47e494f7a7 |
| rawdata.csv.gz | 4759977 | ed2aae124aa733fd475af0ede16431252103e15644fb43d519bb322800c3925d |

## K3. Jumlah data (hasil hitungan sendiri)
| Berkas | Baris data | Kolom | Keterangan |
|---|---|---|---|
| features.csv | 58 | 439 | 58 pengukuran; 7 kolom keterangan + 432 fitur |
| rawdata.csv.gz | 928 | 7509 | 58 pengukuran x 16 sensor; 9 kolom keterangan + 7500 titik waktu |

## K4. Kolom, satuan, dan peran
| Kolom | Arti | Satuan | Peran |
|---|---|---|---|
| sensor (rawdata) | Nomor/nama sensor | - | Keterangan |
| sample (rawdata) | Pengenal sampel | - | Keterangan |
| exp | Nomor percobaan di log laboratorium | - | Pengenal baris, bukan masukan |
| batch | Sesi pengukuran | - | Pengenal kelompok |
| ace_conc, eth_conc | Konsentrasi aseton dan etanol | vol.% | Bukan masukan (membocorkan label) |
| gas | Golongan: air, murni, campuran (4 nilai) | - | Bukan masukan |
| lab | Kelas sampel (12 nilai) | - | **Target** |
| col | Kode warna kelas untuk grafik | - | Bukan masukan (membocorkan label) |
| S<j>_max, S<j>_r<k>_Alf, S<j>_r<k>_Ahf | Fitur sensor j, siklus napas k (1-13) | ternormalisasi | **Masukan** (432 fitur) |
| dR_t1 sampai dR_t7500 (rawdata) | Deret waktu resistansi ternormalisasi | - | Tidak dipakai bila memakai features.csv |

## K5. Distribusi kelas (kolom lab)
| Kelas | Jumlah | Kelas | Jumlah |
|---|---|---|---|
| air | 8 | ace-0.1-eth-0.3 | 5 |
| eth-0.1 | 6 | ace-0.3-eth-0.1 | 5 |
| ace-0.1 | 6 | eth-0.3 | 4 |
| ace-0.3 | 6 | ace-0.1-eth-0.1 | 4 |
| eth-1 | 5 | ace-1 | 3 |
| ace-0.1-eth-1 | 3 | ace-1-eth-0.1 | 3 |

Total 58. Kelas paling jarang: ace-1, ace-0.1-eth-1, dan ace-1-eth-0.1 (masing-masing 3 sampel).

Golongan (kolom gas): air 8, ethanol 15, acetone 15, mixture 20.

## K6. Nilai hilang, rentang nilai, dan baris dibuang
- Nilai hilang: 0 pada features.csv dan 0 pada rawdata.csv.gz; nilai non-finite (`NaN`/`Inf`): 0 pada keduanya.
- Konsentrasi (`ace_conc`, `eth_conc`) berada dalam rentang 0 sampai 1 vol.%.
- Rentang 432 fitur numerik (`features.csv`, 58 baris): minimum `-0.10879`, maksimum `6.12976`.
- Rentang 7500 titik deret waktu `dR_t1..dR_t7500` (`rawdata.csv.gz`, 928 baris): minimum `-0.15177`, maksimum `6.09739`.
- Baris dibuang: 0.

## K7. Variabel pengelompokan
Kolom `batch`, dengan GroupKFold 5 lipatan (satu batch utuh menjadi data uji).

| Batch | Jumlah |
|---|---|
| day-1-morning | 19 |
| day-2-morning | 10 |
| day-2-afternoon | 10 |
| day-3-morning | 11 |
| day-4-afternoon | 8 |

Alasan: pengukuran dalam satu sesi berbagi kondisi lingkungan yang sama. Pembagian acak akan menempatkan data satu sesi di sisi latih dan uji sekaligus.

Catatan: day-2-morning dan day-2-afternoon berasal dari hari yang sama. Keduanya diperlakukan sebagai batch terpisah mengikuti protokol panduan (5 lipatan).

## K8. Selisih terhadap metadata laman UCI
Tidak ditemukan selisih pada jumlah pengukuran (58), jumlah fitur (432), jumlah atribut mentah per pengukuran (16 x 7500 = 120000), jumlah kelas (12), maupun ukuran batch (19, 10, 10, 11, 8).

## Skrip pembangkit
`tools/tinyml/m1.py` (hash berkas) dan `tools/tinyml/m1b.py` (distribusi dan nilai hilang).
