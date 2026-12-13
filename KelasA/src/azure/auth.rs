//! Azure IoT Hub Authentication Module
//!
//! Mengimplementasikan pembuatan Shared Access Signature (SAS) Token berbasis HMAC-SHA256,
//! encoding/decoding Base64, percent-encoding (URL encoding) RFC 3986,
//! pembentukan username Azure IoT Hub, serta penanganan lifecycle & expiry token.
//!
//! Seluruh implementasi berjalan dalam mode `no_std`, tanpa dynamic allocation di heap,
//! serta menjamin kredensial rahasia (device key / token lengkap) tidak bocor ke serial log.

use core::fmt::Write as FmtWrite;
use esp_println::println;
use heapless::String as HString;
use sha2::{Digest, Sha256};

// ============================================================================
// ERROR TYPE
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthError {
    /// Buffer output tidak mencukupi untuk menampung hasil
    BufferOverflow,
    /// Format Base64 device key tidak valid
    InvalidBase64,
    /// Format string atau URI tidak valid
    InvalidFormat,
    /// Token sudah melewati batas waktu kadaluarsa
    TokenExpired,
    /// String to sign terlalu panjang
    SignInputTooLarge,
}

// ============================================================================
// HMAC-SHA256 (RFC 2104) - MURNI NO_STD TANPA CRATE EKSTERNAL TAMBAHAN
// ============================================================================

/// Menghitung HMAC-SHA256 sesuai spesifikasi RFC 2104.
/// Memanfaatkan `sha2::Sha256` yang sudah ada di dependensi repository.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut k_prime = [0u8; BLOCK_SIZE];

    if key.len() > BLOCK_SIZE {
        let hash = Sha256::digest(key);
        k_prime[..32].copy_from_slice(&hash);
    } else {
        k_prime[..key.len()].copy_from_slice(key);
    }

    let mut inner_pad = [0u8; BLOCK_SIZE];
    let mut outer_pad = [0u8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        inner_pad[i] = k_prime[i] ^ 0x36;
        outer_pad[i] = k_prime[i] ^ 0x5c;
    }

    let mut inner_hasher = Sha256::new();
    inner_hasher.update(&inner_pad);
    inner_hasher.update(message);
    let inner_hash = inner_hasher.finalize();

    let mut outer_hasher = Sha256::new();
    outer_hasher.update(&outer_pad);
    outer_hasher.update(&inner_hash);
    outer_hasher.finalize().into()
}

// ============================================================================
// BASE64 DECODER & ENCODER (RFC 4648 STANDARD)
// ============================================================================

