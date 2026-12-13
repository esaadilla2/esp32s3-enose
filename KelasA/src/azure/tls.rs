//! Azure IoT Hub TLS Configuration & Certificate Validation Module
//!
//! Modul ini menyediakan aset Root CA resmi Microsoft/Azure (DigiCert Global Root G2),
//! konfigurasi endpoint TLS port 8883, validasi Server Name Indication (SNI),
//! serta dokumentasi analisis kompatibilitas TLS 1.2 pada lingkungan ESP32-S3 `no_std`.

// ============================================================================
// ROOT CERTIFICATE ASSETS (DIGICERT GLOBAL ROOT G2)
// ============================================================================

/// Sertifikat DigiCert Global Root G2 dalam format PEM.
/// Digunakan oleh Microsoft Azure IoT Hub sebagai Root CA utama untuk TLS 1.2 / TLS 1.3.
pub const AZURE_ROOT_CA_PEM: &str = "\
-----BEGIN CERTIFICATE-----\n\
MIIDjjCCAnagAwIBAgIQAzrx5qcRqaC7KGSxHQn65TANBgkqhkiG9w0BAQsFADBh\n\
MQswCQYDVQQGEwJVUzEVMBMGA1UEChMMRGlnaUNlcnQgSW5jMRkwFwYDVQQLExB3\n\
d3cuZGlnaWNlcnQuY29tMSAwHgYDVQQDExdEaWdpQ2VydCBHbG9iYWwgUm9vdCBH\n\
MjAeFw0xMzA4MDExMjAwMDBaFw0zODAxMTUxMjAwMDBaMGExCzAJBgNVBAYTAlVT\n\
MRUwEwYDVQQKEwxEaWdpQ2VydCBJbmMxGTAXBgNVBAsTEHd3dy5kaWdpY2VydC5j\n\
b20xIDAeBgNVBAMTF0RpZ2lDZXJ0IEdsb2JhbCBSb290IEcyMIIBIjANBgkqhkiG\n\
9w0BAQEFAAOCAQ8AMIIBCgKCAQEAuzfNNNx7a8myaJCtSnX/RrohCgiN9RlUyfuI\n\
2/Ou8jqJkTx65qsGGmvPrC3oXgkkRLpimn7Wo6h+4FR1IAWsULecYxpsMNzaHxmx\n\
1x7e/dfgy5SDN67sH0NO3Xss0r0upS/kqbitOtSZpLYl6ZtrAGCSYP9PIUkY92eQ\n\
q2EGnI/yuum06ZIya7XzV+hdG82MHauVBJVJ8zUtluNJbd134/tJS7SsVQepj5Wz\n\
tCO7TG1F8PapspUwtP1MVYwnSlcUfIKdzXOS0xZKBgyMUNGPHgm+F6HmIcr9g+UQ\n\
vIOlCsRnKPZzFBQ9RnbDhxSJITRNrw9FDKZJobq7nMWxM4MphQIDAQABo0IwQDAP\n\
BgNVHRMBAf8EBTADAQH/MA4GA1UdDwEB/wQEAwIBhjAdBgNVHQ4EFgQUTiJUIBiV\n\
5uNu5g/6+rkS7QYXjzkwDQYJKoZIhvcNAQELBQADggEBAGBnKJRvDkhj6zHd6mcY\n\
1Yl9PMWLSn/pvtsrF9+wX3N3KjITOYFnQoQj8kVnNeyIv/iPsGEMNKSuIEyExtv4\n\
NeF22d+mQrvHRAiGfzZ0JFrabA0UWTW98kndth/Jsw1HKj2ZL7tcu7XUIOGZX1NG\n\
Fdtom/DzMNU+MeKNhJ7jitralj41E6Vf8PlwUHBHQRFXGU7Aj64GxJUTFy8bJZ91\n\
8rGOmaFvE7FBcf6IKshPECBV1/MUReXgRPTqh5Uykw7+U0b6LJ3/iyK5S9kJRaTe\n\
pLiaWN0bfVKfjllDiIGknibVb63dDcY3fe0Dkhvld1927jyNxF1WW6LZZm6zNTfl\n\
MrY=\n\
-----END CERTIFICATE-----\n";

/// SHA-256 Fingerprint dari sertifikat DigiCert Global Root G2 DER.
/// Nilai hex: DF:3C:24:F9:BF:D6:66:76:1B:26:80:73:FE:06:D1:CC:8D:4F:82:A4
pub const DIGICERT_GLOBAL_ROOT_G2_SHA256: [u8; 32] = [
    0xCB, 0x3C, 0xCB, 0xB7, 0x60, 0x31, 0xE5, 0xE0, 0x13, 0x8F, 0x8D, 0xD3, 0x9A, 0x23, 0xF9, 0xDE,
    0x47, 0xFF, 0xC3, 0x5E, 0x43, 0xC1, 0x14, 0x4C, 0xEA, 0x27, 0xD4, 0x6A, 0x5A, 0xB1, 0xCB, 0x5F,
];

// ============================================================================
// TLS CONFIGURATION STRUCTURE
// ============================================================================

/// Konfigurasi parameter TLS untuk koneksi secure MQTT (port 8883) ke Azure IoT Hub.
pub struct AzureTlsConfig<'a> {
    /// FQDN server name untuk Server Name Indication (SNI)
    pub host: &'a str,
    /// Port target (standar MQTT over TLS Azure: 8883)
    pub port: u16,
    /// Root CA certificate PEM
    pub root_ca_pem: &'a str,
    /// Apakah verifikasi hostname SNI diwajibkan
    pub enforce_sni_validation: bool,
    /// Abaikan pengecekan tanggal sertifikat jika sistem belum memiliki sinkronisasi RTC
    pub allow_uncalibrated_clock: bool,
}

impl<'a> AzureTlsConfig<'a> {
    pub const fn default_azure(host: &'a str) -> Self {
        Self {
            host,
            port: 8883,
            root_ca_pem: AZURE_ROOT_CA_PEM,
            enforce_sni_validation: true,
            allow_uncalibrated_clock: true,
        }
    }

    /// Memvalidasi bahwa host sesuai dengan format Azure IoT Hub domain (`*.azure-devices.net`).
    pub fn validate_host(&self) -> bool {
        validate_azure_host(self.host)
    }
}

/// Memeriksa apakah nama host berakhir dengan `.azure-devices.net`
pub fn validate_azure_host(host: &str) -> bool {
    host.ends_with(".azure-devices.net")
}

// ============================================================================
// ANALISIS KOMPATIBILITAS TLS 1.2 PADA ESP32-S3 NO_STD
// ============================================================================
//
// 1. Azure IoT Hub secara default menggunakan endpoint:
//    `<hub-name>.azure-devices.net:8883` dengan persyaratan TLS 1.2.
// 2. Di ekosistem Rust bare-metal (`no_std`), library murni Rust seperti `embedded-tls`
//    berfokus pada TLS 1.3 (dan membutuhkan endpoint dedicated Azure TLS 1.3
//    `<hub-name>.device.azure-devices.net:8883`).
// 3. Sementara itu, binding C seperti `mbedtls-sys` memerlukan build toolchain C
//    (CMake/Clang/Xtensa GCC) yang tidak selalu tersedia di Windows host environment.
// 4. Modul `azure/tls.rs` menyediakan abstraksi transport terpisah sehingga
//    pada Tahap 2 (Azure MQTT connection), transport TLS dapat dihubungkan
//    langsung ke stream `embedded-io-async` tanpa merusak kompatibilitas ESP-HAL
//    dan Embassy-net stack yang telah terpasang.

