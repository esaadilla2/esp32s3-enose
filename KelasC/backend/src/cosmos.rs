use base64::{Engine as _, engine::general_purpose};
use hmac::{Hmac, Mac};
use reqwest::Client;
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

fn generate_authorization(
    verb: &str,
    resource_type: &str,
    resource_link: &str,
    date: &str,
    key: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    let payload = format!(
        "{}\n{}\n{}\n{}\n\n",
        verb.to_lowercase(),
        resource_type.to_lowercase(),
        resource_link,
        date.to_lowercase()
    );

    let key_bytes = general_purpose::STANDARD
        .decode(key)
        .map_err(|_| "COSMOS_KEY bukan Base64 yang valid")?;

    let mut mac = HmacSha256::new_from_slice(&key_bytes).map_err(|_| "Gagal membuat HMAC")?;

    mac.update(payload.as_bytes());

    let signature = general_purpose::STANDARD.encode(mac.finalize().into_bytes());

    let auth = format!("type=master&ver=1.0&sig={}", signature);

    Ok(urlencoding::encode(&auth).to_string())
}


pub async fn get_reports() -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = "inference_data";

    let client = reqwest::Client::new();

    let resource_link = format!("dbs/{}/colls/{}", database, container);

    let url = format!(
        "{}/{}/docs",
        endpoint.trim_end_matches('/'),
        resource_link
    );

    let query = "SELECT * FROM c WHERE c.type = @type AND IS_DEFINED(c.classification)";

    let query_body = serde_json::json!({
        "query": query,
        "parameters": [
            {
                "name": "@type",
                "value": "inference"
            }
        ]
    });

    let mut reports = Vec::new();
    let mut continuation: Option<String> = None;
    let mut page_number = 0_usize;

    loop {
        page_number += 1;

        let date = chrono::Utc::now()
            .format("%a, %d %b %Y %H:%M:%S GMT")
            .to_string();

        let authorization =
            generate_authorization("POST", "docs", &resource_link, &date, &key)?;

        let mut request = client
            .post(&url)
            .header("Authorization", authorization)
            .header("x-ms-date", &date)
            .header("x-ms-version", "2018-12-31")
            .header("Content-Type", "application/query+json")
            .header("x-ms-documentdb-isquery", "true")
            .header("x-ms-documentdb-query-enablecrosspartition", "true")
            .json(&query_body);

        if let Some(token) = continuation.as_deref() {
            request = request.header("x-ms-continuation", token);
        }

        let response = request.send().await?;
        let status = response.status();

        if !status.is_success() {
            let error_status = status;
            let body = response.text().await?;

            return Err(format!(
                "Cosmos reports query gagal pada halaman {}: {} - {}",
                page_number, error_status, body
            )
            .into());
        }

        let next_continuation = response
            .headers()
            .get("x-ms-continuation")
            .map(|value| value.to_str().map(str::to_owned))
            .transpose()?;

        let body: serde_json::Value = response.json().await?;

        if let Some(documents) = body["Documents"].as_array() {
            reports.extend(documents.iter().cloned());
        }

        println!(
            "Cosmos reports | halaman={} total_sementara={}",
            page_number,
            reports.len()
        );

        continuation = next_continuation;

        if continuation.is_none() {
            break;
        }
    }

    Ok(reports)
}



pub async fn get_stats() -> Result<(i64, i64, f64), Box<dyn std::error::Error>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = "inference_data";

    let client = reqwest::Client::new();

    let resource_link = format!("dbs/{}/colls/{}", database, container);

    let url = format!(
        "{}/{}/docs",
        endpoint.trim_end_matches('/'),
        resource_link
    );

    let query = "SELECT * FROM c WHERE c.type = @type AND c.device_id = @device_id AND IS_DEFINED(c.classification)";

    let query_body = serde_json::json!({
        "query": query,
        "parameters": [
            {
                "name": "@type",
                "value": "inference"
            },
            {
                "name": "@device_id",
                "value": "ESP32-001"
            }
        ]
    });

    let mut documents = Vec::new();
    let mut continuation: Option<String> = None;
    let mut page_number = 0_usize;

    loop {
        page_number += 1;

        let date = chrono::Utc::now()
            .format("%a, %d %b %Y %H:%M:%S GMT")
            .to_string();

        let authorization =
            generate_authorization("POST", "docs", &resource_link, &date, &key)?;

        let mut request = client
            .post(&url)
            .header("Authorization", authorization)
            .header("x-ms-date", &date)
            .header("x-ms-version", "2018-12-31")
            .header("Content-Type", "application/query+json")
            .header("x-ms-documentdb-isquery", "true")
            .header("x-ms-documentdb-query-enablecrosspartition", "true")
            .json(&query_body);

        if let Some(token) = continuation.as_deref() {
            request = request.header("x-ms-continuation", token);
        }

        let response = request.send().await?;
        let status = response.status();

        if !status.is_success() {
            let error_status = status;
            let body = response.text().await?;

            return Err(format!(
                "Cosmos stats query gagal pada halaman {}: {} - {}",
                page_number, error_status, body
            )
            .into());
        }

        let next_continuation = response
            .headers()
            .get("x-ms-continuation")
            .map(|value| value.to_str().map(str::to_owned))
            .transpose()?;

        let body: serde_json::Value = response.json().await?;

        if let Some(page_documents) = body["Documents"].as_array() {
            documents.extend(page_documents.iter().cloned());
        }

        println!(
            "Cosmos stats | halaman={} total_sementara={}",
            page_number,
            documents.len()
        );

        continuation = next_continuation;

        if continuation.is_none() {
            break;
        }
    }

    let total_records = documents.len() as i64;

    let mut devices = std::collections::HashSet::new();
    let mut confidence_total = 0.0_f64;
    let mut confidence_count = 0_i64;

    for document in &documents {
        if let Some(device_id) = document["device_id"].as_str() {
            devices.insert(device_id.to_string());
        }

        if let Some(confidence) = document["confidence"].as_f64() {
            if confidence.is_finite() {
                confidence_total += confidence;
                confidence_count += 1;
            }
        }
    }

    let active_devices = devices.len() as i64;

    let average_confidence = if confidence_count > 0 {
        confidence_total / confidence_count as f64
    } else {
        0.0
    };

    println!(
        "Stats dari Cosmos | devices={} records={} average={}",
        active_devices, total_records, average_confidence
    );

    Ok((active_devices, total_records, average_confidence))
}