const B64_CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_char_value(c: u8) -> Result<u8, AuthError> {
    match c {
        b'A'..=b'Z' => Ok(c - b'A'),
        b'a'..=b'z' => Ok(c - b'a' + 26),
        b'0'..=b'9' => Ok(c - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => Err(AuthError::InvalidBase64),
    }
}

/// Decode Base64 string ke buffer byte mentah.
pub fn base64_decode(input: &str, out: &mut [u8]) -> Result<usize, AuthError> {
    let bytes = input.as_bytes();
    let mut clean_len = bytes.len();
    while clean_len > 0 && (bytes[clean_len - 1] == b'=' || bytes[clean_len - 1] == b'\r' || bytes[clean_len - 1] == b'\n') {
        clean_len -= 1;
    }

    let mut in_idx = 0;
    let mut out_idx = 0;

    while in_idx < clean_len {
        let remaining = clean_len - in_idx;
        let c0 = b64_char_value(bytes[in_idx])?;
        let c1 = if remaining > 1 { b64_char_value(bytes[in_idx + 1])? } else { 0 };
        let c2 = if remaining > 2 { b64_char_value(bytes[in_idx + 2])? } else { 0 };
        let c3 = if remaining > 3 { b64_char_value(bytes[in_idx + 3])? } else { 0 };

        if out_idx >= out.len() {
            return Err(AuthError::BufferOverflow);
        }
        out[out_idx] = (c0 << 2) | (c1 >> 4);
        out_idx += 1;

        if remaining > 2 {
            if out_idx >= out.len() {
                return Err(AuthError::BufferOverflow);
            }
            out[out_idx] = ((c1 & 0x0F) << 4) | (c2 >> 2);
            out_idx += 1;
        }

        if remaining > 3 {
            if out_idx >= out.len() {
                return Err(AuthError::BufferOverflow);
            }
            out[out_idx] = ((c2 & 0x03) << 6) | c3;
            out_idx += 1;
        }

        in_idx += 4;
    }

    Ok(out_idx)
}

/// Encode byte slice ke Base64 ASCII string.
pub fn base64_encode(input: &[u8], out: &mut [u8]) -> Result<usize, AuthError> {
    let mut in_idx = 0;
    let mut out_idx = 0;

    while in_idx < input.len() {
        let b0 = input[in_idx];
        let b1 = if in_idx + 1 < input.len() { input[in_idx + 1] } else { 0 };
        let b2 = if in_idx + 2 < input.len() { input[in_idx + 2] } else { 0 };

        let rem = input.len() - in_idx;

        if out_idx + 4 > out.len() {
            return Err(AuthError::BufferOverflow);
        }

        out[out_idx] = B64_CHARS[(b0 >> 2) as usize];
        out[out_idx + 1] = B64_CHARS[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize];
        out[out_idx + 2] = if rem > 1 {
            B64_CHARS[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize]
        } else {
            b'='
        };
        out[out_idx + 3] = if rem > 2 {
            B64_CHARS[(b2 & 0x3F) as usize]
        } else {
            b'='
        };

        out_idx += 4;
        in_idx += 3;
    }

    Ok(out_idx)
}

// ============================================================================
// URL PERCENT-ENCODING (RFC 3986)
// ============================================================================

const HEX_CHARS: &[u8; 16] = b"0123456789ABCDEF";

/// Melakukan percent-encoding URL sesuai standar RFC 3986 (safe: A-Z, a-z, 0-9, '-', '_', '.', '~').
pub fn url_encode(input: &str, out: &mut [u8]) -> Result<usize, AuthError> {
    let mut out_idx = 0;
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            if out_idx >= out.len() {
                return Err(AuthError::BufferOverflow);
            }
            out[out_idx] = b;
            out_idx += 1;
        } else {
            if out_idx + 3 > out.len() {
                return Err(AuthError::BufferOverflow);
            }
            out[out_idx] = b'%';
            out[out_idx + 1] = HEX_CHARS[(b >> 4) as usize];
            out[out_idx + 2] = HEX_CHARS[(b & 0x0F) as usize];
            out_idx += 3;
        }
    }
    Ok(out_idx)
}

// ============================================================================
// AZURE SAS TOKEN GENERATION
// ============================================================================

