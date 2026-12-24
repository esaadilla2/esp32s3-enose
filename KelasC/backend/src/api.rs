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
    pub id: String,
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
    let parts: Vec<&str> = version.split('.').collect();

    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.chars().all(|c| c.is_ascii_digit())
        })
}

// Memastikan file memiliki magic byte ESP image.
fn is_valid_esp32_firmware(data: &[u8]) -> bool {
    data.first() == Some(&0xE9)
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
            .unwrap_or("")
            .to_string();

        let device_id = document["device_id"]
            .as_str()
            .unwrap_or("")
            .to_string();

        let timestamp = document["timestamp"]
            .as_str()
            .unwrap_or("")
            .to_string();

        let classification = document["classification"]
            .as_str()
            .unwrap_or("")
            .to_string();

        let confidence = document["confidence"]
            .as_f64()
            .unwrap_or(0.0);

        result.push(ReportResponse {
            id,
            device_id,
            timestamp,
            classification,
            confidence,
        });
    }

    result.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));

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
// GET END-TO-END LATENCY STATS
// ============================================================

pub async fn get_latency_stats() -> Result<Json<serde_json::Value>, StatusCode> {
    let result = crate::cosmos::get_latency_stats()
        .await
        .map_err(|error| {
            eprintln!("Gagal mengambil latency stats dari Cosmos DB: {}", error);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    Ok(Json(result))
}
// ============================================================
// GET INFERENCE DISTRIBUTION
// ============================================================

pub async fn get_inference_distribution() -> Result<Json<serde_json::Value>, StatusCode> {
    let result = crate::cosmos::get_inference_distribution()
        .await
        .map_err(|error| {
            eprintln!("Gagal mengambil distribusi inference dari Cosmos DB: {}", error);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    Ok(Json(result))
}
// ============================================================
// GET INGESTION HEALTH
// ============================================================

pub async fn get_ingestion_health() -> Result<Json<serde_json::Value>, StatusCode> {
    let result = crate::cosmos::get_ingestion_health()
        .await
        .map_err(|error| {
            eprintln!("Gagal mengambil ingestion health dari Cosmos DB: {}", error);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    Ok(Json(result))
}
// ============================================================
// GET OTA CAMPAIGN STATS
// ============================================================

pub async fn get_ota_campaign_stats() -> Result<Json<serde_json::Value>, StatusCode> {
    let result = crate::cosmos::get_ota_campaign_stats()
        .await
        .map_err(|error| {
            eprintln!("Gagal mengambil statistik OTA dari Cosmos DB: {}", error);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    Ok(Json(result))
}
// ============================================================
// GET DEVICE AVAILABILITY
// ============================================================

pub async fn get_device_availability() -> Result<Json<serde_json::Value>, StatusCode> {
    let result = crate::cosmos::get_device_availability()
        .await
        .map_err(|error| {
            eprintln!("Gagal mengambil device availability dari Cosmos DB: {}", error);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    Ok(Json(result))
}
// ============================================================
// GENERATE PDF REPORT
// ============================================================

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
const OTA_DEVICE_ID: &str = "ESP32-001";

fn check_admin_token(headers: &axum::http::HeaderMap) -> Option<Response> {
    let expected = match std::env::var("ADMIN_UPLOAD_TOKEN") {
        Ok(token) if !token.trim().is_empty() => token,
        _ => {
            eprintln!("ADMIN_UPLOAD_TOKEN belum dikonfigurasi");
            return Some(
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Autentikasi belum dikonfigurasi",
                )
                    .into_response(),
            );
        }
    };

    let provided = headers
        .get("X-Upload-Token")
        .and_then(|value| value.to_str().ok());

    match provided {
        Some(token) if token == expected => None,
        _ => Some((StatusCode::UNAUTHORIZED, "Autentikasi tidak valid").into_response()),
    }
}

fn iot_hub_sas_token(
    host: &str,
    policy: &str,
    key_b64: &str,
    ttl_secs: i64,
) -> Result<String, String> {
    use base64::Engine as _;
    use hmac::{Hmac, Mac};

    let expiry = chrono::Utc::now().timestamp() + ttl_secs;
    let resource = urlencoding::encode(host).to_string();
    let to_sign = format!("{}\n{}", resource, expiry);

    let key = base64::engine::general_purpose::STANDARD
        .decode(key_b64)
        .map_err(|_| "IOT_HUB_SERVICE_KEY bukan base64 yang valid".to_string())?;
    let mut mac = Hmac::<Sha256>::new_from_slice(&key)
        .map_err(|_| "Kunci IoT Hub tidak valid".to_string())?;
    mac.update(to_sign.as_bytes());
    let signature =
        base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());

    Ok(format!(
        "SharedAccessSignature sr={}&sig={}&se={}&skn={}",
        resource,
        urlencoding::encode(&signature),
        expiry,
        policy
    ))
}

async fn invoke_direct_method(
    device_id: &str,
    method: &str,
    payload: serde_json::Value,
    response_timeout_s: u64,
) -> Result<(i64, serde_json::Value), String> {
    let host = std::env::var("IOT_HUB_HOST")
        .map_err(|_| "IOT_HUB_HOST belum dikonfigurasi".to_string())?;
    let policy = std::env::var("IOT_HUB_SERVICE_POLICY")
        .map_err(|_| "IOT_HUB_SERVICE_POLICY belum dikonfigurasi".to_string())?;
    let key = std::env::var("IOT_HUB_SERVICE_KEY")
        .map_err(|_| "IOT_HUB_SERVICE_KEY belum dikonfigurasi".to_string())?;

    let token = iot_hub_sas_token(&host, &policy, &key, 3600)?;
    let url = format!(
        "https://{}/twins/{}/methods?api-version=2021-04-12",
        host, device_id
    );
    let body = serde_json::json!({
        "methodName": method,
        "responseTimeoutInSeconds": response_timeout_s,
        "connectTimeoutInSeconds": 15,
        "payload": payload
    });

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(response_timeout_s + 30))
        .build()
        .map_err(|error| error.to_string())?;

    let response = client
        .post(&url)
        .header("Authorization", token)
        .header("Content-Type", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|error| format!("Gagal menghubungi IoT Hub: {}", error))?;

    let http = response.status();
    let text = response.text().await.map_err(|error| error.to_string())?;

    if !http.is_success() {
        let potongan: String = text.chars().take(300).collect();
        return Err(format!("IoT Hub membalas HTTP {}: {}", http.as_u16(), potongan));
    }

    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("Balasan IoT Hub bukan JSON: {}", error))?;
    let status = value.get("status").and_then(|s| s.as_i64()).unwrap_or(-1);
    let payload = value
        .get("payload")
        .cloned()
        .unwrap_or(serde_json::Value::Null);

    Ok((status, payload))
}

const OTA_CHUNK_SIZE: usize = 2048;

#[derive(serde::Deserialize)]
pub struct OtaStartRequest {
    version: String,
    fw_version_code: u32,
    #[serde(default)]
    kirim: bool,
    #[serde(default)]
    konfirmasi: String,
}

fn ota_version_valid(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 32
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

struct OtaPlan {
    campaign_id: String,
    manifest: serde_json::Value,
    data: Vec<u8>,
}

async fn build_ota_plan(
    version: &str,
    fw_version_code: u32,
) -> Result<OtaPlan, (StatusCode, String)> {
    if !ota_version_valid(version) {
        return Err((StatusCode::BAD_REQUEST, "Versi tidak valid".to_string()));
    }

    let filename = format!("firmware-{}-{}.bin", OTA_DEVICE_ID, version);
    let path = std::path::Path::new("firmware").join(&filename);

    let data = match tokio::fs::read(&path).await {
        Ok(data) => data,
        Err(_) => {
            return Err((
                StatusCode::NOT_FOUND,
                "Berkas firmware untuk versi itu tidak ditemukan di server".to_string(),
            ));
        }
    };

    if data.len() < 64 || data.len() > 3 * 1024 * 1024 {
        return Err((
            StatusCode::BAD_REQUEST,
            "Ukuran firmware di luar batas kontrak (64 byte sampai 3 MB)".to_string(),
        ));
    }

    let sha256 = format!("{:x}", Sha256::digest(&data));
    let chunk_count = data.len().div_ceil(OTA_CHUNK_SIZE);
    let now = chrono::Utc::now();
    let campaign_id = format!("ota-5c-{}", now.format("%y%m%d-%H%M%S"));

    let manifest = serde_json::json!({
        "schema_version": "1.0",
        "campaign_id": campaign_id,
        "device_id": OTA_DEVICE_ID,
        "ts": now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "fw_version": version,
        "fw_version_code": fw_version_code,
        "fw_sha256": sha256,
        "fw_size_byte": data.len(),
        "chunk_size_byte": OTA_CHUNK_SIZE,
        "chunk_count": chunk_count,
        "chunk_encoding": "base64",
        "min_fw_version_code": 0,
        "allow_downgrade": false,
        "timeout_unduh_s": 900,
        "timeout_self_test_s": 120
    });

    Ok(OtaPlan {
        campaign_id,
        manifest,
        data,
    })
}

static OTA_RUN: std::sync::Mutex<Option<OtaRunState>> = std::sync::Mutex::new(None);

#[derive(Clone, Serialize)]
struct OtaRunState {
    campaign_id: String,
    fw_version: String,
    total: usize,
    sent: usize,
    state: String,
    detail: String,
    started_at: String,
}

fn ota_state_update(update: impl FnOnce(&mut OtaRunState)) {
    let mut guard = OTA_RUN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(state) = guard.as_mut() {
        update(state);
    }
}

fn ota_run_fail(campaign_id: &str, state: &str, detail: String) {
    eprintln!("OTA {} | {} | {}", campaign_id, state, detail);
    let state = state.to_string();
    ota_state_update(move |s| {
        s.state = state;
        s.detail = detail;
    });
}

fn start_ota_run(plan: OtaPlan, version: &str) -> Response {
    let total = plan.data.len().div_ceil(OTA_CHUNK_SIZE);

    {
        let mut guard = OTA_RUN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(current) = guard.as_ref() {
            if current.state == "mengirim_offer" || current.state == "mengirim_chunk" {
                return (
                    StatusCode::CONFLICT,
                    Json(serde_json::json!({
                        "error": "Masih ada pengiriman OTA yang berjalan",
                        "campaign_id": current.campaign_id
                    })),
                )
                    .into_response();
            }
        }

        *guard = Some(OtaRunState {
            campaign_id: plan.campaign_id.clone(),
            fw_version: version.to_string(),
            total,
            sent: 0,
            state: "mengirim_offer".to_string(),
            detail: String::new(),
            started_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        });
    }

    let campaign_id = plan.campaign_id.clone();
    tokio::spawn(run_ota(plan));

    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({
            "campaign_id": campaign_id,
            "total_potongan": total,
            "status_url": "/ota/run-status"
        })),
    )
        .into_response()
}

async fn run_ota(plan: OtaPlan) {
    use base64::Engine as _;

    let campaign_id = plan.campaign_id.clone();
    let total = plan.data.len().div_ceil(OTA_CHUNK_SIZE);

    println!("OTA {} | kirim ota_offer ({} potongan)", campaign_id, total);

    match invoke_direct_method(OTA_DEVICE_ID, "ota_offer", plan.manifest.clone(), 30).await {
        Ok((200, payload)) => {
            println!("OTA {} | ota_offer diterima: {}", campaign_id, payload);
        }
        Ok((status, payload)) => {
            ota_run_fail(
                &campaign_id,
                "ditolak_offer",
                format!("ota_offer dibalas status {}: {}", status, payload),
            );
            return;
        }
        Err(error) => {
            ota_run_fail(&campaign_id, "gagal_offer", error);
            return;
        }
    }

    ota_state_update(|s| s.state = "mengirim_chunk".to_string());

    for (index, chunk) in plan.data.chunks(OTA_CHUNK_SIZE).enumerate() {
        let payload = serde_json::json!({
            "schema_version": "1.0",
            "campaign_id": campaign_id,
            "device_id": OTA_DEVICE_ID,
            "seq": index,
            "total": total,
            "data": base64::engine::general_purpose::STANDARD.encode(chunk),
            "chunk_sha256": format!("{:x}", Sha256::digest(chunk))
        });

        let mut diterima = false;
        let mut detail_terakhir = String::new();

        for percobaan in 1..=3 {
            match invoke_direct_method(OTA_DEVICE_ID, "ota_chunk", payload.clone(), 30).await {
                Ok((200, reply)) => {
                    let ok = reply
                        .get("diterima")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                        && reply
                            .get("chunk_hash_cocok")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                    if ok {
                        diterima = true;
                    } else {
                        detail_terakhir = format!(
                            "balasan potongan {} tidak menyatakan diterima dan hash cocok: {}",
                            index, reply
                        );
                    }
                    break;
                }
                Ok((status, reply)) => {
                    detail_terakhir =
                        format!("potongan {} dibalas status {}: {}", index, status, reply);
                    break;
                }
                Err(error) => {
                    detail_terakhir = error;
                    eprintln!(
                        "OTA {} | percobaan {} untuk potongan {} gagal: {}",
                        campaign_id, percobaan, index, detail_terakhir
                    );
                    if percobaan < 3 {
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    }
                }
            }
        }

        if !diterima {
            ota_run_fail(&campaign_id, "gagal_chunk", detail_terakhir);
            return;
        }

        ota_state_update(|s| s.sent = index + 1);

        if (index + 1) % 25 == 0 || index + 1 == total {
            println!("OTA {} | potongan terkirim {}/{}", campaign_id, index + 1, total);
        }
    }

    println!("OTA {} | semua potongan terkirim", campaign_id);
    ota_state_update(|s| {
        s.state = "selesai_kirim".to_string();
        s.detail = "Semua potongan terkirim. Verifikasi, reboot, dan self-test dipantau dari telemetri ota/status.".to_string();
    });
}

pub async fn ota_run_status() -> Response {
    let snapshot = OTA_RUN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    match snapshot {
        Some(state) => Json(state).into_response(),
        None => Json(serde_json::json!({ "state": "tidak_ada" })).into_response(),
    }
}
pub async fn ota_start(
    headers: axum::http::HeaderMap,
    Json(request): Json<OtaStartRequest>,
) -> Response {
    if let Some(response) = check_admin_token(&headers) {
        return response;
    }

    if request.kirim {
        if request.konfirmasi != "KIRIM-KE-PAPAN" {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": "Pengiriman ke papan butuh konfirmasi eksplisit: isi konfirmasi dengan KIRIM-KE-PAPAN"
                })),
            )
                .into_response();
        }

        let plan = match build_ota_plan(&request.version, request.fw_version_code).await {
            Ok(plan) => plan,
            Err((status, message)) => {
                return (status, Json(serde_json::json!({ "error": message }))).into_response();
            }
        };

        return start_ota_run(plan, &request.version);
    }

    match build_ota_plan(&request.version, request.fw_version_code).await {
        Ok(plan) => Json(serde_json::json!({
            "dry_run": true,
            "campaign_id": plan.campaign_id,
            "ukuran_data_byte": plan.data.len(),
            "manifest": plan.manifest
        }))
        .into_response(),
        Err((status, message)) => {
            (status, Json(serde_json::json!({ "error": message }))).into_response()
        }
    }
}
pub async fn ota_ping(headers: axum::http::HeaderMap) -> Response {
    if let Some(response) = check_admin_token(&headers) {
        return response;
    }

    match invoke_direct_method(OTA_DEVICE_ID, "ping_5c", serde_json::json!({}), 15).await {
        Ok((status, payload)) => Json(serde_json::json!({
            "hub_http": 200,
            "device_status": status,
            "payload": payload
        }))
        .into_response(),
        Err(error) => {
            eprintln!("ota_ping gagal: {}", error);
            (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": error })),
            )
                .into_response()
        }
    }
}
const MAX_LATEX_REPORT_SIZE: usize = 1024 * 1024;

fn latex_label_valid(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 40
        && label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

pub async fn upload_latex_report(
    headers: axum::http::HeaderMap,
    mut multipart: Multipart,
) -> Response {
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

    let mut label = String::new();
    let mut pdf: Option<Vec<u8>> = None;

    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(error) => {
                eprintln!("Gagal membaca multipart laporan: {}", error);
                return (
                    StatusCode::BAD_REQUEST,
                    "Format upload multipart tidak valid",
                )
                    .into_response();
            }
        };

        let field_name = field.name().unwrap_or("").to_string();

        match field_name.as_str() {
            "label" => match field.text().await {
                Ok(value) => label = value.trim().to_string(),
                Err(_) => {
                    return (StatusCode::BAD_REQUEST, "Gagal membaca label").into_response();
                }
            },
            "pdf" => {
                if pdf.is_some() {
                    return (StatusCode::BAD_REQUEST, "Field pdf tidak boleh duplikat")
                        .into_response();
                }
                match field.bytes().await {
                    Ok(bytes) => pdf = Some(bytes.to_vec()),
                    Err(_) => {
                        return (StatusCode::BAD_REQUEST, "Gagal membaca berkas PDF")
                            .into_response();
                    }
                }
            }
            _ => {}
        }
    }

    if !latex_label_valid(&label) {
        return (
            StatusCode::BAD_REQUEST,
            "Label hanya boleh huruf, angka, titik, garis bawah, atau strip (maks 40 karakter)",
        )
            .into_response();
    }

    let pdf = match pdf {
        Some(data) => data,
        None => return (StatusCode::BAD_REQUEST, "Field pdf wajib diisi").into_response(),
    };

    if pdf.len() > MAX_LATEX_REPORT_SIZE {
        return (StatusCode::PAYLOAD_TOO_LARGE, "Ukuran PDF melebihi batas 1 MB").into_response();
    }

    if !pdf.starts_with(b"%PDF-") {
        return (StatusCode::BAD_REQUEST, "Berkas bukan PDF yang valid").into_response();
    }

    use base64::Engine as _;
    let sha256 = format!("{:x}", Sha256::digest(&pdf));
    let pdf_base64 = base64::engine::general_purpose::STANDARD.encode(&pdf);

    match crate::cosmos::save_latex_report(&label, &sha256, pdf.len(), &pdf_base64).await {
        Ok(()) => Json(serde_json::json!({
            "label": label,
            "sha256": sha256,
            "size_bytes": pdf.len()
        }))
        .into_response(),
        Err(error) => {
            eprintln!("Gagal menyimpan laporan LaTeX: {}", error);
            (StatusCode::INTERNAL_SERVER_ERROR, "Gagal menyimpan laporan").into_response()
        }
    }
}

