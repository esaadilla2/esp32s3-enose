use azure_messaging_eventhubs::{
    ConsumerClient, OpenReceiverOptions, StartLocation, StartPosition,
    models::AmqpSimpleValue,
};
use futures_util::StreamExt;
use std::{error::Error, sync::Arc, time::Duration};
use tokio::{task::JoinSet, time::sleep};

fn get_event_property(
    event: &azure_messaging_eventhubs::models::ReceivedEventData,
    key: &str,
) -> Option<String> {
    event
        .event_data()
        .properties()?
        .get(key)
        .and_then(|value| match value {
            AmqpSimpleValue::String(value) => Some(value.clone()),
            _ => None,
        })
}

#[derive(Debug)]
enum Telemetry {
    Firmware {
        device_id: String,
        firmware_version: String,
    },
    Sensor {
        device_id: String,
        temperature: f64,
        humidity: f64,
        gas_sensors: [f64; 8],
    },
    Inference {
        payload: InferencePayload,
    },
        OtaStatus {
        payload: OtaStatusPayload,
    },
    Health {
        payload: HealthPayload,
    },
    StateOnline {
        payload: StateOnlinePayload,
    },
}
#[derive(Debug)]
struct InferencePayload {
    schema_version: String,
    device_id: String,
    msg_id: String,
    ts: String,
    ts_sync: bool,
    uptime_ms: u64,
    fw_version: String,
    mode: String,
    synthetic: bool,
    model_id: String,
    model_sha256: String,
    tugas: String,
    label: String,
    label_idx: i64,
    skor: Vec<f64>,
    nilai: Option<f64>,
    nilai_satuan: Option<String>,
    latensi_inferensi_us: u64,
    sumber_cuplikan: String,
}

#[derive(Debug)]
struct OtaStatusPayload {
    schema_version: String,
    device_id: String,
    msg_id: String,
    ts: String,
    ts_sync: bool,
    uptime_ms: u64,
    campaign_id: String,
    state: String,
    state_sebelumnya: String,
    alasan: Option<String>,
    chunk_diterima: u64,
    chunk_total: u64,
    fw_version_berjalan: String,
    fw_version_sasaran: String,
    slot_aktif: String,
    slot_sasaran: String,
}

#[derive(Debug)]
struct HealthPayload {
    schema_version: String,
    device_id: String,
    msg_id: String,
    ts: String,
    ts_sync: bool,
    uptime_ms: u64,
    fw_version: String,
    heap_bebas_byte: u64,
    slot_aktif: String,
}