/// Format SAS Token Azure IoT Hub:
/// `SharedAccessSignature sr={uri}&sig={signature}&se={expiry}`
///
/// Argumen:
/// - `host`: FQDN Azure IoT Hub (contoh: "myhub.azure-devices.net")
/// - `device_id`: Device ID (contoh: "ESP32-001")
/// - `device_key_b64`: Kunci simetris device dalam format Base64
/// - `expiry_epoch_s`: Waktu kedaluwarsa dalam detik Unix Epoch UTC
/// - `out`: Buffer heapless string untuk menampung token hasil
pub fn generate_sas_token<const N: usize>(
    host: &str,
    device_id: &str,
    device_key_b64: &str,
    expiry_epoch_s: u64,
    out: &mut HString<N>,
) -> Result<(), AuthError> {
    out.clear();

    // 1. Resource URI mentah: "{host}/devices/{device_id}"
    let mut raw_uri_buf = [0u8; 128];
    let mut uri_len = 0;
    let host_bytes = host.as_bytes();
    let dev_bytes = device_id.as_bytes();
    let prefix = b"/devices/";

    if host_bytes.len() + prefix.len() + dev_bytes.len() > raw_uri_buf.len() {
        return Err(AuthError::BufferOverflow);
    }
    raw_uri_buf[uri_len..uri_len + host_bytes.len()].copy_from_slice(host_bytes);
    uri_len += host_bytes.len();
    raw_uri_buf[uri_len..uri_len + prefix.len()].copy_from_slice(prefix);
    uri_len += prefix.len();
    raw_uri_buf[uri_len..uri_len + dev_bytes.len()].copy_from_slice(dev_bytes);
    uri_len += dev_bytes.len();

    let raw_uri = core::str::from_utf8(&raw_uri_buf[..uri_len])
        .map_err(|_| AuthError::InvalidFormat)?;

    // 2. Percent-encode Resource URI (misal '/' -> '%2F')
    let mut encoded_uri_buf = [0u8; 192];
    let enc_uri_len = url_encode(raw_uri, &mut encoded_uri_buf)?;
    let encoded_uri = core::str::from_utf8(&encoded_uri_buf[..enc_uri_len])
        .map_err(|_| AuthError::InvalidFormat)?;

    // 3. String to sign: "{encoded_uri}\n{expiry}"
    let mut sign_buf = [0u8; 256];
    let mut sign_len = 0;
    if enc_uri_len + 1 + 20 > sign_buf.len() {
        return Err(AuthError::SignInputTooLarge);
    }
    sign_buf[sign_len..sign_len + enc_uri_len].copy_from_slice(&encoded_uri_buf[..enc_uri_len]);
    sign_len += enc_uri_len;
    sign_buf[sign_len] = b'\n';
    sign_len += 1;

    // Format integer expiry ke string tanpa alokasi
    let mut expiry_num_buf = [0u8; 20];
    let mut temp_val = expiry_epoch_s;
    let mut digits = 0;
    if temp_val == 0 {
        expiry_num_buf[0] = b'0';
        digits = 1;
    } else {
        while temp_val > 0 {
            expiry_num_buf[digits] = b'0' + (temp_val % 10) as u8;
            temp_val /= 10;
            digits += 1;
        }
        expiry_num_buf[..digits].reverse();
    }
    sign_buf[sign_len..sign_len + digits].copy_from_slice(&expiry_num_buf[..digits]);
    sign_len += digits;

    let string_to_sign = &sign_buf[..sign_len];

    // 4. Base64 decode device key
    let mut key_bytes = [0u8; 64];
    let key_len = base64_decode(device_key_b64, &mut key_bytes)?;

    // 5. Hitung HMAC-SHA256
    let hmac_digest = hmac_sha256(&key_bytes[..key_len], string_to_sign);

    // 6. Base64 encode hasil digest HMAC
    let mut sig_b64_buf = [0u8; 48];
    let sig_b64_len = base64_encode(&hmac_digest, &mut sig_b64_buf)?;
    let sig_b64_str = core::str::from_utf8(&sig_b64_buf[..sig_b64_len])
        .map_err(|_| AuthError::InvalidFormat)?;

    // 7. URL percent-encode signature Base64 (misal '+' -> '%2B', '=' -> '%3D')
    let mut enc_sig_buf = [0u8; 96];
    let enc_sig_len = url_encode(sig_b64_str, &mut enc_sig_buf)?;
    let encoded_sig = core::str::from_utf8(&enc_sig_buf[..enc_sig_len])
        .map_err(|_| AuthError::InvalidFormat)?;

    // 8. Rangkai token final: "SharedAccessSignature sr={uri}&sig={sig}&se={expiry}"
    write!(
        out,
        "SharedAccessSignature sr={}&sig={}&se={}",
        encoded_uri,
        encoded_sig,
        expiry_epoch_s
    )
    .map_err(|_| AuthError::BufferOverflow)?;

    Ok(())
}

/// Menghasilkan MQTT Username sesuai spesifikasi Azure IoT Hub:
/// `{host}/{device_id}/?api-version=2021-04-12`
pub fn generate_azure_username<const N: usize>(
    host: &str,
    device_id: &str,
    out: &mut HString<N>,
) -> Result<(), AuthError> {
    out.clear();
    write!(out, "{}/{}/?api-version=2021-04-12", host, device_id)
        .map_err(|_| AuthError::BufferOverflow)?;
    Ok(())
}

// ============================================================================
// SAS TOKEN LIFECYCLE & EXPIRY MANAGER
// ============================================================================

/// Pengelola SAS Token: Menyimpan token aktif, username, waktu kadaluarsa,
/// serta menangani kalkulasi expiry dan kebutuhan regenerasi token.
pub struct SasTokenManager {
    token: HString<256>,
    username: HString<128>,
    expiry_epoch_s: u64,
    ttl_s: u32,
}

