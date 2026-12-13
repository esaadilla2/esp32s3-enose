use axum::Json;
use axum::extract::{Multipart, Path};
use axum::http::StatusCode;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use sha2::{Digest, Sha256};

use std::sync::atomic::{AtomicU64, Ordering};

static UPLOAD_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

const MAX_FIRMWARE_SIZE: usize = 5 * 1024 * 1024;

#[derive(Debug, Serialize)]
pub struct ReportResponse {
    pub id: i64,
    pub device_id: String,
    pub timestamp: String,
    pub classification: String,
    pub confidence: f64,
}

#[derive(Debug, Serialize)]
pub struct StatsResponse {
    pub active_devices: i64,
    pub total_records: i64,
    pub average_confidence: f64,
}

#[derive(Debug, Serialize)]
pub struct FirmwareMetadata {
    pub device_id: String,
    pub version: String,
    pub filename: String,
    pub size: usize,
    pub sha256: String,
}

// Hanya mengizinkan karakter yang aman untuk versi firmware.
fn is_valid_firmware_version(version: &str) -> bool {
    !version.is_empty()
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
}

fn calculate_sha256(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    format!("{:x}", hasher.finalize())
}
fn firmware_hash_matches(data: &[u8], expected_hash: &str) -> bool {
    let actual_hash = calculate_sha256(data);
    actual_hash.eq_ignore_ascii_case(expected_hash)
}

#[cfg(test)]
mod firmware_hash_tests {
    use super::*;

    #[test]
    fn accepts_matching_hash() {
        let data = b"firmware-test";
        let expected_hash = calculate_sha256(data);

        assert!(firmware_hash_matches(data, &expected_hash));
    }

    #[test]
    fn rejects_modified_firmware() {
        let original = b"firmware-test";
        let modified = b"FIRMWARE-RUSAK";
        let expected_hash = calculate_sha256(original);

        assert!(!firmware_hash_matches(modified, &expected_hash));
    }
}

// ============================================================
// GET REPORTS
// ============================================================

pub async fn get_reports() -> Result<Json<Vec<ReportResponse>>, StatusCode> {
    let documents = crate::cosmos::get_reports().await.map_err(|error| {
        eprintln!("Gagal mengambil report dari Cosmos DB: {}", error);
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let mut result = Vec::new();

    for document in documents {
        let id = document["id"]
            .as_str()
            .and_then(|value| {
                value
                    .rsplit('-')
                    .next()
                    .and_then(|number| number.parse::<i64>().ok())
            })
            .unwrap_or(0);

        let device_id = document["device_id"].as_str().unwrap_or("").to_string();

        let timestamp = document["timestamp"].as_str().unwrap_or("").to_string();

        let classification = document["classification"]
            .as_str()
            .unwrap_or("")
            .to_string();

        let confidence = document["confidence"].as_f64().unwrap_or(0.0);

        result.push(ReportResponse {
            id,
            device_id,
            timestamp,
            classification,
            confidence,
        });
    }

    result.sort_by(|a, b| b.id.cmp(&a.id));

    println!("{} report diambil dari Cosmos DB", result.len());

    Ok(Json(result))
}

// ============================================================
// GET STATS
// ============================================================

pub async fn get_stats() -> Result<Json<StatsResponse>, StatusCode> {
    let (active_devices, total_records, average_confidence) =
        crate::cosmos::get_stats().await.map_err(|error| {
            eprintln!("Gagal mengambil stats dari Cosmos DB: {}", error);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    println!(
        "Stats API dari Cosmos | devices={} records={} average={}",
        active_devices, total_records, average_confidence
    );

    Ok(Json(StatsResponse {
        active_devices,
        total_records,
        average_confidence,
    }))
}

// ============================================================
// GENERATE PDF REPORT
// ============================================================

pub async fn generate_pdf() -> Response {
    println!("Mengambil data PDF dari Cosmos DB...");

    let reports = match crate::cosmos::get_reports_for_pdf().await {
        Ok(data) => data,
        Err(error) => {
            eprintln!("Gagal mengambil data dari Cosmos: {:?}", error);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal mengambil data dari Cosmos DB",
            )
                .into_response();
        }
    };

    let pdf = match crate::pdf::generate_report_pdf(&reports) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("Gagal membuat PDF: {:?}", error);
            return (StatusCode::INTERNAL_SERVER_ERROR, "Gagal membuat PDF").into_response();
        }
    };

    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/pdf"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"classification_report.pdf\"",
            ),
        ],
        pdf,
    )
        .into_response()
}