#[derive(Debug)]
struct StateOnlinePayload {
    schema_version: String,
    device_id: String,
    msg_id: String,
    ts: String,
    ts_sync: Option<bool>,
    uptime_ms: Option<u64>,
    fw_version: Option<String>,
    synthetic: bool,
    status: String,
    alasan: String,
    slot_aktif: String,
}
fn parse_inference(body: &[u8]) -> Result<InferencePayload, String> {
    if body.len() > 4096 {
        return Err("payload melebihi 4096 byte".to_string());
    }

    let value: serde_json::Value =
        serde_json::from_slice(body)
            .map_err(|_| "json_tidak_sah".to_string())?;

    let object = value
        .as_object()
        .ok_or_else(|| "payload harus berupa object JSON".to_string())?;

    let get_string = |key: &str| -> Result<String, String> {
        object
            .get(key)
            .and_then(|v| v.as_str())
            .filter(|v| !v.trim().is_empty())
            .map(str::to_string)
            .ok_or_else(|| format!("medan_hilang atau tipe_salah: {}", key))
    };

    let get_bool = |key: &str| -> Result<bool, String> {
        object
            .get(key)
            .and_then(|v| v.as_bool())
            .ok_or_else(|| format!("medan_hilang atau tipe_salah: {}", key))
    };

    let get_u64 = |key: &str| -> Result<u64, String> {
        object
            .get(key)
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("medan_hilang atau tipe_salah: {}", key))
    };

    let schema_version = get_string("schema_version")?;

    if schema_version != "1.0" {
        return Err("versi_tidak_dikenal".to_string());
    }

    let device_id = get_string("device_id")?;
    let msg_id = get_string("msg_id")?;
    let ts = get_string("ts")?;

    let parsed_ts = chrono::DateTime::parse_from_rfc3339(&ts)
            .map_err(|_| "ts harus menggunakan format ISO 8601".to_string())?;

        if parsed_ts.offset().local_minus_utc() != 0 {
            return Err("ts harus menggunakan zona waktu UTC".to_string());
        }
    let ts_sync = get_bool("ts_sync")?;
    let uptime_ms = get_u64("uptime_ms")?;
    let fw_version = get_string("fw_version")?;

    let mode = get_string("mode")?;
    if mode != "replay" && mode != "live" {
        return Err("mode harus replay atau live".to_string());
    }

    let synthetic = get_bool("synthetic")?;

    let model_id = get_string("model_id")?;
    let model_sha256 = get_string("model_sha256")?;

    if model_sha256.len() != 64
        || !model_sha256.chars().all(|c| c.is_ascii_hexdigit())
    {
        return Err("model_sha256 harus berupa 64 karakter hexadecimal".to_string());
    }

    let tugas = get_string("tugas")?;
    if tugas != "klasifikasi" {
        return Err("tugas harus klasifikasi".to_string());
    }

    let label = get_string("label")?;

    let label_idx = object
        .get("label_idx")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| "label_idx tidak valid".to_string())?;

    if !(0..12).contains(&label_idx) {
    return Err("label_idx harus berada pada rentang 0-11".to_string());
}

    let skor_value = object
        .get("skor")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "skor harus berupa array".to_string())?;

    if skor_value.len() != 12 {
        return Err("skor harus berisi tepat 12 elemen".to_string());
    }

    let mut skor = Vec::with_capacity(12);

    for item in skor_value {
        let score = item
            .as_f64()
            .ok_or_else(|| "elemen skor harus berupa angka".to_string())?;

        if !score.is_finite() {
            return Err("skor mengandung angka tidak valid".to_string());
        }

       if !(0.0..=1.0).contains(&score) {
        return Err("setiap skor harus berada pada rentang 0-1".to_string());
      }

        skor.push(score);
    }

    let nilai = object
        .get("nilai")
        .ok_or_else(|| "medan_hilang: nilai".to_string())?;

    if !nilai.is_null() {
        return Err("nilai harus null untuk tugas klasifikasi".to_string());
    }

    let nilai_satuan = object
        .get("nilai_satuan")
        .ok_or_else(|| "medan_hilang: nilai_satuan".to_string())?;

    if !nilai_satuan.is_null() {
        return Err("nilai_satuan harus null untuk tugas klasifikasi".to_string());
    }

    let latensi_inferensi_us = get_u64("latensi_inferensi_us")?;
    let sumber_cuplikan = get_string("sumber_cuplikan")?;

    Ok(InferencePayload {
        schema_version,
        device_id,
        msg_id,
        ts,
        ts_sync,
        uptime_ms,
        fw_version,
        mode,
        synthetic,
        model_id,
        model_sha256,
        tugas,
        label,
        label_idx,
        skor,
        nilai: None,
        nilai_satuan: None,
        latensi_inferensi_us,
        sumber_cuplikan,
    })
}