impl SasTokenManager {
    /// Membuat instance baru dan langsung menghasilkan SAS Token awal.
    pub fn new(
        host: &str,
        device_id: &str,
        device_key_b64: &str,
        current_epoch_s: u64,
        ttl_s: u32,
    ) -> Result<Self, AuthError> {
        let expiry = current_epoch_s + ttl_s as u64;
        let mut token = HString::new();
        generate_sas_token(host, device_id, device_key_b64, expiry, &mut token)?;

        let mut username = HString::new();
        generate_azure_username(host, device_id, &mut username)?;

        Ok(Self {
            token,
            username,
            expiry_epoch_s: expiry,
            ttl_s,
        })
    }

    /// Mendapatkan referensi token string (untuk MQTT CONNECT password).
    pub fn token(&self) -> &str {
        self.token.as_str()
    }

    /// Mendapatkan referensi username string (untuk MQTT CONNECT username).
    pub fn username(&self) -> &str {
        self.username.as_str()
    }

    /// Waktu kedaluwarsa token (Unix Epoch UTC).
    pub fn expiry_epoch_s(&self) -> u64 {
        self.expiry_epoch_s
    }

    /// Mengecek apakah token saat ini sudah kadaluarsa terhadap timestamp acuan.
    pub fn is_expired(&self, current_epoch_s: u64) -> bool {
        current_epoch_s >= self.expiry_epoch_s
    }

    /// Mengecek apakah token perlu diregenerasi (misal jika sisa waktu < margin ambang batas).
    pub fn needs_refresh(&self, current_epoch_s: u64, margin_s: u64) -> bool {
        current_epoch_s + margin_s >= self.expiry_epoch_s
    }

    /// Melakukan refresh (regenerasi) SAS Token dengan waktu kadaluarsa baru.
    pub fn refresh(
        &mut self,
        host: &str,
        device_id: &str,
        device_key_b64: &str,
        current_epoch_s: u64,
    ) -> Result<(), AuthError> {
        let new_expiry = current_epoch_s + self.ttl_s as u64;
        let mut new_token = HString::new();
        generate_sas_token(host, device_id, device_key_b64, new_expiry, &mut new_token)?;

        self.token = new_token;
        self.expiry_epoch_s = new_expiry;
        Ok(())
    }
}

// ============================================================================
// SELF-TEST SUITE (VERIFIKASI TAHAP 1)
// ============================================================================