// ============================================================
// UPLOAD FIRMWARE
// ============================================================

fn is_valid_device_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
#[axum::debug_handler]
pub async fn upload_firmware(headers: axum::http::HeaderMap, mut multipart: Multipart) -> Response {
    let expected_token = match std::env::var("ADMIN_UPLOAD_TOKEN") {
        Ok(token) if !token.trim().is_empty() => token,
        _ => {
            eprintln!("ADMIN_UPLOAD_TOKEN belum dikonfigurasi");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Autentikasi upload belum dikonfigurasi",
            )
                .into_response();
        }
    };

    let provided_token = headers
        .get("X-Upload-Token")
        .and_then(|value| value.to_str().ok());

    match provided_token {
        Some(token) if token == expected_token => {}
        _ => {
            return (StatusCode::UNAUTHORIZED, "Autentikasi upload tidak valid").into_response();
        }
    }

    let mut version = String::new();
    let mut device_id = String::new();
    let mut firmware_data: Option<Vec<u8>> = None;

    // 1. Baca multipart.
    loop {
        let mut field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(error) => {
                eprintln!("Gagal membaca multipart: {}", error);
                return (
                    StatusCode::BAD_REQUEST,
                    "Format upload multipart tidak valid",
                )
                    .into_response();
            }
        };

        let field_name = field.name().unwrap_or("").to_string();

        match field_name.as_str() {
            "version" => {
                if !version.is_empty() {
                    return (
                        StatusCode::BAD_REQUEST,
                        "Field version tidak boleh duplikat",
                    )
                        .into_response();
                }

                match field.text().await {
                    Ok(value) => version = value.trim().to_string(),
                    Err(_) => {
                        return (StatusCode::BAD_REQUEST, "Gagal membaca version").into_response();
                    }
                }
            }

            "device_id" => {
                if !device_id.is_empty() {
                    return (
                        StatusCode::BAD_REQUEST,
                        "Field device_id tidak boleh duplikat",
                    )
                        .into_response();
                }

                match field.text().await {
                    Ok(value) => device_id = value.trim().to_string(),
                    Err(_) => {
                        return (StatusCode::BAD_REQUEST, "Gagal membaca device_id")
                            .into_response();
                    }
                }
            }

            "firmware" => {
                if firmware_data.is_some() {
                    return (
                        StatusCode::BAD_REQUEST,
                        "File firmware tidak boleh duplikat",
                    )
                        .into_response();
                }

                let mut data = Vec::new();

                loop {
                    let chunk = match field.chunk().await {
                        Ok(Some(chunk)) => chunk,
                        Ok(None) => break,
                        Err(error) => {
                            eprintln!("Gagal membaca file firmware: {}", error);
                            return (StatusCode::BAD_REQUEST, "Gagal membaca file firmware")
                                .into_response();
                        }
                    };

                    if data.len() + chunk.len() > MAX_FIRMWARE_SIZE {
                        return (
                            StatusCode::PAYLOAD_TOO_LARGE,
                            "Ukuran firmware melebihi batas 5 MB",
                        )
                            .into_response();
                    }

                    data.extend_from_slice(&chunk);
                }

                firmware_data = Some(data);
            }

            _ => {
                return (StatusCode::BAD_REQUEST, "Field multipart tidak dikenal").into_response();
            }
        }
    }

    // 2. Validasi input.
    if version.is_empty() || !is_valid_firmware_version(&version) {
        return (
            StatusCode::BAD_REQUEST,
            "Version firmware kosong atau formatnya tidak valid",
        )
            .into_response();
    }

    if !is_valid_device_id(&device_id) {
        return (
            StatusCode::BAD_REQUEST,
            "Device ID kosong atau formatnya tidak valid",
        )
            .into_response();
    }

    let data = match firmware_data {
        Some(data) if !data.is_empty() => data,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                "File firmware tidak ditemukan atau kosong",
            )
                .into_response();
        }
    };

    let sha256 = calculate_sha256(&data);
    let size = data.len();
    let filename = format!("firmware-{}-{}.bin", device_id, version);
    let filepath = std::path::Path::new("firmware").join(&filename);

    // 3. Periksa metadata SEBELUM menyentuh file yang sudah ada.
    let existing_metadata = match crate::cosmos::get_firmware_metadata(&device_id).await {
        Ok(items) => items,
        Err(error) => {
            eprintln!("Gagal memeriksa metadata firmware: {}", error);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal memeriksa metadata firmware di Cosmos DB",
            )
                .into_response();
        }
    };

    let existing = existing_metadata
        .iter()
        .find(|item| item["version"].as_str() == Some(version.as_str()));

    if let Some(existing) = existing {
        let existing_hash = existing["sha256"].as_str().unwrap_or("");

        // Versi yang sama tidak boleh menunjuk ke isi firmware berbeda.
        if existing_hash != sha256 {
            return (
                StatusCode::CONFLICT,
                "Versi firmware sudah terdaftar dengan isi berbeda",
            )
                .into_response();
        }

        // Gunakan nama file yang tersimpan di metadata,
        // agar kompatibel dengan firmware yang diunggah sebelum perubahan nama.
        let existing_filename = match existing["filename"].as_str() {
            Some(name) => name,
            None => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Nama file firmware tidak tersedia di metadata",
                )
                    .into_response();
            }
        };

        let safe_existing_filename = !existing_filename.is_empty()
            && !existing_filename.chars().any(char::is_control)
            && std::path::Path::new(existing_filename)
                .file_name()
                .and_then(|name| name.to_str())
                == Some(existing_filename);

        if !safe_existing_filename {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Nama file firmware pada metadata tidak valid",
            )
                .into_response();
        }

        let existing_filepath = std::path::Path::new("firmware").join(existing_filename);

        let existing_file = match std::fs::read(&existing_filepath) {
            Ok(file) => file,
            Err(error) => {
                eprintln!(
                    "Metadata ada tetapi file firmware tidak dapat dibaca: {}",
                    error
                );
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Metadata firmware ada tetapi file tidak tersedia",
                )
                    .into_response();
            }
        };

        if !firmware_hash_matches(&existing_file, existing_hash)
            || !firmware_hash_matches(&existing_file, &sha256)
        {
            eprintln!(
                "Hash file lokal tidak cocok dengan metadata atau upload: {}",
                existing_filename
            );

            return (
                StatusCode::CONFLICT,
                "Isi file lokal berbeda dari metadata firmware",
            )
                .into_response();
        }

        // Upload ulang identik: sukses tanpa menulis ulang file atau metadata.
        return (
            StatusCode::OK,
            Json(FirmwareMetadata {
                device_id,
                version,
                filename: existing_filename.to_string(),
                size: existing_file.len(),
                sha256,
            }),
        )
            .into_response();
    }

    // 4. Siapkan folder penyimpanan.
    if let Err(error) = std::fs::create_dir_all("firmware") {
        eprintln!("Gagal membuat folder firmware: {}", error);
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Gagal membuat folder firmware",
        )
            .into_response();
    }

    // Jika ada file yatim dari percobaan terdahulu, jangan timpa
    // jika isinya berbeda.
    let mut created_file = false;

    if filepath.exists() {
        let existing_file = match std::fs::read(&filepath) {
            Ok(file) => file,
            Err(error) => {
                eprintln!("Gagal membaca file yang sudah ada: {}", error);
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Gagal memeriksa file firmware yang sudah ada",
                )
                    .into_response();
            }
        };

        if calculate_sha256(&existing_file) != sha256 {
            return (
                StatusCode::CONFLICT,
                "File firmware versi ini sudah ada dengan isi berbeda",
            )
                .into_response();
        }
    } else {
        // Tulis ke file sementara terlebih dahulu, lalu rename.
        let upload_id = UPLOAD_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);

        let temp_path = std::path::Path::new("firmware").join(format!(
            ".upload-{}-{}-{}-{}.tmp",
            device_id, version, sha256, upload_id
        ));

        if let Err(error) = std::fs::write(&temp_path, &data) {
            eprintln!("Gagal menulis file sementara: {}", error);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal menulis file firmware sementara",
            )
                .into_response();
        }

        match std::fs::rename(&temp_path, &filepath) {
            Ok(()) => created_file = true,
            Err(error) => {
                let _ = std::fs::remove_file(&temp_path);

                eprintln!("Gagal memindahkan file firmware: {}", error);
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Gagal menyimpan file firmware",
                )
                    .into_response();
            }
        }
    }

    // 5. Simpan metadata.
    let save_result =
        crate::cosmos::save_firmware_metadata(&device_id, &version, &filename, size, &sha256).await;

    if let Err(error_message) = save_result.map_err(|error| error.to_string()) {
        eprintln!("Gagal menyimpan metadata firmware: {}", error_message);

        // Periksa apakah request lain sudah menyimpan metadata yang sama.
        let latest_metadata = crate::cosmos::get_firmware_metadata(&device_id).await;

        if let Ok(items) = latest_metadata {
            if let Some(item) = items
                .iter()
                .find(|item| item["version"].as_str() == Some(version.as_str()))
            {
                if item["sha256"].as_str() == Some(sha256.as_str()) {
                    let saved_filename = match item["filename"].as_str() {
                        Some(name)
                            if !name.is_empty()
                                && std::path::Path::new(name)
                                    .file_name()
                                    .and_then(|value| value.to_str())
                                    == Some(name) =>
                        {
                            name
                        }
                        _ => {
                            return (
                                StatusCode::INTERNAL_SERVER_ERROR,
                                "Nama file pada metadata firmware tidak valid",
                            )
                                .into_response();
                        }
                    };

                    let saved_filepath = std::path::Path::new("firmware").join(saved_filename);

                    let saved_file = match std::fs::read(&saved_filepath) {
                        Ok(file) => file,
                        Err(_) => {
                            if created_file {
                                let _ = std::fs::remove_file(&filepath);
                            }

                            return (
                                StatusCode::INTERNAL_SERVER_ERROR,
                                "File pada metadata firmware tidak tersedia",
                            )
                                .into_response();
                        }
                    };

                    if !firmware_hash_matches(&saved_file, &sha256) {
                        if created_file {
                            let _ = std::fs::remove_file(&filepath);
                        }

                        return (
                            StatusCode::CONFLICT,
                            "Hash file pada metadata firmware tidak cocok",
                        )
                            .into_response();
                    }

                    return (
                        StatusCode::OK,
                        Json(FirmwareMetadata {
                            device_id,
                            version,
                            filename: saved_filename.to_string(),
                            size: saved_file.len(),
                            sha256,
                        }),
                    )
                        .into_response();
                }

                // Metadata versi ini ternyata sudah ada dengan hash berbeda.
                if created_file {
                    let _ = std::fs::remove_file(&filepath);
                }

                return (
                    StatusCode::CONFLICT,
                    "Versi firmware sudah terdaftar dengan isi berbeda",
                )
                    .into_response();
            }
        }

        // Hapus file baru milik request ini jika metadata gagal disimpan.
        if created_file {
            let _ = std::fs::remove_file(&filepath);
        }

        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Gagal menyimpan metadata firmware ke Cosmos DB",
        )
            .into_response();
    }

    println!(
        "Firmware tersimpan | device={} version={} size={} sha256={}",
        device_id, version, size, sha256
    );

    (
        StatusCode::OK,
        Json(FirmwareMetadata {
            device_id,
            version,
            filename,
            size,
            sha256,
        }),
    )
        .into_response()
}