/// Menghitung end-to-end latency = received_at - timestamp (milidetik).
/// Hanya data synthetic=false. Dokumen yang tidak memenuhi syarat tidak
/// dihitung, tetapi jumlahnya dilaporkan terpisah.
pub async fn get_latency_stats() -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = "inference_data";

    let client = reqwest::Client::new();
    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let url = format!(
        "{}/{}/docs",
        endpoint.trim_end_matches('/'),
        resource_link
    );

    let query_body = serde_json::json!({
        "query": "SELECT c.device_id, c.timestamp, c.received_at, c.ts_sync FROM c WHERE c.type = @type AND c.synthetic = false",
        "parameters": [
            { "name": "@type", "value": "inference" }
        ]
    });

    let mut documents: Vec<serde_json::Value> = Vec::new();
    let mut continuation: Option<String> = None;
    let mut page_number = 0_usize;

    loop {
        page_number += 1;

        let date = chrono::Utc::now()
            .format("%a, %d %b %Y %H:%M:%S GMT")
            .to_string();

        let authorization =
            generate_authorization("POST", "docs", &resource_link, &date, &key)?;

        let mut request = client
            .post(&url)
            .header("Authorization", authorization)
            .header("x-ms-date", &date)
            .header("x-ms-version", "2018-12-31")
            .header("Content-Type", "application/query+json")
            .header("x-ms-documentdb-isquery", "true")
            .header("x-ms-documentdb-query-enablecrosspartition", "true")
            .json(&query_body);

        if let Some(token) = continuation.as_deref() {
            request = request.header("x-ms-continuation", token);
        }

        let response = request.send().await?;
        let status = response.status();

        if !status.is_success() {
            let body = response.text().await?;
            return Err(format!(
                "Cosmos latency query gagal pada halaman {}: {} - {}",
                page_number, status, body
            )
            .into());
        }

        let next_continuation = response
            .headers()
            .get("x-ms-continuation")
            .map(|value| value.to_str().map(str::to_owned))
            .transpose()?;

        let body: serde_json::Value = response.json().await?;

        if let Some(page_documents) = body["Documents"].as_array() {
            documents.extend(page_documents.iter().cloned());
        }

        continuation = next_continuation;

        if continuation.is_none() {
            break;
        }
    }

    let mut samples_ms: Vec<f64> = Vec::new();
    let mut excluded_no_received_at = 0_i64;
    let mut excluded_not_synced = 0_i64;
    let mut excluded_unparsable = 0_i64;
    let mut excluded_negative = 0_i64;

    for document in &documents {
        let Some(received_text) = document["received_at"].as_str() else {
            excluded_no_received_at += 1;
            continue;
        };

        if document["ts_sync"].as_bool() != Some(true) {
            excluded_not_synced += 1;
            continue;
        }

        let Some(ts_text) = document["timestamp"].as_str() else {
            excluded_unparsable += 1;
            continue;
        };

        let (Ok(sent), Ok(received)) = (
            chrono::DateTime::parse_from_rfc3339(ts_text),
            chrono::DateTime::parse_from_rfc3339(received_text),
        ) else {
            excluded_unparsable += 1;
            continue;
        };

        let latency_ms = (received - sent).num_milliseconds() as f64;

        if latency_ms < 0.0 {
            excluded_negative += 1;
            continue;
        }

        samples_ms.push(latency_ms);
    }

    samples_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    let n = samples_ms.len();

    let (median_ms, p95_ms, max_ms) = if n == 0 {
        (None, None, None)
    } else {
        let median = if n % 2 == 1 {
            samples_ms[n / 2]
        } else {
            (samples_ms[n / 2 - 1] + samples_ms[n / 2]) / 2.0
        };
        let p95_index = ((0.95 * n as f64).ceil() as usize).max(1) - 1;
        (Some(median), Some(samples_ms[p95_index]), Some(samples_ms[n - 1]))
    };

    println!(
        "Latency stats | dokumen={} dipakai={} tanpa_received_at={} tidak_sinkron={} tidak_terbaca={} negatif={}",
        documents.len(),
        n,
        excluded_no_received_at,
        excluded_not_synced,
        excluded_unparsable,
        excluded_negative
    );

    Ok(serde_json::json!({
        "documents_non_synthetic": documents.len(),
        "n": n,
        "median_ms": median_ms,
        "p95_ms": p95_ms,
        "max_ms": max_ms,
        "excluded_no_received_at": excluded_no_received_at,
        "excluded_not_synced": excluded_not_synced,
        "excluded_unparsable": excluded_unparsable,
        "excluded_negative": excluded_negative,
        "samples_ms": samples_ms
    }))
}

/// Distribusi klasifikasi inference per perangkat (hanya synthetic=false).
pub async fn get_inference_distribution() -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = "inference_data";

    let client = reqwest::Client::new();
    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let url = format!(
        "{}/{}/docs",
        endpoint.trim_end_matches('/'),
        resource_link
    );

    let query_body = serde_json::json!({
        "query": "SELECT c.device_id, c.classification, c.label_idx, c.fw_version FROM c WHERE c.type = @type AND c.synthetic = false",
        "parameters": [
            { "name": "@type", "value": "inference" }
        ]
    });

    let mut documents: Vec<serde_json::Value> = Vec::new();
    let mut continuation: Option<String> = None;
    let mut page_number = 0_usize;

    loop {
        page_number += 1;

        let date = chrono::Utc::now()
            .format("%a, %d %b %Y %H:%M:%S GMT")
            .to_string();

        let authorization =
            generate_authorization("POST", "docs", &resource_link, &date, &key)?;

        let mut request = client
            .post(&url)
            .header("Authorization", authorization)
            .header("x-ms-date", &date)
            .header("x-ms-version", "2018-12-31")
            .header("Content-Type", "application/query+json")
            .header("x-ms-documentdb-isquery", "true")
            .header("x-ms-documentdb-query-enablecrosspartition", "true")
            .json(&query_body);

        if let Some(token) = continuation.as_deref() {
            request = request.header("x-ms-continuation", token);
        }

        let response = request.send().await?;
        let status = response.status();

        if !status.is_success() {
            let body = response.text().await?;
            return Err(format!(
                "Cosmos distribusi query gagal pada halaman {}: {} - {}",
                page_number, status, body
            )
            .into());
        }

        let next_continuation = response
            .headers()
            .get("x-ms-continuation")
            .map(|value| value.to_str().map(str::to_owned))
            .transpose()?;

        let body: serde_json::Value = response.json().await?;

        if let Some(page_documents) = body["Documents"].as_array() {
            documents.extend(page_documents.iter().cloned());
        }

        continuation = next_continuation;

        if continuation.is_none() {
            break;
        }
    }

    let mut counts: std::collections::BTreeMap<(String, i64, String), i64> =
        std::collections::BTreeMap::new();
    let mut firmware: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        std::collections::BTreeMap::new();
    let mut skipped = 0_i64;

    for document in &documents {
        let (Some(device), Some(label), Some(label_idx)) = (
            document["device_id"].as_str(),
            document["classification"].as_str(),
            document["label_idx"].as_i64(),
        ) else {
            skipped += 1;
            continue;
        };

        *counts
            .entry((device.to_string(), label_idx, label.to_string()))
            .or_insert(0) += 1;

        if let Some(fw_version) = document["fw_version"].as_str() {
            firmware
                .entry(device.to_string())
                .or_default()
                .insert(fw_version.to_string());
        }
    }

    let rows: Vec<serde_json::Value> = counts
        .iter()
        .map(|((device, label_idx, label), count)| {
            serde_json::json!({
                "device_id": device,
                "label_idx": label_idx,
                "label": label,
                "count": count
            })
        })
        .collect();

    println!(
        "Inference distribution | dokumen={} baris={} dilewati={}",
        documents.len(),
        rows.len(),
        skipped
    );

    Ok(serde_json::json!({
        "documents_non_synthetic": documents.len(),
        "skipped_incomplete": skipped,
        "firmware_versions": firmware,
        "rows": rows
    }))
}

/// Helper: menjalankan query Cosmos lintas partisi dan mengambil semua halaman.
async fn query_container_documents(
    container: &str,
    query: &str,
) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;

    let client = reqwest::Client::new();
    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let url = format!(
        "{}/{}/docs",
        endpoint.trim_end_matches('/'),
        resource_link
    );

    let query_body = serde_json::json!({
        "query": query,
        "parameters": []
    });

    let mut documents: Vec<serde_json::Value> = Vec::new();
    let mut continuation: Option<String> = None;
    let mut page_number = 0_usize;

    loop {
        page_number += 1;

        let date = chrono::Utc::now()
            .format("%a, %d %b %Y %H:%M:%S GMT")
            .to_string();

        let authorization =
            generate_authorization("POST", "docs", &resource_link, &date, &key)?;

        let mut request = client
            .post(&url)
            .header("Authorization", authorization)
            .header("x-ms-date", &date)
            .header("x-ms-version", "2018-12-31")
            .header("Content-Type", "application/query+json")
            .header("x-ms-documentdb-isquery", "true")
            .header("x-ms-documentdb-query-enablecrosspartition", "true")
            .json(&query_body);

        if let Some(token) = continuation.as_deref() {
            request = request.header("x-ms-continuation", token);
        }

        let response = request.send().await?;
        let status = response.status();

        if !status.is_success() {
            let body = response.text().await?;
            return Err(format!(
                "Query container {} gagal pada halaman {}: {} - {}",
                container, page_number, status, body
            )
            .into());
        }

        let next_continuation = response
            .headers()
            .get("x-ms-continuation")
            .map(|value| value.to_str().map(str::to_owned))
            .transpose()?;

        let body: serde_json::Value = response.json().await?;

        if let Some(page_documents) = body["Documents"].as_array() {
            documents.extend(page_documents.iter().cloned());
        }

        continuation = next_continuation;

        if continuation.is_none() {
            break;
        }
    }

    Ok(documents)
}

