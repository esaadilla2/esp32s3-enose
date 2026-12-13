//! Azure IoT Hub Integration Module
//!
//! Submodul:
//! - `auth`: Pembuatan SAS Token, HMAC-SHA256, Base64 codec, URL percent-encoding, dan manajemen expiry token.
//! - `tls`: Konfigurasi TLS 1.2 / TLS 1.3, Root CA (DigiCert Global Root G2), dan validasi sertifikat.
//! - `mqtt`: (Tahap 2) Azure MQTT connection loop, TCP, TLS, CONNECT, dan reconnection.
//! - `telemetry`: (Tahap 3) Migrasi telemetri gas & TinyML ke format Azure IoT Hub.

pub mod auth;
pub mod tls;

// Re-export tipe-tipe utama untuk kemudahan penggunaan
pub use auth::{
    generate_azure_username, generate_sas_token, hmac_sha256, run_auth_self_test, AuthError,
    SasTokenManager,
};
pub use tls::{AzureTlsConfig, AZURE_ROOT_CA_PEM, validate_azure_host};