// ============================================================
// DOWNLOAD FIRMWARE
// ============================================================

pub async fn download_firmware(Path((device_id, version)): Path<(String, String)>) -> Response {
    if !is_valid_device_id(&device_id) {
        return (StatusCode::BAD_REQUEST, "Format device_id tidak valid").into_response();
    }

    if !is_valid_firmware_version(&version) {
        return (StatusCode::BAD_REQUEST, "Format version tidak valid").into_response();
    }

    let metadata = match crate::cosmos::get_firmware_metadata(&device_id).await {
        Ok(items) => items,
        Err(error) => {
            eprintln!("Gagal mengambil metadata firmware: {}", error);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal mengambil metadata firmware",
            )
                .into_response();
        }
    };

    let firmware = match metadata
        .iter()
        .find(|item| item["version"].as_str() == Some(version.as_str()))
    {
        Some(item) => item,
        None => {
            return (StatusCode::NOT_FOUND, "Metadata firmware tidak ditemukan").into_response();
        }
    };

    let filename = match firmware["filename"].as_str() {
        Some(value)
            if !value.is_empty()
                && !value.chars().any(char::is_control)
                && std::path::Path::new(value)
                    .file_name()
                    .and_then(|name| name.to_str())
                    == Some(value) =>
        {
            value
        }
        _ => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Nama file firmware tidak valid",
            )
                .into_response();
        }
    };

    let expected_hash = match firmware["sha256"].as_str() {
        Some(value) if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) => value,
        _ => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "SHA-256 firmware tidak valid di metadata",
            )
                .into_response();
        }
    };

    let filepath = std::path::Path::new("firmware").join(filename);

    let data = match tokio::fs::read(&filepath).await {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (StatusCode::NOT_FOUND, "File firmware tidak ditemukan").into_response();
        }
        Err(error) => {
            eprintln!("Gagal membaca firmware: {}", error);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal membaca file firmware",
            )
                .into_response();
        }
    };

    if firmware["size"].as_u64() != Some(data.len() as u64) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Ukuran firmware tidak cocok dengan metadata",
        )
            .into_response();
    }

    if !firmware_hash_matches(&data, expected_hash) {
        eprintln!(
            "SHA-256 firmware tidak cocok | device={} version={}",
            device_id, version
        );

        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Verifikasi integritas firmware gagal",
        )
            .into_response();
    }

    let disposition = format!("attachment; filename=\"{}\"", filename);

    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_DISPOSITION, disposition.as_str()),
        ],
        data,
    )
        .into_response()
}

