# Kontrak OTA v1.0 (DRAF, belum dibekukan) - Azure IoT Hub

## 1. Jalur
- ota/offer dan ota/chunk: cloud-to-device (5C ke 5A).
- ota/status dan ota/ack: pesan perangkat ke cloud (lihat kontrak MQTT).
- Antrean cloud-to-device per perangkat terbatas (50 pesan): 5C mengirim maksimal 10 potongan,
  lalu menunggu ack sebelum melanjutkan.
- Perangkat menyelesaikan (PUBACK) pesan setelah potongan tertulis ke flash.

## 2. Manifes (ota/offer)
schema_version, campaign_id, device_id, ts, fw_version, fw_version_code, fw_sha256,
fw_size_byte, chunk_size_byte (2048), chunk_count, chunk_encoding ("base64"),
min_fw_version_code, allow_downgrade (false), timeout_unduh_s (900), timeout_self_test_s (120).
Angka 2048, 900, dan 120 adalah usulan.

## 3. Potongan (ota/chunk)
schema_version, campaign_id, device_id, seq (mulai 0), total, data, chunk_sha256.
Ditulis ke offset seq x chunk_size_byte (idempoten).

## 4. Ack (ota/ack)
Medan wajib kontrak MQTT + campaign_id, seq, diterima, chunk_hash_cocok.

## 5. Status (ota/status)
Medan wajib + campaign_id, state, state_sebelumnya, alasan, chunk_diterima, chunk_total,
fw_version_berjalan, fw_version_sasaran, slot_aktif, slot_sasaran.

State: IDLE, OFFERED, DOWNLOADING, VERIFYING, READY_TO_BOOT, REBOOTING, SELF_TEST,
CONFIRMED, FAILED, ROLLED_BACK.

Alasan FAILED: manifes_tidak_sah, versi_turun, ukuran_melebihi_slot, unduh_tidak_lengkap,
hash_tidak_cocok, tulis_flash_gagal.
Alasan ROLLED_BACK: self_test_gagal, self_test_timeout, boot_gagal_watchdog.

## 6. Uji mandiri
Sensor/ADC terbaca wajar, 1 vektor acuan benar, Wi-Fi + MQTT tersambung dan 1 pesan terkirim.

## 7. Riwayat
| Versi | Tanggal | Disetujui | Perubahan |
|---|---|---|---|
| 1.0 | [ISI] | [5A] / [5C] | Versi awal |