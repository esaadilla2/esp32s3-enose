
use serde::{Deserialize, Serialize};
use std::env;

#[derive(Debug, Serialize, Deserialize)]
pub struct Checkpoint {
    pub sequence_number: i64,
}

fn blob_url(partition_id: &str) -> Result<String, String> {
    let container_url = env::var("AZURE_BLOB_CONTAINER_URL")
        .map_err(|_| "AZURE_BLOB_CONTAINER_URL belum diatur".to_string())?;

    let sas = env::var("AZURE_BLOB_SAS_TOKEN")
        .map_err(|_| "AZURE_BLOB_SAS_TOKEN belum diatur".to_string())?;

    let sas = sas.trim().trim_start_matches('?');

    if sas.is_empty() {
        return Err("AZURE_BLOB_SAS_TOKEN kosong".to_string());
    }

    Ok(format!(
        "{}/partition-{}.json?{}",
        container_url.trim_end_matches('/'),
        partition_id,
        sas
    ))
}

pub async fn load_checkpoint(
    client: &reqwest::Client,
    partition_id: &str,
) -> Result<Option<Checkpoint>, String> {
    let url = blob_url(partition_id)?;

    let response = client
        .get(&url)
        .header("x-ms-version", "2023-11-03")
        .send()
        .await
        .map_err(|e| format!("Gagal menghubungi Blob Storage: {e}"))?;

    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }

    let response = response
        .error_for_status()
        .map_err(|e| format!("Gagal membaca checkpoint: {e}"))?;

    response
        .json::<Checkpoint>()
        .await
        .map(Some)
        .map_err(|e| format!("Format checkpoint tidak valid: {e}"))
}

pub async fn save_checkpoint(
    client: &reqwest::Client,
    partition_id: &str,
    sequence_number: i64,
) -> Result<(), String> {
    let url = blob_url(partition_id)?;

    let checkpoint = Checkpoint { sequence_number };

    let response = client
        .put(&url)
        .header("x-ms-version", "2023-11-03")
        .header("x-ms-blob-type", "BlockBlob")
        .header("Content-Type", "application/json")
        .json(&checkpoint)
        .send()
        .await
        .map_err(|e| format!("Gagal mengirim checkpoint: {e}"))?;

    response
        .error_for_status()
        .map(|_| ())
        .map_err(|e| format!("Gagal menyimpan checkpoint: {e}"))
}