// ============================================================
// CHECK FIRMWARE AVAILABILITY FOR OTA
// ============================================================

pub async fn check_firmware(Path((device_id, version)): Path<(String, String)>) -> Response {
    if !is_valid_firmware_version(&version) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "available": false,
                "message": "Format version tidak valid"
            })),
        )
            .into_response();
    }

    if !is_valid_device_id(&device_id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "available": false,
                "message": "Format device ID tidak valid"
            })),
        )
            .into_response();
    }

    let metadata = match crate::cosmos::get_firmware_metadata(&device_id).await {
        Ok(items) => items,
        Err(error) => {
            eprintln!("Gagal mengambil metadata firmware: {}", error);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "available": false,
                    "message": "Gagal mengambil metadata firmware dari Cosmos DB"
                })),
            )
                .into_response();
        }
    };

    let firmware = match metadata
        .iter()
        .find(|item| item["version"].as_str() == Some(version.as_str()))
    {
        Some(firmware) => firmware,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({
                    "available": false,
                    "version": version,
                    "message": "Metadata firmware tidak ditemukan di Cosmos DB"
                })),
            )
                .into_response();
        }
    };

    let filename = match firmware["filename"].as_str() {
        Some(value) => value,
        None => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "available": false,
                    "message": "Nama file firmware tidak tersedia di metadata"
                })),
            )
                .into_response();
        }
    };

    // Tolak nama file metadata yang bukan nama file sederhana.
    let safe_filename = !filename.is_empty()
        && !filename.chars().any(char::is_control)
        && std::path::Path::new(filename)
            .file_name()
            .and_then(|name| name.to_str())
            == Some(filename);

    if !safe_filename {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({
                "available": false,
                "message": "Nama file firmware pada metadata tidak valid"
            })),
        )
            .into_response();
    }

    let filepath = std::path::Path::new("firmware").join(filename);

    let data = match tokio::fs::read(&filepath).await {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({
                    "available": false,
                    "version": version,
                    "message": "Metadata ditemukan, tetapi file firmware tidak tersedia"
                })),
            )
                .into_response();
        }
        Err(error) => {
            eprintln!("Gagal membaca file firmware: {}", error);

            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "available": false,
                    "message": "Gagal membaca file firmware"
                })),
            )
                .into_response();
        }
    };

    let expected_hash = match firmware["sha256"].as_str() {
        Some(hash) if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) => hash,
        _ => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "available": false,
                    "message": "Hash firmware pada metadata tidak valid"
                })),
            )
                .into_response();
        }
    };

    if firmware["size"].as_u64() != Some(data.len() as u64) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({
                "available": false,
                "message": "Ukuran firmware tidak cocok dengan metadata"
            })),
        )
            .into_response();
    }

    if !firmware_hash_matches(&data, expected_hash) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({
                "available": false,
                "message": "Verifikasi integritas firmware gagal"
            })),
        )
            .into_response();
    }

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "available": true,
            "device_id": device_id,
            "version": version,
            "filename": filename,
            "size": firmware["size"],
            "sha256": firmware["sha256"],
            "download_url": format!("/ota/firmware/{}/{}", device_id, version)
        })),
    )
        .into_response()
}

