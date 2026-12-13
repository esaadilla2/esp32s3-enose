# Kontrak MQTT v1.0 (DRAF, belum dibekukan) - Azure IoT Hub

Status: usulan 5A. Berlaku setelah disetujui 5C dan dosen.
Bagian bertanda [ISI] belum ditetapkan.

## 1. Identitas
- tenant: [ISI dari dosen], contoh g01
- device_id: [ISI], contoh g01-b01 (sama dengan Device ID di IoT Hub)

## 2. Penyesuaian topik (Panduan bagian 9.5)
IoT Hub tidak mendukung topik iot5/{tenant}/{device_id}/...
Kategori dan subtopik dikirim sebagai properti pesan. tenant dikirim sebagai properti "tenant".

Perangkat ke platform:
`devices/{device_id}/messages/events/category=<kategori>&sub=<subtopik>&tenant=<tenant>&$.ct=application%2Fjson&$.ce=utf-8`

Platform ke perangkat (cloud-to-device), perangkat subscribe:
`devices/{device_id}/messages/devicebound/#` dengan properti category=ota, sub=offer atau chunk.

5C membaca telemetri dari endpoint Event Hub-compatible milik IoT Hub.

| Kategori/sub | Arah | QoS | Laju maksimum (usulan) |
|---|---|---|---|
| telemetry/inference | 5A ke 5C | 1 | 1 per 5 detik |
| telemetry/raw | 5A ke 5C | 0 | 1 per 10 detik |
| telemetry/health | 5A ke 5C | 1 | 1 per menit |
| event/alarm | 5A ke 5C | 1 | jeda minimum 30 detik |
| ota/status, ota/ack | 5A ke 5C | 1 | per kejadian |
| ota/offer, ota/chunk | 5C ke 5A | 1 | lihat kontrak OTA |
| state/online | 5A ke 5C | 1 | saat sambung dan putus |

Cek kuota pesan harian sesuai tier IoT Hub yang dipakai sebelum membekukan laju.

## 3. Keadaan daring
- IoT Hub tidak menyimpan pesan retained. 5C menyimpan keadaan terakhir di basis data.
- Saat sambung: perangkat mengirim status "online".
- Berhenti terkendali: "offline", alasan "shutdown".
- Putus mendadak: Will message (status "offline", alasan "will") ke topik events.

## 4. Medan wajib semua muatan (JSON UTF-8, maksimum 4096 byte)
schema_version ("1.0"), device_id, msg_id (unik per perangkat), ts (ISO 8601 UTC),
ts_sync, uptime_ms, fw_version, mode ("replay"/"live"), synthetic.

## 5. Muatan per jenis
- inference: model_id, model_sha256, tugas ("klasifikasi"), label, label_idx, skor[12],
  nilai (null), nilai_satuan (null), latensi_inferensi_us, sumber_cuplikan.
  Urutan label_idx mengikuti berkas model d1_model.rs.
- raw: kanal[], nilai_adc[], nilai_satuan ("LSB"), resistansi_kohm[], suhu_c, kelembapan_rh.
  Daftar kanal tetap selama satu sesi.
- health: heap_bebas_byte, rssi_dbm, reconnect_count, publish_gagal_count, reset_reason, slot_aktif.
- alarm: jenis ("sensor_gagal", "inferensi_gagal"), tingkat ("info"/"peringatan"/"kritis"),
  nilai_pemicu, ambang, pesan.
- state/online: status, alasan, slot_aktif.

## 6. Validasi di 5C
json_tidak_sah, versi_tidak_dikenal, medan_hilang, tipe_salah, id_tidak_cocok, terlalu_besar.
Duplikat (device_id + msg_id) dibuang dan dihitung. Nilai di luar rentang disimpan dengan tanda di_luar_rentang.
Data synthetic=true tidak masuk statistik laporan.

## 7. Riwayat
| Versi | Tanggal | Disetujui | Perubahan |
|---|---|---|---|
| 1.0 | [ISI] | [5A] / [5C] | Versi awal |