/// Menjalankan rangkaian pengujian otomatis terhadap test vector standar Azure IoT Hub.
/// Memastikan algoritma kriptografi dan string formatting 100% presisi tanpa membocorkan kredensial rahasia.
pub fn run_auth_self_test() -> bool {
    println!();
    println!("==================================================");
    println!("=== AZURE IOT HUB AUTH SELF-TEST (TAHAP 1) ===");
    println!("==================================================");

    // 1. Verifikasi HMAC-SHA256 dengan RFC 4231 Test Vector
    let rfc_key = b"Jefe";
    let rfc_data = b"what do ya want for nothing?";
    let expected_hmac = [
        0x5b, 0xdc, 0xc1, 0x46, 0xbf, 0x60, 0x75, 0x4e, 0x6a, 0x04, 0x24, 0x26, 0x08, 0x95,
        0x75, 0xc7, 0x5a, 0x00, 0x3f, 0x08, 0x9d, 0x27, 0x39, 0x83, 0x9d, 0xec, 0x58, 0xb9,
        0x64, 0xec, 0x38, 0x43,
    ];
    let computed_hmac = hmac_sha256(rfc_key, rfc_data);
    if computed_hmac != expected_hmac {
        println!("[ERROR] HMAC-SHA256 test vector MISMATCH!");
        return false;
    }
    println!("[AUTH-TEST] HMAC-SHA256 RFC 4231 verification: PASSED");

    // 2. Verifikasi Base64 Encode & Decode
    let sample_raw = b"Hello Azure IoT Hub ESP32-S3!";
    let mut b64_buf = [0u8; 64];
    let enc_len = match base64_encode(sample_raw, &mut b64_buf) {
        Ok(l) => l,
        Err(_) => {
            println!("[ERROR] Base64 encode failed");
            return false;
        }
    };
    let b64_str = core::str::from_utf8(&b64_buf[..enc_len]).unwrap_or("");
    let mut dec_buf = [0u8; 64];
    let dec_len = match base64_decode(b64_str, &mut dec_buf) {
        Ok(l) => l,
        Err(_) => {
            println!("[ERROR] Base64 decode failed");
            return false;
        }
    };
    if &dec_buf[..dec_len] != sample_raw {
        println!("[ERROR] Base64 roundtrip MISMATCH!");
        return false;
    }
    println!("[AUTH-TEST] Base64 codec verification: PASSED");

    // 3. Verifikasi URL Percent-Encoding
    let test_url_input = "test-hub.azure-devices.net/devices/ESP32-001";
    let mut url_enc_buf = [0u8; 128];
    let url_enc_len = match url_encode(test_url_input, &mut url_enc_buf) {
        Ok(l) => l,
        Err(_) => {
            println!("[ERROR] URL encode failed");
            return false;
        }
    };
    let url_enc_str = core::str::from_utf8(&url_enc_buf[..url_enc_len]).unwrap_or("");
    let expected_url_enc = "test-hub.azure-devices.net%2Fdevices%2FESP32-001";
    if url_enc_str != expected_url_enc {
        println!("[ERROR] URL encode MISMATCH!");
        return false;
    }
    println!("[AUTH-TEST] URL percent-encode verification: PASSED");

    // 4. Verifikasi SAS Token Azure IoT Hub terhadap Test Vector Resmi
    let test_host = "test-hub.azure-devices.net";
    let test_dev = "ESP32-001";
    let test_key = "dGVzdF9kZXZpY2Vfa2V5XzEyMzQ1Njc4OTAxMjM0NTY=";
    let test_expiry: u64 = 1731320000;

    let mut token_buf: HString<256> = HString::new();
    if let Err(e) = generate_sas_token(test_host, test_dev, test_key, test_expiry, &mut token_buf) {
        println!("[ERROR] Gagal generate SAS Token: {:?}", e);
        return false;
    }

    let expected_token = "SharedAccessSignature sr=test-hub.azure-devices.net%2Fdevices%2FESP32-001&sig=IIEWWWx8WA7B8UvEJHWBM%2B3avGrB71p2oCbDpCjyqV8%3D&se=1731320000";
    if token_buf.as_str() != expected_token {
        println!("[ERROR] SAS Token output MISMATCH terhadap test vector!");
        return false;
    }
    println!("[AUTH-TEST] Azure SAS Token generation: PASSED (length: {} bytes)", token_buf.len());

    // 5. Verifikasi Azure Username Generation
    let mut username_buf: HString<128> = HString::new();
    if let Err(e) = generate_azure_username(test_host, test_dev, &mut username_buf) {
        println!("[ERROR] Gagal generate username: {:?}", e);
        return false;
    }
    let expected_username = "test-hub.azure-devices.net/ESP32-001/?api-version=2021-04-12";
    if username_buf.as_str() != expected_username {
        println!("[ERROR] Azure username MISMATCH!");
        return false;
    }
    println!("[AUTH-TEST] Azure Username formatting: PASSED");

    // 6. Verifikasi SasTokenManager (Lifecycle, Expiry, dan Refresh)
    let base_time: u64 = 1731320000;
    let ttl: u32 = 3600;
    let mut manager = match SasTokenManager::new(test_host, test_dev, test_key, base_time, ttl) {
        Ok(m) => m,
        Err(e) => {
            println!("[ERROR] SasTokenManager::new gagal: {:?}", e);
            return false;
        }
    };

    if manager.is_expired(base_time + 100) {
        println!("[ERROR] Token prematurely marked expired!");
        return false;
    }
    if !manager.is_expired(base_time + ttl as u64) {
        println!("[ERROR] Token did not report expired at deadline!");
        return false;
    }
    if !manager.needs_refresh(base_time + 3300, 600) {
        println!("[ERROR] needs_refresh failed to trigger within margin!");
        return false;
    }

    if let Err(e) = manager.refresh(test_host, test_dev, test_key, base_time + 1800) {
        println!("[ERROR] Token refresh failed: {:?}", e);
        return false;
    }
    if manager.expiry_epoch_s() != base_time + 1800 + ttl as u64 {
        println!("[ERROR] Refreshed expiry calculation mismatch!");
        return false;
    }

    println!("[AUTH-TEST] SasTokenManager lifecycle & expiry: PASSED");
    println!("=== SEMUA UJI TAHAP 1 AUTH BERHASIL (PASSED) ===");
    println!("==================================================");
    println!();
    true
}