/// Memotong waktu RFC3339 menjadi awal jam UTC, mis. 2026-12-21T02:00:00Z.
fn hour_bucket(received_at: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(received_at)
        .ok()
        .map(|time| {
            time.with_timezone(&chrono::Utc)
                .format("%Y-%m-%dT%H:00:00Z")
                .to_string()
        })
}

/// Ingestion health: accepted, rejected, duplicate per perangkat per jam (UTC).
pub async fn get_ingestion_health() -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let firmware_container = std::env::var("COSMOS_FIRMWARE_CONTAINER")?;

    let inference_docs = query_container_documents(
        "inference_data",
        "SELECT c.device_id, c.received_at FROM c WHERE c.type = 'inference' AND c.synthetic = false",
    )
    .await?;
    let health_docs = query_container_documents(
        "device_health",
        "SELECT c.device_id, c.received_at FROM c WHERE c.type = 'health'",
    )
    .await?;
    let ota_docs = query_container_documents(
        &firmware_container,
        "SELECT c.device_id, c.received_at FROM c WHERE c.type = 'ota_status' AND NOT STARTSWITH(c.id, 'TEST-')",
    )
    .await?;
    let rejected_docs = query_container_documents(
        "dead_letter",
        "SELECT c.device_id, c.received_at, c.reason FROM c WHERE c.type = 'dead_letter'",
    )
    .await?;
    let duplicate_docs = query_container_documents(
        "dead_letter",
        "SELECT c.device_id, c.received_at FROM c WHERE c.type = 'duplicate' AND c.synthetic = false",
    )
    .await?;

    let groups: [(&str, &Vec<serde_json::Value>, usize); 5] = [
        ("accepted_inference", &inference_docs, 0),
        ("accepted_health", &health_docs, 0),
        ("accepted_ota", &ota_docs, 0),
        ("rejected", &rejected_docs, 1),
        ("duplicate", &duplicate_docs, 2),
    ];

    let mut buckets: std::collections::BTreeMap<(String, String), [i64; 3]> =
        std::collections::BTreeMap::new();
    let mut without_received_at = serde_json::Map::new();
    let mut document_counts = serde_json::Map::new();

    for (name, docs, kind) in groups.iter() {
        let mut without = 0_i64;

        for document in docs.iter() {
            let device = document["device_id"]
                .as_str()
                .unwrap_or("unknown")
                .to_string();

            match document["received_at"].as_str().and_then(hour_bucket) {
                Some(hour) => {
                    buckets.entry((device, hour)).or_insert([0; 3])[*kind] += 1;
                }
                None => without += 1,
            }
        }

        without_received_at.insert(name.to_string(), serde_json::json!(without));
        document_counts.insert(name.to_string(), serde_json::json!(docs.len()));
    }

    let mut rejection_reasons: std::collections::BTreeMap<String, i64> =
        std::collections::BTreeMap::new();
    for document in rejected_docs.iter() {
        let reason = document["reason"]
            .as_str()
            .unwrap_or("tidak_diketahui")
            .to_string();
        *rejection_reasons.entry(reason).or_insert(0) += 1;
    }

    let rows: Vec<serde_json::Value> = buckets
        .iter()
        .map(|((device, hour), counts)| {
            let total = counts[0] + counts[1] + counts[2];
            let rate = if total > 0 {
                Some(counts[1] as f64 / total as f64)
            } else {
                None
            };

            serde_json::json!({
                "device_id": device,
                "hour_utc": hour,
                "accepted": counts[0],
                "rejected": counts[1],
                "duplicate": counts[2],
                "rejection_rate": rate
            })
        })
        .collect();

    println!(
        "Ingestion health | baris={} dokumen={:?} tanpa_received_at={:?}",
        rows.len(),
        document_counts,
        without_received_at
    );

    Ok(serde_json::json!({
        "definition": "rejection_rate = rejected / (accepted + rejected + duplicate); jam dalam UTC; accepted = inference non-synthetic + health + ota_status (tanpa dokumen id TEST-); duplicate non-synthetic",
        "document_counts": document_counts,
        "without_received_at": without_received_at,
        "rejection_reasons": rejection_reasons,
        "rows": rows
    }))
}

fn ota_state_rank(state: &str) -> u8 {
    match state {
        "OFFERED" => 1,
        "DOWNLOADING" => 2,
        "VERIFYING" => 3,
        "READY_TO_BOOT" => 4,
        "REBOOTING" => 5,
        "SELF_TEST" => 6,
        "CONFIRMED" => 7,
        "ROLLED_BACK" => 8,
        _ => 0,
    }
}

fn ota_outcome_from_states<'a>(states: impl Iterator<Item = &'a str>) -> &'static str {
    let list: Vec<&str> = states.collect();

    if list.iter().any(|state| *state == "ROLLED_BACK") {
        "rollback"
    } else if list.iter().any(|state| state.contains("FAIL")) {
        "failure"
    } else if list.last() == Some(&"CONFIRMED") {
        "success"
    } else {
        "in_progress"
    }
}

