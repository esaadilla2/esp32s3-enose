pub const WIFI_NETWORKS: &[(&str, &str)] = &[
    ("wifi1", "pass1"),
    ("wifi2", "pass2"),
    ("WIFI_CADANGAN_2", "PASSWORD_CADANGAN_2"),
    ("WIFI_CADANGAN_3", "PASSWORD_CADANGAN_3"),
    ("WIFI_CADANGAN_4", "PASSWORD_CADANGAN_4"),
];

// Pertahankan token ThingsBoard lama selama masa transisi.
pub const TB_ACCESS_TOKEN: &str = "xxxxx";

// ============================================================================
// KONFIGURASI MICROSOFT AZURE IOT HUB (MIGRASI FIRMWARE)
// ============================================================================

/// Hostname FQDN Azure IoT Hub.
/// Contoh: "coffee-enose-hub.azure-devices.net"
pub const AZURE_IOT_HOST: &str = "xxx";

/// Device ID Azure IoT Hub.
pub const AZURE_DEVICE_ID: &str = "xxx";

/// Primary / Secondary Key Device dalam format Base64.
/// Ganti dengan Primary Key perangkat dari Azure Portal / Azure CLI.
pub const AZURE_DEVICE_KEY: &str = "xxxx";

/// Masa berlaku SAS Token dalam detik (contoh: 86400 = 24 jam).
pub const AZURE_SAS_TOKEN_TTL_SECS: u32 = 86400;

/// Base Epoch timestamp (Unix epoch in seconds).
/// Digunakan sebagai titik awal kalkulasi waktu sebelum sinkronisasi SNTP.
pub const BASE_EPOCH_TIMESTAMP: u64 = 1731320000;