pub async fn get_device_firmware_version(Path(device_id): Path<String>) -> Response {
    if device_id.is_empty()
        || !device_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "message": "Device ID tidak valid"
            })),
        )
            .into_response();
    }

    let status = match crate::cosmos::get_device_firmware_status(&device_id).await {
        Ok(status) => status,
        Err(error) => {
            eprintln!("Gagal mengambil versi firmware perangkat: {}", error);

            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "message": "Gagal mengambil status firmware"
                })),
            )
                .into_response();
        }
    };

    match status {
        Some(document) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "device_id": document["device_id"],
                "firmware_version": document["firmware_version"],
                "reported_at": document["reported_at"]
            })),
        )
            .into_response(),

        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "device_id": device_id,
                "message": "Belum ada versi firmware yang dilaporkan perangkat"
            })),
        )
            .into_response(),
    }
}

pub async fn simulate_device_firmware_status(payload: Json<serde_json::Value>) -> Response {
    // Hanya untuk development lokal.
    if !cfg!(debug_assertions) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "message": "Endpoint simulasi hanya tersedia saat development"
            })),
        )
            .into_response();
    }

    let device_id = payload["device_id"].as_str().unwrap_or("");

    let firmware_version = payload["firmware_version"].as_str().unwrap_or("");

    if device_id.is_empty()
        || firmware_version.is_empty()
        || !device_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        || !firmware_version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "message": "device_id atau firmware_version tidak valid"
            })),
        )
            .into_response();
    }

    match crate::cosmos::save_device_firmware_status(device_id, firmware_version).await {
        Ok(()) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "device_id": device_id,
                "firmware_version": firmware_version,
                "simulated": true,
                "message": "Status firmware simulasi berhasil disimpan"
            })),
        )
            .into_response(),

        Err(error) => {
            eprintln!("Gagal menyimpan firmware simulasi: {}", error);

            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "message": "Gagal menyimpan status firmware simulasi"
                })),
            )
                .into_response()
        }
    }
}