/// Statistik OTA per kampanye dari dokumen ota_status.
pub async fn get_ota_campaign_stats() -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let firmware_container = std::env::var("COSMOS_FIRMWARE_CONTAINER")?;

    let documents = query_container_documents(
        &firmware_container,
        "SELECT c.id, c.device_id, c.campaign_id, c.state, c.timestamp, c.fw_version_sasaran, c.chunk_diterima, c.chunk_total FROM c WHERE c.type = 'ota_status'",
    )
    .await?;

    let mut excluded_test_docs = 0_i64;
    let mut excluded_no_campaign = 0_i64;
    let mut excluded_unparsable = 0_i64;
    let mut states_seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut target_fw: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();

    let mut chunks: std::collections::BTreeMap<(String, String), (chrono::DateTime<chrono::Utc>, Option<u64>, Option<u64>)> =
        std::collections::BTreeMap::new();

    let mut campaigns: std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<String, Vec<(chrono::DateTime<chrono::Utc>, u8, String)>>,
    > = std::collections::BTreeMap::new();

    for document in &documents {
        if document["id"]
            .as_str()
            .map(|id| id.starts_with("TEST-"))
            .unwrap_or(false)
        {
            excluded_test_docs += 1;
            continue;
        }

        let campaign = document["campaign_id"].as_str().unwrap_or("");
        if campaign.is_empty() {
            excluded_no_campaign += 1;
            continue;
        }

        let (Some(device), Some(state), Some(ts)) = (
            document["device_id"].as_str(),
            document["state"].as_str(),
            document["timestamp"].as_str(),
        ) else {
            excluded_unparsable += 1;
            continue;
        };

        let Ok(time) = chrono::DateTime::parse_from_rfc3339(ts) else {
            excluded_unparsable += 1;
            continue;
        };

        states_seen.insert(state.to_string());

        let chunk_time = time.with_timezone(&chrono::Utc);
        let chunk_entry = chunks
            .entry((campaign.to_string(), device.to_string()))
            .or_insert((chunk_time, None, None));

        let chunk_received = document["chunk_diterima"].as_u64();
        let chunk_total_seen = document["chunk_total"].as_u64();

        if chunk_received > chunk_entry.1 {
            chunk_entry.1 = chunk_received;
        }

        if chunk_total_seen > chunk_entry.2 {
            chunk_entry.2 = chunk_total_seen;
        }

        if chunk_time > chunk_entry.0 {
            chunk_entry.0 = chunk_time;
        }

        if let Some(fw) = document["fw_version_sasaran"].as_str() {
            target_fw
                .entry(campaign.to_string())
                .or_insert_with(|| fw.to_string());
        }

        campaigns
            .entry(campaign.to_string())
            .or_default()
            .entry(device.to_string())
            .or_default()
            .push((
                time.with_timezone(&chrono::Utc),
                ota_state_rank(state),
                state.to_string(),
            ));
    }

    let mut campaign_json: Vec<serde_json::Value> = Vec::new();
    let mut total_targets = 0_i64;
    let mut total_success = 0_i64;
    let mut total_failure = 0_i64;
    let mut total_rollback = 0_i64;
    let mut total_in_progress = 0_i64;

    for (campaign_id, devices) in campaigns.iter_mut() {
        let mut device_json: Vec<serde_json::Value> = Vec::new();
        let mut success = 0_i64;
        let mut failure = 0_i64;
        let mut rollback = 0_i64;
        let mut in_progress = 0_i64;
        let mut success_durations: Vec<f64> = Vec::new();

        for (device_id, transitions) in devices.iter_mut() {
            transitions.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));

            let first = &transitions[0];
            let last = &transitions[transitions.len() - 1];
            let duration_s = (last.0 - first.0).num_seconds() as f64;
            let outcome = ota_outcome_from_states(transitions.iter().map(|t| t.2.as_str()));

            let chunk_diterima: Option<u64> = chunks
                .get(&(campaign_id.clone(), device_id.clone()))
                .and_then(|c| c.1);
            let chunk_total: Option<u64> = chunks
                .get(&(campaign_id.clone(), device_id.clone()))
                .and_then(|c| c.2);

            match outcome {
                "success" => {
                    success += 1;
                    success_durations.push(duration_s);
                }
                "rollback" => rollback += 1,
                "failure" => failure += 1,
                _ => in_progress += 1,
            }

            let transition_json: Vec<serde_json::Value> = transitions
                .iter()
                .map(|t| {
                    serde_json::json!({
                        "state": t.2,
                        "timestamp": t.0.to_rfc3339()
                    })
                })
                .collect();

            device_json.push(serde_json::json!({
                "device_id": device_id,
                "first_state": first.2,
                "first_timestamp": first.0.to_rfc3339(),
                "final_state": last.2,
                "final_timestamp": last.0.to_rfc3339(),
                "duration_s": duration_s,
                "outcome": outcome,
                "transitions": transition_json,
                "chunk_diterima": chunk_diterima,
                "chunk_total": chunk_total
            }));
        }

        let mean_duration_s = if success_durations.is_empty() {
            None
        } else {
            Some(success_durations.iter().sum::<f64>() / success_durations.len() as f64)
        };

        total_targets += devices.len() as i64;
        total_success += success;
        total_failure += failure;
        total_rollback += rollback;
        total_in_progress += in_progress;

        campaign_json.push(serde_json::json!({
            "campaign_id": campaign_id,
            "fw_version_sasaran": target_fw.get(campaign_id),
            "targets": devices.len(),
            "success": success,
            "failure": failure,
            "rollback": rollback,
            "in_progress": in_progress,
            "mean_duration_s_success": mean_duration_s,
            "devices": device_json
        }));
    }

    println!(
        "OTA campaign stats | kampanye={} dikecualikan_test={} tanpa_campaign={} tidak_terbaca={}",
        campaign_json.len(),
        excluded_test_docs,
        excluded_no_campaign,
        excluded_unparsable
    );

    Ok(serde_json::json!({
        "definition": "outcome per perangkat dari seluruh transisi: ada ROLLED_BACK=rollback (CONFIRMED setelah rollback tidak dihitung sukses), ada state mengandung FAIL=failure, berakhir CONFIRMED=success, lainnya=in_progress; durasi = timestamp terakhir - pertama (waktu perangkat); dokumen dengan id berawalan TEST- dikecualikan",
        "excluded_test_docs": excluded_test_docs,
        "excluded_no_campaign_id": excluded_no_campaign,
        "excluded_unparsable": excluded_unparsable,
        "states_seen": states_seen,
        "totals": {
            "campaigns": campaign_json.len(),
            "targets": total_targets,
            "success": total_success,
            "failure": total_failure,
            "rollback": total_rollback,
            "in_progress": total_in_progress
        },
        "campaigns": campaign_json
    }))
}