fn parse_ota_status(body: &[u8]) -> Result<OtaStatusPayload, String> {
    if body.len() > 4096 {
        return Err("payload melebihi 4096 byte".to_string());
    }

    let value: serde_json::Value =
        serde_json::from_slice(body)
            .map_err(|_| "json_tidak_sah".to_string())?;

    let object = value
        .as_object()
        .ok_or_else(|| "payload harus berupa object JSON".to_string())?;

    let get_string = |key: &str| -> Result<String, String> {
        object
            .get(key)
            .and_then(|v| v.as_str())
            .filter(|v| !v.trim().is_empty())
            .map(str::to_string)
            .ok_or_else(|| format!("medan_hilang atau tipe_salah: {}", key))
    };

    let get_bool = |key: &str| -> Result<bool, String> {
        object
            .get(key)
            .and_then(|v| v.as_bool())
            .ok_or_else(|| format!("medan_hilang atau tipe_salah: {}", key))
    };

    let get_u64 = |key: &str| -> Result<u64, String> {
        object
            .get(key)
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("medan_hilang atau tipe_salah: {}", key))
    };

    let schema_version = get_string("schema_version")?;

    if schema_version != "1.0" {
        return Err("versi_tidak_dikenal".to_string());
    }

    let device_id = get_string("device_id")?;
    let msg_id = get_string("msg_id")?;
    let ts = get_string("ts")?;

    let parsed_ts = chrono::DateTime::parse_from_rfc3339(&ts)
        .map_err(|_| "ts harus menggunakan format ISO 8601".to_string())?;

    if parsed_ts.offset().local_minus_utc() != 0 {
        return Err("ts harus menggunakan zona waktu UTC".to_string());
    }

    let ts_sync = get_bool("ts_sync")?;
    let uptime_ms = get_u64("uptime_ms")?;

    let campaign_id = get_string("campaign_id")?;
    let state = get_string("state")?;
    let state_sebelumnya = get_string("state_sebelumnya")?;
    let alasan = match object.get("alasan") {
    Some(serde_json::Value::Null) => None,
    Some(serde_json::Value::String(value)) => Some(value.clone()),
    _ => return Err("medan_hilang atau tipe_salah: alasan".to_string()),
};

    let chunk_diterima = get_u64("chunk_diterima")?;
    let chunk_total = get_u64("chunk_total")?;

    let fw_version_berjalan = get_string("fw_version_berjalan")?;
    let fw_version_sasaran = get_string("fw_version_sasaran")?;

    let slot_aktif = get_string("slot_aktif")?;
    let slot_sasaran = get_string("slot_sasaran")?;

    Ok(OtaStatusPayload {
        schema_version,
        device_id,
        msg_id,
        ts,
        ts_sync,
        uptime_ms,
        campaign_id,
        state,
        state_sebelumnya,
        alasan,
        chunk_diterima,
        chunk_total,
        fw_version_berjalan,
        fw_version_sasaran,
        slot_aktif,
        slot_sasaran,
    })
}
fn parse_health(body: &[u8]) -> Result<HealthPayload, String> {
    if body.len() > 4096 {
        return Err("payload melebihi 4096 byte".to_string());
    }

    let value: serde_json::Value =
        serde_json::from_slice(body)
            .map_err(|_| "json_tidak_sah".to_string())?;

    let object = value
        .as_object()
        .ok_or_else(|| "payload harus berupa object JSON".to_string())?;

    let get_string = |key: &str| -> Result<String, String> {
        object
            .get(key)
            .and_then(|v| v.as_str())
            .filter(|v| !v.trim().is_empty())
            .map(str::to_string)
            .ok_or_else(|| format!("medan_hilang atau tipe_salah: {}", key))
    };

    let get_bool = |key: &str| -> Result<bool, String> {
        object
            .get(key)
            .and_then(|v| v.as_bool())
            .ok_or_else(|| format!("medan_hilang atau tipe_salah: {}", key))
    };

    let get_u64 = |key: &str| -> Result<u64, String> {
        object
            .get(key)
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("medan_hilang atau tipe_salah: {}", key))
    };

    let schema_version = get_string("schema_version")?;

    if schema_version != "1.0" {
        return Err("versi_tidak_dikenal".to_string());
    }

    let device_id = get_string("device_id")?;
    let msg_id = get_string("msg_id")?;
    let ts = get_string("ts")?;

    let parsed_ts = chrono::DateTime::parse_from_rfc3339(&ts)
        .map_err(|_| "ts harus menggunakan format ISO 8601".to_string())?;

    if parsed_ts.offset().local_minus_utc() != 0 {
        return Err("ts harus menggunakan zona waktu UTC".to_string());
    }

    let ts_sync = get_bool("ts_sync")?;
    let uptime_ms = get_u64("uptime_ms")?;
    let fw_version = get_string("fw_version")?;
    let heap_bebas_byte = get_u64("heap_bebas_byte")?;
    let slot_aktif = get_string("slot_aktif")?;

    Ok(HealthPayload {
        schema_version,
        device_id,
        msg_id,
        ts,
        ts_sync,
        uptime_ms,
        fw_version,
        heap_bebas_byte,
        slot_aktif,
    })
}