pub async fn get_latex_report_info() -> Response {
    match crate::cosmos::get_latex_report(false).await {
        Ok(Some(doc)) => Json(doc).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Belum ada laporan LaTeX yang diunggah" })),
        )
            .into_response(),
        Err(error) => {
            eprintln!("Gagal membaca info laporan LaTeX: {}", error);
            (StatusCode::INTERNAL_SERVER_ERROR, "Gagal membaca laporan").into_response()
        }
    }
}

pub async fn download_latex_report() -> Response {
    match crate::cosmos::get_latex_report(true).await {
        Ok(Some(doc)) => {
            let encoded = doc.get("pdf_base64").and_then(|v| v.as_str()).unwrap_or("");
            let label = doc.get("label").and_then(|v| v.as_str()).unwrap_or("");
            if !latex_label_valid(label) {
                return (StatusCode::INTERNAL_SERVER_ERROR, "Data laporan tidak valid")
                    .into_response();
            }
            use base64::Engine as _;
            match base64::engine::general_purpose::STANDARD.decode(encoded) {
                Ok(bytes) => (
                    StatusCode::OK,
                    [
                        (header::CONTENT_TYPE, "application/pdf".to_string()),
                        (
                            header::CONTENT_DISPOSITION,
                            format!("inline; filename=\"laporan_{}.pdf\"", label),
                        ),
                    ],
                    bytes,
                )
                    .into_response(),
                Err(_) => {
                    (StatusCode::INTERNAL_SERVER_ERROR, "Data laporan rusak").into_response()
                }
            }
        }
        Ok(None) => (StatusCode::NOT_FOUND, "Belum ada laporan LaTeX yang diunggah").into_response(),
        Err(error) => {
            eprintln!("Gagal membaca PDF laporan LaTeX: {}", error);
            (StatusCode::INTERNAL_SERVER_ERROR, "Gagal membaca laporan").into_response()
        }
    }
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

if !is_valid_esp32_firmware(&data) {
    return (
        StatusCode::BAD_REQUEST,
        "File bukan firmware ESP32 yang valid",
    )
        .into_response();
}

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

        if !is_valid_esp32_firmware(&data) {
        eprintln!(
            "Magic byte firmware tidak valid | device={} version={}",
            device_id, version
        );

        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Firmware bukan image ESP32 yang valid",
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

        if !is_valid_esp32_firmware(&data) {
        eprintln!(
            "Magic byte firmware tidak valid | device={} version={}",
            device_id, version
        );

        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Firmware bukan image ESP32 yang valid",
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

        if !is_valid_esp32_firmware(&data) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({
                "available": false,
                "message": "Firmware bukan image ESP32 yang valid"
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
    "reported_at": document["reported_at"],
    "simulated": document["simulated"],
    "mode": document["mode"]
}))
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

