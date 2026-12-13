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
    let container = std::env::var("COSMOS_CONTAINER")?;

    let client = reqwest::Client::new();

    let resource_link = format!("dbs/{}/colls/{}", database, container);

    let url = format!("{}/{}/docs", endpoint.trim_end_matches('/'), resource_link);

    let query = serde_json::json!({
        "query": "SELECT * FROM c WHERE IS_DEFINED(c.classification)",
        "parameters": []
    });

    let mut reports = Vec::new();
    let mut continuation: Option<String> = None;
    let mut page_number = 0_usize;

    loop {
        page_number += 1;

        let date = chrono::Utc::now()
            .format("%a, %d %b %Y %H:%M:%S GMT")
            .to_string();

        let authorization = generate_authorization("POST", "docs", &resource_link, &date, &key)?;

        let mut request = client
            .post(&url)
            .header("Authorization", authorization)
            .header("x-ms-date", &date)
            .header("x-ms-version", "2018-12-31")
            .header("Content-Type", "application/query+json")
            .header("x-ms-documentdb-isquery", "true")
            .header("x-ms-documentdb-query-enablecrosspartition", "true")
            .json(&query);

        if let Some(token) = continuation.as_deref() {
            request = request.header("x-ms-continuation", token);
        }

        let response = request.send().await?;
        let status = response.status();

        if !status.is_success() {
            let error_status = status;
            let body = response.text().await?;

            return Err(format!(
                "Cosmos query gagal pada halaman {}: {} - {}",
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
    let container = std::env::var("COSMOS_CONTAINER")?;

    let client = reqwest::Client::new();

    let resource_link = format!("dbs/{}/colls/{}", database, container);

    let url = format!("{}/{}/docs", endpoint.trim_end_matches('/'), resource_link);

    let query = serde_json::json!({
        "query": "SELECT c.device_id, c.confidence FROM c WHERE IS_DEFINED(c.classification)",
        "parameters": []
    });

    let mut documents = Vec::new();
    let mut continuation: Option<String> = None;
    let mut page_number = 0_usize;

    loop {
        page_number += 1;

        let date = chrono::Utc::now()
            .format("%a, %d %b %Y %H:%M:%S GMT")
            .to_string();

        let authorization = generate_authorization("POST", "docs", &resource_link, &date, &key)?;

        let mut request = client
            .post(&url)
            .header("Authorization", authorization)
            .header("x-ms-date", &date)
            .header("x-ms-version", "2018-12-31")
            .header("Content-Type", "application/query+json")
            .header("x-ms-documentdb-isquery", "true")
            .header("x-ms-documentdb-query-enablecrosspartition", "true")
            .json(&query);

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

pub async fn get_reports_for_pdf()
-> Result<Vec<(i64, String, String, String, f64)>, Box<dyn std::error::Error>> {
    let documents = get_reports().await?;

    let mut reports = Vec::new();

    for document in documents {
        let id = (reports.len() + 1) as i64;

        let device_id = document["device_id"].as_str().unwrap_or("").to_string();

        let timestamp = document["timestamp"].as_str().unwrap_or("").to_string();

        let classification = document["classification"]
            .as_str()
            .unwrap_or("")
            .to_string();

        let confidence = document["confidence"].as_f64().unwrap_or(0.0);

        reports.push((id, device_id, timestamp, classification, confidence));
    }

    reports.sort_by(|a, b| a.0.cmp(&b.0));

    Ok(reports)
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
    let container = std::env::var("COSMOS_FIRMWARE_CONTAINER")?;

    let client = Client::new();
    let resource_link = format!("dbs/{}/colls/{}", database, container);
    let url = format!("{}/{}/docs", endpoint.trim_end_matches('/'), resource_link);

    let date = httpdate::fmt_http_date(std::time::SystemTime::now());

    let authorization = generate_authorization("POST", "docs", &resource_link, &date, &key)?;

    let query = serde_json::json!({
        "query": "SELECT * FROM c WHERE c.type = 'device_status' AND c.device_id = @device_id",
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
        return Err(format!("Gagal mengambil status firmware: {} - {}", status, body).into());
    }

    let result: serde_json::Value = serde_json::from_str(&body)?;

    let latest = result["Documents"]
        .as_array()
        .and_then(|items| {
            items.iter().max_by(|a, b| {
                a["reported_at"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(b["reported_at"].as_str().unwrap_or(""))
            })
        })
        .cloned();

    Ok(latest)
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
    let url = format!(
        "{}/{}/docs",
        endpoint.trim_end_matches('/'),
        resource_link
    );

    let date = httpdate::fmt_http_date(std::time::SystemTime::now());
    let authorization =
        generate_authorization("POST", "docs", &resource_link, &date, &key)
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
        return Err(format!(
            "Gagal menyimpan pembacaan sensor: {} - {}",
            status, body
        ).into());
    }

    println!("Data sensor tersimpan | device={}", device_id);

    Ok(())
}


pub async fn get_latest_sensor_reading(
    device_id: &str,
) -> Result<Option<serde_json::Value>, Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = "sensor_data";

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

    let query = serde_json::json!({
        "query": "SELECT TOP 1 * FROM c WHERE c.type = 'sensor_reading' AND c.device_id = @device_id ORDER BY c.timestamp DESC",
        "parameters": [
            { "name": "@device_id", "value": device_id }
        ]
    });

    let client = Client::new();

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
            "Gagal mengambil data sensor: {} - {}",
            status, body
        ).into());
    }

    let result: serde_json::Value = serde_json::from_str(&body)?;

    Ok(result["Documents"]
        .as_array()
        .and_then(|documents| documents.first())
        .cloned())
}

pub async fn get_sensor_history(
    device_id: &str,
) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error + Send + Sync>> {
    let endpoint = std::env::var("COSMOS_ENDPOINT")?;
    let key = std::env::var("COSMOS_KEY")?;
    let database = std::env::var("COSMOS_DATABASE")?;
    let container = "sensor_data";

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

    let query = serde_json::json!({
        "query": "SELECT TOP 30 * FROM c WHERE c.type = 'sensor_reading' AND c.device_id = @device_id ORDER BY c.timestamp DESC",
        "parameters": [
            { "name": "@device_id", "value": device_id }
        ]
    });

    let response = Client::new()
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
            "Gagal mengambil riwayat sensor: {} - {}",
            status, body
        )
        .into());
    }

    let result: serde_json::Value = serde_json::from_str(&body)?;

    Ok(result["Documents"]
        .as_array()
        .cloned()
        .unwrap_or_default())
}