/// Menyimpan event state/online ke container device_health (type = "state_online").
pub async fn save_state_online(
    schema_version: &str,
    device_id: &str,
    msg_id: &str,
    ts: &str,
    ts_sync: Option<bool>,
    uptime_ms: Option<u64>,
    fw_version: Option<&str>,
    synthetic: bool,
    status: &str,
    alasan: &str,
    slot_aktif: &str,
    received_at: Option<&str>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = "device_health";

    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let url = format!(
        "{}/{}/docs",
        endpoint.trim_end_matches('/'),
        resource_link
    );

    let date = httpdate::fmt_http_date(std::time::SystemTime::now());

    let authorization =
        generate_authorization("POST", "docs", &resource_link, &date, &key)
            .map_err(|error| std::io::Error::other(error.to_string()))?;

    let item = serde_json::json!({
        "id": msg_id,
        "type": "state_online",
        "schema_version": schema_version,
        "device_id": device_id,
        "msg_id": msg_id,
        "timestamp": ts,
        "ts_sync": ts_sync,
        "uptime_ms": uptime_ms,
        "fw_version": fw_version,
        "synthetic": synthetic,
        "status": status,
        "alasan": alasan,
        "slot_aktif": slot_aktif,
        "received_at": received_at
    });

    let response = Client::new()
        .post(&url)
        .header("Authorization", authorization)
        .header("x-ms-date", &date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/json")
        .header(
            "x-ms-documentdb-partitionkey",
            serde_json::json!([device_id]).to_string(),
        )
        .json(&item)
        .send()
        .await?;

    let status_code = response.status();

    if status_code == reqwest::StatusCode::CONFLICT {
        println!(
            "Duplikat state/online diabaikan | device={} msg_id={}",
            device_id, msg_id
        );
        record_duplicate_event("state_online", device_id, msg_id, received_at, synthetic).await;
        return Ok(());
    }

    if !status_code.is_success() {
        let body = response.text().await?;
        return Err(
            format!("Gagal menyimpan state/online: {} - {}", status_code, body).into()
        );
    }

    println!(
        "State online tersimpan | device={} status={} alasan={} msg_id={}",
        device_id, status, alasan, msg_id
    );

    Ok(())
}

/// Device availability dari event state/online.
/// Waktu event = received_at (enqueued time Event Hubs).
pub async fn get_device_availability() -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let documents = query_container_documents(
        "device_health",
        "SELECT c.device_id, c.status, c.alasan, c.received_at FROM c WHERE c.type = 'state_online' AND (NOT IS_DEFINED(c.synthetic) OR c.synthetic = false)",
    )
    .await?;

    let now = chrono::Utc::now();
    let mut excluded = 0_i64;
    let mut events: std::collections::BTreeMap<String, Vec<(chrono::DateTime<chrono::Utc>, bool)>> =
        std::collections::BTreeMap::new();

    for document in &documents {
        let (Some(device), Some(status), Some(received)) = (
            document["device_id"].as_str(),
            document["status"].as_str(),
            document["received_at"].as_str(),
        ) else {
            excluded += 1;
            continue;
        };

        let Ok(time) = chrono::DateTime::parse_from_rfc3339(received) else {
            excluded += 1;
            continue;
        };

        let online = match status {
            "online" => true,
            "offline" => false,
            _ => {
                excluded += 1;
                continue;
            }
        };

        events
            .entry(device.to_string())
            .or_default()
            .push((time.with_timezone(&chrono::Utc), online));
    }

    let mut device_json: Vec<serde_json::Value> = Vec::new();

    for (device, list) in events.iter_mut() {
        list.sort_by(|a, b| a.0.cmp(&b.0));

        let window_start = list[0].0;
        let mut online_s = 0.0_f64;
        let mut offline_s = 0.0_f64;
        let mut episodes: Vec<serde_json::Value> = Vec::new();
        let mut current: Option<(bool, chrono::DateTime<chrono::Utc>)> = None;

        for (time, online) in list.iter() {
            let previous = current;

            match previous {
                None => current = Some((*online, *time)),
                Some((state, _)) if state == *online => {}
                Some((state, since)) => {
                    let secs = (*time - since).num_milliseconds() as f64 / 1000.0;

                    if state {
                        online_s += secs;
                    } else {
                        offline_s += secs;
                        episodes.push(serde_json::json!({
                            "start": since.to_rfc3339(),
                            "end": time.to_rfc3339(),
                            "duration_s": secs,
                            "ongoing": false
                        }));
                    }

                    current = Some((*online, *time));
                }
            }
        }

        let mut current_state = "unknown";

        if let Some((state, since)) = current {
            let secs = ((now - since).num_milliseconds() as f64 / 1000.0).max(0.0);

            if state {
                online_s += secs;
                current_state = "online";
            } else {
                offline_s += secs;
                current_state = "offline";
                episodes.push(serde_json::json!({
                    "start": since.to_rfc3339(),
                    "end": now.to_rfc3339(),
                    "duration_s": secs,
                    "ongoing": true
                }));
            }
        }

        let last_reason: String = documents
            .iter()
            .filter(|d| d["device_id"].as_str() == Some(device.as_str()))
            .filter(|d| matches!(d["status"].as_str(), Some("online") | Some("offline")))
            .filter_map(|d| {
                let t = chrono::DateTime::parse_from_rfc3339(d["received_at"].as_str()?).ok()?;
                Some((t, d["alasan"].as_str().unwrap_or("").to_string()))
            })
            .max_by_key(|(t, _)| *t)
            .map(|(_, r)| r)
            .unwrap_or_default();

        let state_detail = match (current_state, last_reason.as_str()) {
            ("online", _) => "online",
            ("offline", "shutdown") => "offline_pemberitahuan",
            ("offline", "will") => "offline_hilang_kontak",
            _ => "tidak_diketahui",
        };

        let observed_s = online_s + offline_s;
        let online_proportion = if observed_s > 0.0 {
            Some(online_s / observed_s)
        } else {
            None
        };

        device_json.push(serde_json::json!({
            "device_id": device,
            "events": list.len(),
            "window_start": window_start.to_rfc3339(),
            "window_end": now.to_rfc3339(),
            "observed_s": observed_s,
            "online_s": online_s,
            "offline_s": offline_s,
            "online_proportion": online_proportion,
            "offline_episodes": episodes.len(),
            "current_state": current_state,
            "current_reason": last_reason,
            "state_detail": state_detail,
            "offline_episode_list": episodes
        }));
    }

    println!(
        "Device availability | dokumen={} perangkat={} dikecualikan={}",
        documents.len(),
        device_json.len(),
        excluded
    );

    Ok(serde_json::json!({
        "definition": "waktu event = received_at (enqueued time Event Hubs); offline dari pesan will terdeteksi saat IoT Hub menerbitkannya sehingga bisa terlambat dari putus sebenarnya; jendela pengamatan = event pertama sampai generated_at; keadaan sebelum event pertama tidak diketahui",
        "generated_at": now.to_rfc3339(),
        "documents": documents.len(),
        "excluded_unparsable": excluded,
        "devices": device_json
    }))
}

