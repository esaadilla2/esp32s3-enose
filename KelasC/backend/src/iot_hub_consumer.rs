use futures_util::StreamExt;
use std::{error::Error, sync::Arc, time::Duration};
use tokio::{task::JoinSet, time::sleep};
use azure_messaging_eventhubs::{
    ConsumerClient, OpenReceiverOptions, StartLocation, StartPosition,
};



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
}

fn parse_telemetry(
    body: &[u8],
) -> Result<Telemetry, String> {
    let value: serde_json::Value =
        serde_json::from_slice(body)
            .map_err(|error| format!("JSON tidak valid: {error}"))?;

    let object = value
        .as_object()
        .ok_or_else(|| "Payload harus berupa objek JSON".to_string())?;

    let device_id = object
        .get("device_id")
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| "device_id tidak ditemukan".to_string())?
        .to_string();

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

    // Format sensor sementara:
    // {
    //   "device_id": "ESP32-001",
    //   "temperature": 25.6,
    //   "humidity": 60.2,
    //   "gas_sensors": [1, 2, 3, 4, 5, 6, 7, 8]
    // }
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

                                

                            let telemetry = match parse_telemetry(body) {
                                Ok(telemetry) => telemetry,
                                Err(error) => {
                                    eprintln!(
                                        "Payload belum dikenali di partisi {}: {}. Event tidak di-checkpoint.",
                                        partition_id, error
                                    );
                                    continue;
                                }
                            };

                            let mut save_delay = INITIAL_RETRY_DELAY;

                            loop {
                                let save_result = match &telemetry {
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

                            // Checkpoint hanya disimpan setelah telemetry berhasil disimpan.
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