pub async fn get_sensor_reading(
    axum::extract::Path(device_id): axum::extract::Path<String>,
) -> Result<axum::Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    match crate::cosmos::get_latest_sensor_reading(&device_id).await {
        Ok(Some(reading)) => Ok(axum::Json(reading)),
        Ok(None) => Err((
            axum::http::StatusCode::NOT_FOUND,
            format!("Belum ada data sensor untuk perangkat {}", device_id),
        )),
        Err(error) => {
            eprintln!("Gagal mengambil data sensor: {}", error);

            Err((
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal mengambil data sensor dari database".to_string(),
            ))
        }
    }
}

pub async fn get_sensor_history(
    axum::extract::Path(device_id): axum::extract::Path<String>,
) -> Result<axum::Json<Vec<serde_json::Value>>, (axum::http::StatusCode, String)> {
    match crate::cosmos::get_sensor_history(&device_id).await {
        Ok(readings) => Ok(axum::Json(readings)),
        Err(error) => {
            eprintln!("Gagal mengambil riwayat sensor: {}", error);
            Err((
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "Gagal mengambil riwayat sensor dari database".to_string(),
            ))
        }
    }
}


pub async fn simulate_sensor_reading(payload: Json<serde_json::Value>) -> Response {
    // Hanya untuk development lokal.
    if !cfg!(debug_assertions) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "message": "Endpoint simulasi hanya tersedia saat development"
            })),
        )
            .into_response();
    }

    let device_id = payload["device_id"].as_str().unwrap_or("");
    let temperature = payload["temperature"].as_f64();
    let humidity = payload["humidity"].as_f64();
    let gas_values = payload["gas_sensors"].as_array();

    if device_id.is_empty()
        || !device_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        || temperature.is_none_or(|v| !v.is_finite())
        || humidity.is_none_or(|v| !v.is_finite())
        || gas_values.is_none_or(|values| {
            values.len() != 8
                || values.iter().any(|v| {
                    v.as_f64().is_none_or(|n| !n.is_finite())
                })
        })
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "message": "Payload sensor tidak valid; diperlukan device_id, temperature, humidity, dan 8 nilai gas_sensors"
            })),
        )
            .into_response();
    }

    let gas_values = gas_values.unwrap();
    let mut gas_sensors = [0.0_f64; 8];

    for (index, value) in gas_values.iter().enumerate() {
        gas_sensors[index] = value.as_f64().unwrap();
    }

    match crate::cosmos::save_sensor_reading(
        device_id,
        temperature.unwrap(),
        humidity.unwrap(),
        gas_sensors,
    )
    .await
    {
        Ok(()) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "device_id": device_id,
                "simulated": true,
                "message": "Data sensor simulasi berhasil disimpan"
            })),
        )
            .into_response(),

        Err(error) => {
            eprintln!("Gagal menyimpan sensor simulasi: {}", error);

            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "message": "Gagal menyimpan data sensor simulasi"
                })),
            )
                .into_response()
        }
    }
}