fn parse_state_online(body: &[u8]) -> Result<StateOnlinePayload, String> {
    if body.len() > 4096 {
        return Err("payload melebihi 4096 byte".to_string());
    }

    let value: serde_json::Value =
        serde_json::from_slice(body)
            .map_err(|_| "json_tidak_sah".to_string())?;

    let object = value
        .as_object()
        .ok_or_else(|| "payload harus berupa object JSON".to_string())?;

    let get_string = |key: &str| -> Result<String, String> {
        object
            .get(key)
            .and_then(|v| v.as_str())
            .filter(|v| !v.trim().is_empty())
            .map(str::to_string)
            .ok_or_else(|| format!("medan_hilang atau tipe_salah: {}", key))
    };

    let schema_version = get_string("schema_version")?;

    if schema_version != "1.0" {
        return Err("versi_tidak_dikenal".to_string());
    }

    let device_id = get_string("device_id")?;
    let msg_id = get_string("msg_id")?;
    let ts = get_string("ts")?;

    let parsed_ts = chrono::DateTime::parse_from_rfc3339(&ts)
        .map_err(|_| "ts harus menggunakan format ISO 8601".to_string())?;

    if parsed_ts.offset().local_minus_utc() != 0 {
        return Err("ts harus menggunakan zona waktu UTC".to_string());
    }

    let status = get_string("status")?;

    if status != "online" && status != "offline" {
        return Err(format!("nilai_tidak_dikenal: status={}", status));
    }

    let alasan = get_string("alasan")?;

    if !matches!(alasan.as_str(), "boot" | "reconnect" | "will" | "shutdown") {
        return Err(format!("nilai_tidak_dikenal: alasan={}", alasan));
    }

    let slot_aktif = get_string("slot_aktif")?;

    let ts_sync = object.get("ts_sync").and_then(|v| v.as_bool());
    let uptime_ms = object.get("uptime_ms").and_then(|v| v.as_u64());
    let fw_version = object
        .get("fw_version")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let synthetic = object
        .get("synthetic")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    Ok(StateOnlinePayload {
        schema_version,
        device_id,
        msg_id,
        ts,
        ts_sync,
        uptime_ms,
        fw_version,
        synthetic,
        status,
        alasan,
        slot_aktif,
    })
}
fn parse_telemetry(body: &[u8]) -> Result<Telemetry, String> {
    let value: serde_json::Value =
        serde_json::from_slice(body).map_err(|error| format!("JSON tidak valid: {error}"))?;

    let object = value
        .as_object()
        .ok_or_else(|| "Payload harus berupa objek JSON".to_string())?;

    let device_id = object
        .get("device_id")
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| "device_id tidak ditemukan".to_string())?
        .to_string();

    // Mengenali pesan hasil inferensi Class 5A.
    if object.contains_key("model_id") {
        let payload = parse_inference(body)?;
        return Ok(Telemetry::Inference { payload });
    }

    // Prioritaskan format status firmware yang sudah digunakan.
    if let Some(version) = object
        .get("firmware_version")
        .and_then(serde_json::Value::as_str)
    {
        if version.trim().is_empty() {
            return Err("firmware_version kosong".to_string());
        }

        return Ok(Telemetry::Firmware {
            device_id,
            firmware_version: version.to_string(),
        });
    }

    let temperature = object
        .get("temperature")
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| "temperature tidak valid atau tidak tersedia".to_string())?;

    let humidity = object
        .get("humidity")
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| "humidity tidak valid atau tidak tersedia".to_string())?;

    let values = object
        .get("gas_sensors")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "gas_sensors harus berupa array".to_string())?;

    if values.len() != 8 {
        return Err(format!(
            "Diperlukan 8 nilai gas_sensors, ditemukan {}",
            values.len()
        ));
    }

    let mut gas_sensors = [0.0_f64; 8];

    for (index, value) in values.iter().enumerate() {
        gas_sensors[index] = value
            .as_f64()
            .ok_or_else(|| format!("Nilai gas sensor ke-{} tidak valid", index + 1))?;
    }

    if !temperature.is_finite()
        || !humidity.is_finite()
        || gas_sensors.iter().any(|value| !value.is_finite())
    {
        return Err("Payload berisi nilai sensor non-finite".to_string());
    }

    Ok(Telemetry::Sensor {
        device_id,
        temperature,
        humidity,
        gas_sensors,
    })
}

const INITIAL_RETRY_DELAY: Duration = Duration::from_secs(2);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);

fn next_retry_delay(current: Duration) -> Duration {
    current.saturating_mul(2).min(MAX_RETRY_DELAY)
}