pub async fn save_firmware_metadata(
    device_id: &str,
    version: &str,
    filename: &str,
    size: usize,
    sha256: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;

    // Container khusus untuk metadata firmware
    let container = std::env::var("COSMOS_FIRMWARE_CONTAINER")?;

    let client = Client::new();

    let date = chrono::Utc::now()
        .format("%a, %d %b %Y %H:%M:%S GMT")
        .to_string();

    let resource_link = format!("dbs/{}/colls/{}", database, container);

    let authorization = generate_authorization("POST", "docs", &resource_link, &date, &key)?;

    let url = format!("{}/{}/docs", endpoint.trim_end_matches('/'), resource_link);

    let item = serde_json::json!({
        "id": format!("{}-{}", device_id, version),
        "type": "firmware",
        "device_id": device_id,
        "version": version,
        "filename": filename,
        "size": size,
        "sha256": sha256,
        "uploaded_at": chrono::Utc::now().to_rfc3339()
    });

    let response = client
        .post(&url)
        .header("Authorization", authorization)
        .header("x-ms-date", &date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/json")
        .header(
            "x-ms-documentdb-partitionkey",
            serde_json::json!([device_id]).to_string(),
        )
        .json(&item)
        .send()
        .await?;

    let status = response.status();

    if !status.is_success() {
        let body = response.text().await?;
        return Err(format!("Gagal menyimpan metadata firmware: {} - {}", status, body).into());
    }

    println!(
        "Metadata firmware tersimpan di Cosmos DB | device={} version={}",
        device_id, version
    );

    Ok(())
}

pub async fn get_firmware_metadata(
    device_id: &str,
) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = std::env::var("COSMOS_FIRMWARE_CONTAINER")?;

    let url = format!(
        "{}/dbs/{}/colls/{}/docs",
        endpoint.trim_end_matches('/'),
        database,
        container
    );

    let date = httpdate::fmt_http_date(std::time::SystemTime::now());
    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let authorization = generate_authorization("POST", "docs", &resource_link, &date, &key)?;

    let client = reqwest::Client::new();
    let query = serde_json::json!({
        "query": "SELECT * FROM c WHERE c.type = 'firmware' AND c.device_id = @device_id",
        "parameters": [
            { "name": "@device_id", "value": device_id }
        ]
    });

    let response = client
        .post(&url)
        .header("Authorization", authorization)
        .header("x-ms-date", &date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/query+json")
        .header("x-ms-documentdb-isquery", "true")
        .header("x-ms-documentdb-query-enablecrosspartition", "true")
        .json(&query)
        .send()
        .await?;

    let status = response.status();
    let body = response.text().await?;

    if !status.is_success() {
        return Err(format!("Gagal mengambil metadata firmware: {} - {}", status, body).into());
    }

    let result: serde_json::Value = serde_json::from_str(&body)?;
    let items = result["Documents"].as_array().cloned().unwrap_or_default();

    Ok(items)
}

const LATEX_REPORT_ID: &str = "laporan-latex-terbaru";
const LATEX_REPORT_PARTITION: &str = "laporan";

pub async fn save_latex_report(
    label: &str,
    sha256: &str,
    size_bytes: usize,
    pdf_base64: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = std::env::var("COSMOS_FIRMWARE_CONTAINER")?;

    let client = Client::new();
    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let url = format!("{}/{}/docs", endpoint.trim_end_matches('/'), resource_link);
    let date = httpdate::fmt_http_date(std::time::SystemTime::now());
    let authorization = generate_authorization("POST", "docs", &resource_link, &date, &key)
        .map_err(|error| std::io::Error::other(error.to_string()))?;

    let item = serde_json::json!({
        "id": LATEX_REPORT_ID,
        "type": "laporan_latex",
        "device_id": LATEX_REPORT_PARTITION,
        "label": label,
        "sha256": sha256,
        "size_bytes": size_bytes,
        "uploaded_at": chrono::Utc::now().to_rfc3339(),
        "pdf_base64": pdf_base64
    });

    let response = client
        .post(&url)
        .header("Authorization", authorization)
        .header("x-ms-date", &date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/json")
        .header(
            "x-ms-documentdb-partitionkey",
            serde_json::json!([LATEX_REPORT_PARTITION]).to_string(),
        )
        .header("x-ms-documentdb-is-upsert", "true")
        .json(&item)
        .send()
        .await?;

    let status = response.status();
    if !status.is_success() {
        let body = response.text().await?;
        return Err(format!("Gagal menyimpan laporan LaTeX: {} - {}", status, body).into());
    }

    println!("Laporan LaTeX tersimpan | label={} size={}", label, size_bytes);
    Ok(())
}

pub async fn get_latex_report(
    include_pdf: bool,
) -> Result<Option<serde_json::Value>, Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = std::env::var("COSMOS_FIRMWARE_CONTAINER")?;

    let client = Client::new();
    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let url = format!("{}/{}/docs", endpoint.trim_end_matches('/'), resource_link);
    let date = httpdate::fmt_http_date(std::time::SystemTime::now());
    let authorization = generate_authorization("POST", "docs", &resource_link, &date, &key)
        .map_err(|error| std::io::Error::other(error.to_string()))?;

    let fields = if include_pdf {
        "c.id, c.label, c.sha256, c.size_bytes, c.uploaded_at, c.pdf_base64"
    } else {
        "c.id, c.label, c.sha256, c.size_bytes, c.uploaded_at"
    };

    let query = serde_json::json!({
        "query": format!("SELECT TOP 1 {} FROM c WHERE c.type = @type AND c.id = @id", fields),
        "parameters": [
            { "name": "@type", "value": "laporan_latex" },
            { "name": "@id", "value": LATEX_REPORT_ID }
        ]
    });

    let response = client
        .post(&url)
        .header("Authorization", authorization)
        .header("x-ms-date", &date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/query+json")
        .header("x-ms-documentdb-isquery", "true")
        .header(
            "x-ms-documentdb-partitionkey",
            serde_json::json!([LATEX_REPORT_PARTITION]).to_string(),
        )
        .json(&query)
        .send()
        .await?;

    let status = response.status();
    if !status.is_success() {
        let body = response.text().await?;
        return Err(format!("Gagal membaca laporan LaTeX: {} - {}", status, body).into());
    }

    let body: serde_json::Value = response.json().await?;
    Ok(body
        .get("Documents")
        .and_then(|d| d.as_array())
        .and_then(|a| a.first())
        .cloned())
}
pub async fn save_device_firmware_status(
    device_id: &str,
    firmware_version: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = std::env::var("COSMOS_FIRMWARE_CONTAINER")?;

    let client = Client::new();

    let resource_link = format!("dbs/{}/colls/{}", database, container);

    let url = format!("{}/{}/docs", endpoint.trim_end_matches('/'), resource_link);

    let date = httpdate::fmt_http_date(std::time::SystemTime::now());

    let authorization = generate_authorization("POST", "docs", &resource_link, &date, &key)
        .map_err(|error| std::io::Error::other(error.to_string()))?;

    let item = serde_json::json!({
        "id": format!("{}-status", device_id),
        "type": "device_status",
        "device_id": device_id,
        "firmware_version": firmware_version,
        "reported_at": chrono::Utc::now().to_rfc3339()
    });

    let response = client
        .post(&url)
        .header("Authorization", authorization)
        .header("x-ms-date", &date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/json")
        .header(
            "x-ms-documentdb-partitionkey",
            serde_json::json!([device_id]).to_string(),
        )
        .header("x-ms-documentdb-is-upsert", "true")
        .json(&item)
        .send()
        .await?;

    let status = response.status();

    if !status.is_success() {
        let body = response.text().await?;

        return Err(format!("Gagal menyimpan status firmware: {} - {}", status, body).into());
    }

    println!(
        "Status firmware tersimpan | device={} version={}",
        device_id, firmware_version
    );

    Ok(())
}



pub async fn get_device_firmware_status(
    device_id: &str,
) -> Result<Option<serde_json::Value>, Box<dyn std::error::Error>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;

    let client = Client::new();

    // 1. Periksa status firmware simulasi terlebih dahulu.
    let firmware_container = std::env::var("COSMOS_FIRMWARE_CONTAINER")?;
    let firmware_resource = format!(
        "dbs/{}/colls/{}",
        database, firmware_container
    );

    let firmware_url = format!(
        "{}/{}/docs",
        endpoint.trim_end_matches('/'),
        firmware_resource
    );

    let firmware_date =
        httpdate::fmt_http_date(std::time::SystemTime::now());

    let firmware_auth = generate_authorization(
        "POST",
        "docs",
        &firmware_resource,
        &firmware_date,
        &key,
    )?;

    let firmware_query = serde_json::json!({
        "query": "SELECT TOP 1 * FROM c WHERE c.type = @type AND c.device_id = @device_id AND IS_STRING(c.firmware_version) AND IS_STRING(c.reported_at) ORDER BY c.reported_at DESC",
        "parameters": [
            {
                "name": "@type",
                "value": "device_status"
            },
            {
                "name": "@device_id",
                "value": device_id
            }
        ]
    });

    let firmware_response = client
        .post(&firmware_url)
        .header("Authorization", firmware_auth)
        .header("x-ms-date", &firmware_date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/query+json")
        .header("x-ms-documentdb-isquery", "true")
        .header("x-ms-documentdb-query-enablecrosspartition", "true")
        .json(&firmware_query)
        .send()
        .await?;

    let firmware_status = firmware_response.status();
    let firmware_body = firmware_response.text().await?;

    if !firmware_status.is_success() {
        return Err(format!(
            "Gagal mengambil status firmware simulasi: {} - {}",
            firmware_status, firmware_body
        )
        .into());
    }

    let firmware_result: serde_json::Value =
        serde_json::from_str(&firmware_body)?;

    if let Some(document) = firmware_result["Documents"]
        .as_array()
        .and_then(|items| items.first())
    {
        return Ok(Some(serde_json::json!({
            "device_id": device_id,
            "firmware_version": document["firmware_version"],
            "reported_at": document["reported_at"],
            "simulated": true,
            "mode": "simulation"
        })));
    }

    // 2. Jika tidak ada status simulasi, gunakan data inference.
    let container = "inference_data";

    let resource_link = format!(
        "dbs/{}/colls/{}",
        database, container
    );

    let url = format!(
        "{}/{}/docs",
        endpoint.trim_end_matches('/'),
        resource_link
    );

    let date = httpdate::fmt_http_date(std::time::SystemTime::now());

    let authorization =
        generate_authorization("POST", "docs", &resource_link, &date, &key)?;

    let query = serde_json::json!({
        "query": "SELECT TOP 1 * FROM c WHERE c.type = @type AND c.device_id = @device_id AND IS_STRING(c.fw_version) AND IS_STRING(c.timestamp) ORDER BY c.timestamp DESC",
        "parameters": [
            {
                "name": "@type",
                "value": "inference"
            },
            {
                "name": "@device_id",
                "value": device_id
            }
        ]
    });

    let response = client
        .post(&url)
        .header("Authorization", authorization)
        .header("x-ms-date", &date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/query+json")
        .header("x-ms-documentdb-isquery", "true")
        .header("x-ms-documentdb-query-enablecrosspartition", "true")
        .json(&query)
        .send()
        .await?;

    let status = response.status();
    let body = response.text().await?;

    if !status.is_success() {
        return Err(format!(
            "Gagal mengambil status firmware: {} - {}",
            status, body
        )
        .into());
    }

    let result: serde_json::Value = serde_json::from_str(&body)?;

    let latest = result["Documents"]
        .as_array()
        .and_then(|items| items.first())
        .cloned();

    let firmware_status = latest.map(|document| {
        let mode = document["mode"].as_str().unwrap_or("");
        let synthetic = document["synthetic"]
            .as_bool()
            .unwrap_or(false);

        serde_json::json!({
            "device_id": device_id,
            "firmware_version": document["fw_version"],
            "reported_at": document["timestamp"],
            "simulated": synthetic || mode == "replay",
            "mode": mode
        })
    });

    Ok(firmware_status)
}

pub async fn save_sensor_reading(
    device_id: &str,
    temperature: f64,
    humidity: f64,
    gas_sensors: [f64; 8],
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use serde_json::json;

    if !temperature.is_finite()
        || !humidity.is_finite()
        || gas_sensors.iter().any(|value| !value.is_finite())
    {
        return Err("Nilai sensor harus berupa angka yang valid".into());
    }

    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;

    // Container khusus data sensor
    let container = "sensor_data";

    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let url = format!("{}/{}/docs", endpoint.trim_end_matches('/'), resource_link);

    let date = httpdate::fmt_http_date(std::time::SystemTime::now());
    let authorization = generate_authorization("POST", "docs", &resource_link, &date, &key)
        .map_err(|error| std::io::Error::other(error.to_string()))?;

    let item = json!({
        "id": format!("{}-{}", device_id, chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()),
        "type": "sensor_reading",
        "device_id": device_id,
        "timestamp": chrono::Utc::now().to_rfc3339(),
        "temperature": temperature,
        "humidity": humidity,
        "gas_sensors": gas_sensors
    });

    let client = Client::new();

    let response = client
        .post(&url)
        .header("Authorization", authorization)
        .header("x-ms-date", &date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/json")
        .header(
            "x-ms-documentdb-partitionkey",
            json!([device_id]).to_string(),
        )
        .json(&item)
        .send()
        .await?;

    let status = response.status();

    if !status.is_success() {
        let body = response.text().await?;
        return Err(format!("Gagal menyimpan pembacaan sensor: {} - {}", status, body).into());
    }

    println!("Data sensor tersimpan | device={}", device_id);

    Ok(())
}


pub async fn save_inference_reading(
    schema_version: &str,
    device_id: &str,
    msg_id: &str,
    ts: &str,
    ts_sync: bool,
    uptime_ms: u64,
    fw_version: &str,
    mode: &str,
    synthetic: bool,
    model_id: &str,
    model_sha256: &str,
    tugas: &str,
    label: &str,
    label_idx: i64,
    skor: &[f64],
    nilai: Option<f64>,
    nilai_satuan: Option<&str>,
    latensi_inferensi_us: u64,
    sumber_cuplikan: &str,
    received_at: Option<&str>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;

    let container = "inference_data";
    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let url = format!(
        "{}/{}/docs",
        endpoint.trim_end_matches('/'),
        resource_link
    );

    let date = httpdate::fmt_http_date(std::time::SystemTime::now());

    let authorization =
        generate_authorization("POST", "docs", &resource_link, &date, &key)
            .map_err(|error| std::io::Error::other(error.to_string()))?;

    let confidence = skor
        .iter()
        .copied()
        .fold(0.0_f64, f64::max);

    let item = serde_json::json!({
        "id": msg_id,
        "type": "inference",
        "schema_version": schema_version,
        "device_id": device_id,
        "msg_id": msg_id,
        "timestamp": ts,
        "ts_sync": ts_sync,
        "uptime_ms": uptime_ms,
        "fw_version": fw_version,
        "mode": mode,
        "synthetic": synthetic,
        "model_id": model_id,
        "model_sha256": model_sha256,
        "tugas": tugas,
        "classification": label,
        "label_idx": label_idx,
        "skor": skor,
        "nilai": nilai,
        "nilai_satuan": nilai_satuan,
        "confidence": confidence,
        "latensi_inferensi_us": latensi_inferensi_us,
        "sumber_cuplikan": sumber_cuplikan,
        "received_at": received_at
    });

    let response = Client::new()
        .post(&url)
        .header("Authorization", authorization)
        .header("x-ms-date", &date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/json")
        .header(
            "x-ms-documentdb-partitionkey",
            serde_json::json!([device_id]).to_string(),
        )
        .json(&item)
        .send()
        .await?;

    let status = response.status();

    if status == reqwest::StatusCode::CONFLICT {
        println!(
            "Duplikat inference diabaikan | device={} msg_id={}",
            device_id, msg_id
        );
        record_duplicate_event("inference", device_id, msg_id, received_at, synthetic).await;

        return Ok(());
    }

    if !status.is_success() {
        let body = response.text().await?;

        return Err(
            format!("Gagal menyimpan inference: {} - {}", status, body).into()
        );
    }

    println!(
     "Data inference tersimpan | device={} msg_id={} label={}",
      device_id, msg_id, label
    );

    Ok(())
}


/// Mencatat pesan duplikat (HTTP 409) untuk statistik ingestion health.
/// Dokumen disimpan di container dead_letter dengan type = "duplicate".
/// Gagal mencatat tidak boleh menggagalkan pemrosesan pesan.
async fn record_duplicate_event(
    category: &str,
    device_id: &str,
    msg_id: &str,
    received_at: Option<&str>,
    synthetic: bool,
) {
    let result: Result<(), Box<dyn std::error::Error + Send + Sync>> = async {
        let endpoint = std::env::var("COSMOS_ENDPOINT")?;
        let key = std::env::var("COSMOS_KEY")?;
        let database = std::env::var("COSMOS_DATABASE")?;
        let container = "dead_letter";

        let resource_link = format!("dbs/{}/colls/{}", database, container);
        let url = format!("{}/{}/docs", endpoint.trim_end_matches('/'), resource_link);

        let date = httpdate::fmt_http_date(std::time::SystemTime::now());

        let authorization = generate_authorization("POST", "docs", &resource_link, &date, &key)
            .map_err(|error| std::io::Error::other(error.to_string()))?;

        let item = serde_json::json!({
            "id": format!(
                "dup-{}-{}-{}-{}",
                category,
                device_id,
                msg_id,
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
            ),
            "type": "duplicate",
            "category": category,
            "device_id": device_id,
            "msg_id": msg_id,
            "synthetic": synthetic,
            "received_at": received_at,
            "recorded_at": chrono::Utc::now().to_rfc3339()
        });

        let response = Client::new()
            .post(&url)
            .header("Authorization", authorization)
            .header("x-ms-date", &date)
            .header("x-ms-version", "2018-12-31")
            .header("Content-Type", "application/json")
            .header(
                "x-ms-documentdb-partitionkey",
                serde_json::json!([device_id]).to_string(),
            )
            .json(&item)
            .send()
            .await?;

        let status = response.status();

        if !status.is_success() {
            let body = response.text().await?;
            return Err(format!("Gagal mencatat duplikat: {} - {}", status, body).into());
        }

        Ok(())
    }
    .await;

    if let Err(error) = result {
        eprintln!(
            "Peringatan: duplikat tidak tercatat | category={} device={} msg_id={} | {}",
            category, device_id, msg_id, error
        );
    }
}

pub async fn save_ota_status(
    schema_version: &str,
    device_id: &str,
    msg_id: &str,
    ts: &str,
    ts_sync: bool,
    uptime_ms: u64,
    campaign_id: &str,
    state: &str,
    state_sebelumnya: &str,
   alasan: Option<&str>,
    chunk_diterima: u64,
    chunk_total: u64,
    fw_version_berjalan: &str,
    fw_version_sasaran: &str,
    slot_aktif: &str,
    slot_sasaran: &str,
    received_at: Option<&str>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = std::env::var("COSMOS_FIRMWARE_CONTAINER")?;

    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let url = format!(
        "{}/{}/docs",
        endpoint.trim_end_matches('/'),
        resource_link
    );

    let date = httpdate::fmt_http_date(std::time::SystemTime::now());

    let authorization =
        generate_authorization("POST", "docs", &resource_link, &date, &key)
            .map_err(|error| std::io::Error::other(error.to_string()))?;

    let item = serde_json::json!({
        "id": msg_id,
        "type": "ota_status",
        "schema_version": schema_version,
        "device_id": device_id,
        "msg_id": msg_id,
        "timestamp": ts,
        "ts_sync": ts_sync,
        "uptime_ms": uptime_ms,
        "campaign_id": campaign_id,
        "state": state,
        "state_sebelumnya": state_sebelumnya,
        "alasan": alasan,
        "chunk_diterima": chunk_diterima,
        "chunk_total": chunk_total,
        "fw_version_berjalan": fw_version_berjalan,
        "fw_version_sasaran": fw_version_sasaran,
        "slot_aktif": slot_aktif,
        "slot_sasaran": slot_sasaran,
        "received_at": received_at
    });

    let response = Client::new()
        .post(&url)
        .header("Authorization", authorization)
        .header("x-ms-date", &date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/json")
        .header(
            "x-ms-documentdb-partitionkey",
            serde_json::json!([device_id]).to_string(),
        )
        .json(&item)
        .send()
        .await?;

    let status = response.status();

    if status == reqwest::StatusCode::CONFLICT {
        println!(
            "Duplikat OTA diabaikan | device={} msg_id={}",
            device_id, msg_id
        );
        record_duplicate_event("ota", device_id, msg_id, received_at, false).await;
        return Ok(());
    }

    if !status.is_success() {
        let body = response.text().await?;
        return Err(
            format!("Gagal menyimpan status OTA: {} - {}", status, body).into()
        );
    }

    println!(
        "Riwayat OTA tersimpan | device={} state={} msg_id={}",
        device_id, state, msg_id
    );

    Ok(())
}

pub async fn save_health_status(
    schema_version: &str,
    device_id: &str,
    msg_id: &str,
    ts: &str,
    ts_sync: bool,
    uptime_ms: u64,
    fw_version: &str,
    heap_bebas_byte: u64,
    slot_aktif: &str,
    received_at: Option<&str>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = "device_health";

    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let url = format!(
        "{}/{}/docs",
        endpoint.trim_end_matches('/'),
        resource_link
    );

    let date = httpdate::fmt_http_date(std::time::SystemTime::now());

    let authorization =
        generate_authorization("POST", "docs", &resource_link, &date, &key)
            .map_err(|error| std::io::Error::other(error.to_string()))?;

    let item = serde_json::json!({
        "id": msg_id,
        "type": "health",
        "schema_version": schema_version,
        "device_id": device_id,
        "msg_id": msg_id,
        "timestamp": ts,
        "ts_sync": ts_sync,
        "uptime_ms": uptime_ms,
        "fw_version": fw_version,
        "heap_bebas_byte": heap_bebas_byte,
        "slot_aktif": slot_aktif,
        "received_at": received_at
    });

    let response = Client::new()
        .post(&url)
        .header("Authorization", authorization)
        .header("x-ms-date", &date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/json")
        .header(
            "x-ms-documentdb-partitionkey",
            serde_json::json!([device_id]).to_string(),
        )
        .json(&item)
        .send()
        .await?;

    let status = response.status();

    if status == reqwest::StatusCode::CONFLICT {
        println!(
            "Duplikat Health diabaikan | device={} msg_id={}",
            device_id, msg_id
        );
        record_duplicate_event("health", device_id, msg_id, received_at, false).await;
        return Ok(());
    }

    if !status.is_success() {
        let body = response.text().await?;
        return Err(
            format!("Gagal menyimpan status Health: {} - {}", status, body).into()
        );
    }

    println!(
        "Status Health tersimpan | device={} msg_id={}",
        device_id, msg_id
    );

    Ok(())
}

pub async fn save_dead_letter(
    device_id: &str,
    msg_id: Option<&str>,
    reason: &str,
    field: Option<&str>,
    raw_payload: &str,
    partition_id: &str,
    sequence_number: i64,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;

    let container = "dead_letter";
    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let url = format!("{}/{}/docs", endpoint.trim_end_matches('/'), resource_link);

    let date = httpdate::fmt_http_date(std::time::SystemTime::now());

    let authorization = generate_authorization("POST", "docs", &resource_link, &date, &key)
        .map_err(|error| std::io::Error::other(error.to_string()))?;

    let item = serde_json::json!({
        "id": format!("{}-{}-{}", partition_id, sequence_number, device_id),
        "type": "dead_letter",
        "device_id": device_id,
        "msg_id": msg_id,
        "reason": reason,
        "field": field,
        "raw_payload": raw_payload,
        "partition_id": partition_id,
        "sequence_number": sequence_number,
        "received_at": chrono::Utc::now().to_rfc3339()
    });

    let response = Client::new()
        .post(&url)
        .header("Authorization", authorization)
        .header("x-ms-date", &date)
        .header("x-ms-version", "2018-12-31")
        .header("Content-Type", "application/json")
        .header(
            "x-ms-documentdb-partitionkey",
            serde_json::json!([device_id]).to_string(),
        )
        .json(&item)
        .send()
        .await?;

    let status = response.status();

    if !status.is_success() {
        let body = response.text().await?;
        return Err(format!("Gagal menyimpan dead letter: {} - {}", status, body).into());
    }

    println!(
        "Dead letter tersimpan | device={} reason={}",
        device_id, reason
    );

    Ok(())
}

#[cfg(test)]
mod inference_tests {
    use super::*;

    #[tokio::test]
    async fn test_save_inference_to_cosmos() {
        dotenvy::dotenv().ok();

        let msg_id = "TEST-INFERENCE-DUPLICATE-001";

        
        let first_result = save_inference_reading(
            "1.0",
            "ESP32-001",
            msg_id,
            "2026-12-18T10:00:00Z",
            true,
            10000,
            "0.0.0",
            "replay",
            true,
            "P1-v1",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "klasifikasi",
            "ace-1",
            6,
            &[
                0.1, 0.2, 0.3, 0.4,
                0.5, 0.6, 0.7, 0.8,
                0.9, 0.1, 0.2, 0.3,
            ],
            None,
            None,
            86,
            "replay",
            None,
        )
        .await;


        assert!(
            first_result.is_ok(),
            "Pengiriman pertama gagal: {:?}",
            first_result.err()
        );

            let second_result = save_inference_reading(
            "1.0",
            "ESP32-001",
            msg_id,
            "2026-12-18T10:00:00Z",
            true,
            10000,
            "0.0.0",
            "replay",
            true,
            "P1-v1",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "klasifikasi",
            "ace-1",
            6,
            &[
                0.1, 0.2, 0.3, 0.4,
                0.5, 0.6, 0.7, 0.8,
                0.9, 0.1, 0.2, 0.3,
            ],
            None,
            None,
            86,
            "replay",
            None,
        )
        .await;

        assert!(
            second_result.is_ok(),
            "Pengiriman duplikat gagal: {:?}",
            second_result.err()
        );
    }

    #[tokio::test]
    async fn test_save_ota_status_to_cosmos() {
        dotenvy::dotenv().ok();

        let unique_msg_id = format!(
            "TEST-OTA-{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        );

        let result = save_ota_status(
            "1.0",
            "ESP32-001",
            &unique_msg_id,
            "2026-12-18T08:03:49Z",
            true,
            13430,
            "ota-t05-145945",
            "ROLLED_BACK",
            "REBOOTING",
        Some("boot_gagal_watchdog"),
            0,
            0,
            "0.0.1",
            "0.0.2",
            "factory",
            "A",
            None,
        )
        .await;

        assert!(
            result.is_ok(),
            "Penyimpanan OTA Status gagal: {:?}",
            result.err()
        );
    }

  #[tokio::test]
    async fn test_save_dead_letter_to_cosmos() {
        dotenvy::dotenv().ok();

        let unique_sequence = chrono::Utc::now()
            .timestamp_nanos_opt()
            .unwrap();

        let result = save_dead_letter(
            "ESP32-001",
            Some("TEST-DLQ-001"),
            "JSON payload tidak valid",
            None,
            r#"{"device_id": "ESP32-001", "temperature": "#,
            "0",
            unique_sequence,
        )
        .await;

        assert!(
            result.is_ok(),
            "Penyimpanan DLQ gagal: {:?}",
            result.err()
        );
    }
}