pub async fn run_consumer() -> Result<(), Box<dyn Error>> {
    let connection_string = std::env::var("IOT_HUB_EVENTHUB_ENDPOINT")?;
    let eventhub_name = std::env::var("IOT_HUB_EVENTHUB_NAME")?;
    let consumer_group =
        std::env::var("IOT_HUB_EVENTHUB_CONSUMER_GROUP").unwrap_or_else(|_| "$Default".to_string());

    println!("Memulai Azure Event Hub consumer...");
    println!("Event Hub: {}", eventhub_name);
    println!("Consumer group: {}", consumer_group);

    let mut retry_delay = INITIAL_RETRY_DELAY;

    loop {
        let client = match ConsumerClient::builder()
            .with_consumer_group(consumer_group.clone())
            .open_with_connection_string(&connection_string, Some(&eventhub_name))
            .await
        {
            Ok(client) => client,
            Err(error) => {
                eprintln!(
                    "Gagal membuka consumer: {}. Retry dalam {:?}.",
                    error, retry_delay
                );
                sleep(retry_delay).await;
                retry_delay = next_retry_delay(retry_delay);
                continue;
            }
        };

        let properties = match client.get_eventhub_properties().await {
            Ok(properties) => properties,
            Err(error) => {
                eprintln!(
                    "Gagal mengambil partisi Event Hub: {}. Retry dalam {:?}.",
                    error, retry_delay
                );
                sleep(retry_delay).await;
                retry_delay = next_retry_delay(retry_delay);
                continue;
            }
        };

        let partition_ids = properties.partition_ids;

        if partition_ids.is_empty() {
            eprintln!("Event Hub tidak memiliki partisi. Mencoba kembali.");
            sleep(retry_delay).await;
            retry_delay = next_retry_delay(retry_delay);
            continue;
        }

        println!("Koneksi berhasil. Jumlah partisi: {}", partition_ids.len());

        retry_delay = INITIAL_RETRY_DELAY;
        drop(client);

        let mut tasks = JoinSet::new();

        for partition_id in partition_ids {
            let connection_string = Arc::new(connection_string.clone());
            let eventhub_name = Arc::new(eventhub_name.clone());
            let consumer_group = Arc::new(consumer_group.clone());

            tasks.spawn(async move {
                let mut delay = INITIAL_RETRY_DELAY;

                loop {
                    let client = match ConsumerClient::builder()
                        .with_consumer_group((*consumer_group).clone())
                        .open_with_connection_string(
                            connection_string.as_str(),
                            Some(eventhub_name.as_str()),
                        )
                        .await
                    {
                        Ok(client) => client,
                        Err(error) => {
                            eprintln!(
                                "Gagal membuat client partisi {}: {}",
                                partition_id, error
                            );
                            sleep(delay).await;
                            delay = next_retry_delay(delay);
                            continue;
                        }
                    };
                    let checkpoint_client = reqwest::Client::new();
                    let checkpoint = match crate::checkpoint::load_checkpoint(
                        &checkpoint_client,
                        &partition_id,
                    ).await {
                        Ok(checkpoint) => checkpoint,
                        Err(error) => {
                            eprintln!(
                                "Gagal membaca checkpoint partisi {}: {}. Retry dalam {:?}.",
                                partition_id, error, delay
                            );
                            drop(client);
                            sleep(delay).await;
                            delay = next_retry_delay(delay);
                            continue;
                        }
                    };

                    let start_position = match checkpoint {
                        Some(checkpoint) => {
                            println!(
                                "Checkpoint partisi {}: sequence_number={}",
                                partition_id, checkpoint.sequence_number
                            );

                            StartPosition {
                                location: StartLocation::SequenceNumber(checkpoint.sequence_number),
                                inclusive: false,
                            }
                        }
                        None => {
                            println!(
                                "Belum ada checkpoint untuk partisi {}; mulai dari event terbaru.",
                                partition_id
                            );

                            StartPosition {
                                location: StartLocation::Latest,
                                inclusive: false,
                            }
                        }
                    };

                    let options = OpenReceiverOptions {
                        start_position: Some(start_position),
                        ..Default::default()
                    };

                    let receiver = match client
                        .open_receiver_on_partition(partition_id.clone(), Some(options))
                        .await
                    {
                        Ok(receiver) => receiver,
                        Err(error) => {
                            eprintln!(
                                "Gagal membuka receiver partisi {}: {}",
                                partition_id, error
                            );
                            drop(client);
                            sleep(delay).await;
                            delay = next_retry_delay(delay);
                            continue;
                        }
                    };

                    println!("Receiver aktif: partisi {}", partition_id);
                    delay = INITIAL_RETRY_DELAY;

                    let mut stream = receiver.stream_events();

                    while let Some(event_result) = stream.next().await {
                        match event_result {
                           Ok(event) => {
                            let sequence_number = match event.sequence_number() {
                                Some(number) => number,
                                None => {
                                    eprintln!(
                                        "Sequence number tidak tersedia untuk partisi {}. Event dilewati tanpa checkpoint.",
                                        partition_id
                                    );
                                    continue;
                                }
                            };

                            let Some(body) = event.event_data().body()
                                else {
                                    continue;
                                };
                            let category = get_event_property(&event, "category");
                            let sub = get_event_property(&event, "sub");
                            let tenant = get_event_property(&event, "tenant");

                            let received_at: Option<String> = event
                                .enqueued_time()
                                .map(|time| chrono::DateTime::<chrono::Utc>::from(time).to_rfc3339());
                            println!(
                            "DEBUG METADATA | category={:?} | sub={:?} | tenant={:?}",
                            category, sub, tenant
                            );

                            let telemetry_result = match (category.as_deref(), sub.as_deref()) {
    (Some("telemetry"), Some("inference")) => {
        if !matches!(tenant.as_deref(), Some("iot5" | "g01")) {
            Err("tenant tidak sesuai".to_string())
        } else {
            parse_inference(body)
                .map(|payload| Telemetry::Inference { payload })
                .map_err(|error| error.to_string())
        }
    }

    (Some("ota"), Some("status")) => {
        if !matches!(tenant.as_deref(), Some("iot5" | "g01")) {
            Err("tenant tidak sesuai".to_string())
        } else {
            parse_ota_status(body)
                .map(|payload| Telemetry::OtaStatus { payload })
                .map_err(|error| error.to_string())
        }
    }

    (Some("telemetry"), Some("health")) => {
        if !matches!(tenant.as_deref(), Some("iot5" | "g01")) {
            Err("tenant tidak sesuai".to_string())
        } else {
            parse_health(body)
                .map(|payload| Telemetry::Health { payload })
                .map_err(|error| error.to_string())
        }
    }

    (Some("state"), Some("online")) => {
        if !matches!(tenant.as_deref(), Some("iot5" | "g01")) {
            Err("tenant tidak sesuai".to_string())
        } else {
            parse_state_online(body)
                .map(|payload| Telemetry::StateOnline { payload })
                .map_err(|error| error.to_string())
        }
    }
    _ => Err(format!(
        "kategori atau subtopik tidak dikenal: category={:?}, sub={:?}",
        category, sub
    )),
};
                               
                               let telemetry = match telemetry_result {
                                 Ok(telemetry) => Some(telemetry),

                                Err(error) => {
                                    let raw_payload =
                                        String::from_utf8_lossy(body.as_ref()).to_string();

                                    let payload_json: serde_json::Value =
                                        serde_json::from_str(&raw_payload).unwrap_or_default();

                                    let device_id = payload_json
                                        .get("device_id")
                                        .and_then(|value| value.as_str())
                                        .unwrap_or("unknown");

                                    let msg_id = payload_json
                                        .get("msg_id")
                                        .and_then(|value| value.as_str());

                                    eprintln!(
                                        "Payload tidak valid | partisi={} | alasan={}",
                                        partition_id, error
                                    );

                                    let mut dlq_delay = INITIAL_RETRY_DELAY;

                                    loop {
                                        match crate::cosmos::save_dead_letter(
                                            device_id,
                                            msg_id,
                                            &error,
                                            None,
                                            &raw_payload,
                                            &partition_id,
                                            sequence_number,
                                        )
                                        .await
                                        {
                                            Ok(()) => {
                                                println!(
                                                    "Payload berhasil disimpan ke DLQ | partisi={} | sequence={}",
                                                    partition_id, sequence_number
                                                );
                                                break;
                                            }

                                            Err(dlq_error) => {
                                                eprintln!(
                                                    "Gagal menyimpan DLQ: {}. Retry dalam {:?}.",
                                                    dlq_error, dlq_delay
                                                );

                                                sleep(dlq_delay).await;
                                                dlq_delay = next_retry_delay(dlq_delay);
                                            }
                                        }
                                    }

                                    None
                                }
                            };


                            // Telemetry valid disimpan ke container sesuai jenisnya.
                            // Jika None, payload sudah berhasil disimpan ke DLQ.
                            if let Some(telemetry) = telemetry.as_ref() {
                                let mut save_delay = INITIAL_RETRY_DELAY;

                                loop {
                                    let save_result = match telemetry {
                                        Telemetry::Firmware {
                                            device_id,
                                            firmware_version,
                                        } => {
                                            crate::cosmos::save_device_firmware_status(
                                                device_id,
                                                firmware_version,
                                            )
                                            .await
                                        }
                                        Telemetry::Sensor {
                                            device_id,
                                            temperature,
                                            humidity,
                                            gas_sensors,
                                        } => {
                                            crate::cosmos::save_sensor_reading(
                                                device_id,
                                                *temperature,
                                                *humidity,
                                                *gas_sensors,
                                            )
                                            .await
                                        }

                                        Telemetry::Inference { payload } => {
                                            crate::cosmos::save_inference_reading(
                                                &payload.schema_version,
                                                &payload.device_id,
                                                &payload.msg_id,
                                                &payload.ts,
                                                payload.ts_sync,
                                                payload.uptime_ms,
                                                &payload.fw_version,
                                                &payload.mode,
                                                payload.synthetic,
                                                &payload.model_id,
                                                &payload.model_sha256,
                                                &payload.tugas,
                                                &payload.label,
                                                payload.label_idx,
                                                &payload.skor,
                                                payload.nilai,
                                                payload.nilai_satuan.as_deref(),
                                                payload.latensi_inferensi_us,
                                                &payload.sumber_cuplikan,
                                                received_at.as_deref(),
                                            )
                                            .await
                                        }
                                        Telemetry::OtaStatus { payload } => {
                                            crate::cosmos::save_ota_status(
                                                &payload.schema_version,
                                                &payload.device_id,
                                                &payload.msg_id,
                                                &payload.ts,
                                                payload.ts_sync,
                                                payload.uptime_ms,
                                                &payload.campaign_id,
                                                &payload.state,
                                                &payload.state_sebelumnya,
                                                payload.alasan.as_deref(),
                                                payload.chunk_diterima,
                                                payload.chunk_total,
                                                &payload.fw_version_berjalan,
                                                &payload.fw_version_sasaran,
                                                &payload.slot_aktif,
                                                &payload.slot_sasaran,
                                                received_at.as_deref(),
                                            )
                                            
                                            .await
                                        }
                                        Telemetry::Health { payload } => {
                                            crate::cosmos::save_health_status(
                                                &payload.schema_version,
                                                &payload.device_id,
                                                &payload.msg_id,
                                                &payload.ts,
                                                payload.ts_sync,
                                                payload.uptime_ms,
                                                &payload.fw_version,
                                                payload.heap_bebas_byte,
                                                &payload.slot_aktif,
                                                received_at.as_deref(),
                                            )
                                            .await
                                        }
                                    Telemetry::StateOnline { payload } => {
                                            crate::cosmos::save_state_online(
                                                &payload.schema_version,
                                                &payload.device_id,
                                                &payload.msg_id,
                                                &payload.ts,
                                                payload.ts_sync,
                                                payload.uptime_ms,
                                                payload.fw_version.as_deref(),
                                                payload.synthetic,
                                                &payload.status,
                                                &payload.alasan,
                                                &payload.slot_aktif,
                                                received_at.as_deref(),
                                            )
                                            .await
                                        }
                                    };

                                    match save_result {
                                        Ok(()) => {
                                            println!(
                                                "Telemetry berhasil disimpan di partisi {}",
                                                partition_id
                                            );
                                            break;
                                        }
                                        Err(error) => {
                                            eprintln!(
                                                "Gagal menyimpan telemetry: {}. Retry dalam {:?}.",
                                                error, save_delay
                                            );
                                            sleep(save_delay).await;
                                            save_delay = next_retry_delay(save_delay);
                                        }
                                    }
                                }
                            }

                            // Checkpoint dilakukan setelah telemetry atau DLQ berhasil disimpan.
                            let mut checkpoint_delay = INITIAL_RETRY_DELAY;

                            loop {
                                match crate::checkpoint::save_checkpoint(
                                    &checkpoint_client,
                                    &partition_id,
                                    sequence_number,
                                )
                                .await
                                {
                                    Ok(()) => {
                                        println!(
                                            "Checkpoint tersimpan: partisi={}, sequence_number={}",
                                            partition_id, sequence_number
                                        );
                                        break;
                                    }
                                    Err(error) => {
                                        eprintln!(
                                            "Gagal menyimpan checkpoint partisi {}: {}. Retry dalam {:?}.",
                                            partition_id, error, checkpoint_delay
                                        );
                                        sleep(checkpoint_delay).await;
                                        checkpoint_delay = next_retry_delay(checkpoint_delay);
                                    }
                                }
                            }
                        }
                            Err(error) => {
                                eprintln!(
                                    "Stream partisi {} gagal: {}",
                                    partition_id, error
                                );
                                break;
                            }
                        }
                    }

                    println!(
                        "Receiver partisi {} berhenti; mencoba koneksi ulang.",
                        partition_id
                    );

                    drop(stream);
                    drop(receiver);
                    drop(client);

                    sleep(delay).await;
                    delay = next_retry_delay(delay);
                }
            });
        }

        // Jika ada task receiver yang berhenti secara tidak terduga,
        // hentikan task lain dan bangun ulang consumer.
        if let Some(result) = tasks.join_next().await {
            match result {
                Ok(()) => {
                    eprintln!("Task receiver berakhir secara tidak terduga.");
                }
                Err(error) => {
                    eprintln!("Task receiver berhenti: {}", error);
                }
            }

            tasks.abort_all();

            while tasks.join_next().await.is_some() {}

            sleep(retry_delay).await;
            retry_delay = next_retry_delay(retry_delay);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

#[test]
fn test_parse_inference_valid() {
    let payload = br#"
    {
        "schema_version": "1.0",
        "device_id": "ESP32-001",
        "msg_id": "ESP32-001-00000001-000001",
        "ts": "2026-12-18T04:00:00Z",
        "ts_sync": true,
        "uptime_ms": 30000,
        "fw_version": "0.0.0",
        "mode": "replay",
        "synthetic": false,
        "model_id": "P1-v1",
        "model_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "tugas": "klasifikasi",
        "label": "ace-1",
        "label_idx": 6,
        "skor": [
            0.01, 0.02, 0.03, 0.04,
            0.05, 0.06, 0.70, 0.02,
            0.02, 0.02, 0.01, 0.02
        ],
        "nilai": null,
        "nilai_satuan": null,
        "latensi_inferensi_us": 86,
        "sumber_cuplikan": "replay"
    }
    "#;

    let result = parse_inference(payload);

    assert!(result.is_ok());

    let inference = result.unwrap();

    assert_eq!(inference.device_id, "ESP32-001");
    assert_eq!(inference.model_id, "P1-v1");
    assert_eq!(inference.label, "ace-1");
    assert_eq!(inference.label_idx, 6);
    assert_eq!(inference.skor.len(), 12);
    assert_eq!(inference.latensi_inferensi_us, 86);
}

    #[test]
    fn test_parse_inference_invalid_json() {
        let payload = br#"{"device_id": "#;

        let result = parse_inference(payload);

        assert!(result.is_err());
    }

    #[test]
    fn test_parse_state_online_valid() {
        let body = serde_json::json!({
            "schema_version": "1.0",
            "device_id": "ESP32-001",
            "msg_id": "ESP32-001-aabbccdd-000001",
            "ts": "2026-12-20T16:17:21Z",
            "ts_sync": true,
            "uptime_ms": 1000,
            "fw_version": "0.0.1",
            "mode": "live",
            "synthetic": false,
            "status": "online",
            "alasan": "boot",
            "slot_aktif": "A"
        })
        .to_string();

        let result = parse_state_online(body.as_bytes());
        assert!(result.is_ok());
        let payload = result.unwrap();
        assert_eq!(payload.status, "online");
        assert_eq!(payload.alasan, "boot");
    }

    #[test]
    fn test_parse_state_online_will_offline() {
        let body = serde_json::json!({
            "schema_version": "1.0",
            "device_id": "ESP32-001",
            "msg_id": "ESP32-001-aabbccdd-000002",
            "ts": "2026-12-20T16:17:21Z",
            "status": "offline",
            "alasan": "will",
            "slot_aktif": "A"
        })
        .to_string();

        let result = parse_state_online(body.as_bytes());
        assert!(result.is_ok());
        assert_eq!(result.unwrap().status, "offline");
    }

    #[test]
    fn test_parse_state_online_invalid_status() {
        let body = serde_json::json!({
            "schema_version": "1.0",
            "device_id": "ESP32-001",
            "msg_id": "ESP32-001-aabbccdd-000003",
            "ts": "2026-12-20T16:17:21Z",
            "status": "mati",
            "alasan": "will",
            "slot_aktif": "A"
        })
        .to_string();

        assert!(parse_state_online(body.as_bytes()).is_err());
    }

    #[test]
    fn test_parse_telemetry_invalid_payload() {
        let payload = br#"{"device_id": "#;

        let result = parse_telemetry(payload);

        assert!(result.is_err());
    }


        fn contract_inference_payload() -> serde_json::Value {
        serde_json::json!({
            "schema_version": "1.0",
            "device_id": "ESP32-001",
            "msg_id": "test-inference-001",
            "ts": "2026-12-18T08:00:00Z",
            "ts_sync": true,
            "uptime_ms": 10000,
            "fw_version": "1.0.0",
            "mode": "replay",
            "synthetic": true,
            "model_id": "P1-v1",
            "model_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "tugas": "klasifikasi",
            "label": "ace-1",
            "label_idx": 6,
            "skor": [
                0.1, 0.2, 0.3, 0.4,
                0.5, 0.6, 0.7, 0.8,
                0.9, 0.1, 0.2, 0.3
            ],
            "nilai": null,
            "nilai_satuan": null,
            "latensi_inferensi_us": 86,
            "sumber_cuplikan": "replay"
        })
    }

    fn contract_ota_status_payload() -> serde_json::Value {
        serde_json::json!({
            "schema_version": "1.0",
            "device_id": "ESP32-001",
            "msg_id": "ESP32-001-00965261-000001",
            "ts": "2026-12-18T08:03:49Z",
            "ts_sync": true,
            "uptime_ms": 13430,
            "campaign_id": "ota-t05-145945",
            "state": "ROLLED_BACK",
            "state_sebelumnya": "REBOOTING",
            "alasan": "boot_gagal_watchdog",
            "chunk_diterima": 0,
            "chunk_total": 0,
            "fw_version_berjalan": "0.0.1",
            "fw_version_sasaran": "0.0.2",
            "slot_aktif": "factory",
            "slot_sasaran": "A"
        })
    }

#[test]
fn test_contract_ota_status_valid() {
    let payload = contract_ota_status_payload();
    let body = serde_json::to_vec(&payload).unwrap();

    let result = parse_ota_status(&body);

    assert!(result.is_ok());

    let ota = result.unwrap();

    assert_eq!(ota.device_id, "ESP32-001");
    assert_eq!(ota.state, "ROLLED_BACK");
    assert_eq!(ota.state_sebelumnya, "REBOOTING");
    assert_eq!(ota.alasan.as_deref(), Some("boot_gagal_watchdog"));
    assert_eq!(ota.chunk_diterima, 0);
    assert_eq!(ota.chunk_total, 0);
}
    #[test]
    fn test_contract_inference_valid() {
        let payload = contract_inference_payload();
        let body = serde_json::to_vec(&payload).unwrap();

        assert!(parse_inference(&body).is_ok());
    }

    #[test]
    fn test_contract_inference_invalid_schema() {
        let mut payload = contract_inference_payload();
        payload["schema_version"] = serde_json::json!("2.0");

        let body = serde_json::to_vec(&payload).unwrap();

        assert!(parse_inference(&body).is_err());
    }

    #[test]
    fn test_contract_inference_invalid_score_count() {
        let mut payload = contract_inference_payload();
        payload["skor"] = serde_json::json!([0.5, 0.6]);

        let body = serde_json::to_vec(&payload).unwrap();

        assert!(parse_inference(&body).is_err());
    }

    #[test]
    fn test_contract_inference_invalid_label_idx() {
        let mut payload = contract_inference_payload();
        payload["label_idx"] = serde_json::json!(12);

        let body = serde_json::to_vec(&payload).unwrap();

        assert!(parse_inference(&body).is_err());
    }

    #[test]
    fn test_contract_inference_non_utc_timestamp() {
        let mut payload = contract_inference_payload();
        payload["ts"] = serde_json::json!("2026-12-18T15:00:00+07:00");

        let body = serde_json::to_vec(&payload).unwrap();

        assert!(parse_inference(&body).is_err());
    }

}

