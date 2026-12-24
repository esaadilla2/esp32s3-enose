mod api;
mod checkpoint;
mod cosmos;
mod iot_hub_consumer;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderValue, Method, header},
    routing::{get, post},
};
use rustls::crypto::ring;
use tower_http::cors::{AllowOrigin, CorsLayer};

#[tokio::main]
async fn main() {
    ring::default_provider()
        .install_default()
        .expect("Gagal memasang Rustls CryptoProvider");

    dotenvy::dotenv().ok();

    // 2. Azure IoT Hub Consumer
    tokio::spawn(async {
        if let Err(error) = iot_hub_consumer::run_consumer().await {
            eprintln!("Azure IoT Hub Consumer gagal: {}", error);
        }
    });

    // 3. CORS
    // Atur DASHBOARD_ORIGIN saat deployment, misalnya:
    // https://dashboard-kamu.example.com
    let origins: Vec<HeaderValue> = match std::env::var("DASHBOARD_ORIGIN") {
        Ok(value) => value
            .split(',')
            .filter_map(|origin| {
                let origin = origin.trim();

                if origin.is_empty() {
                    return None;
                }

                match origin.parse::<HeaderValue>() {
                    Ok(value) => Some(value),
                    Err(error) => {
                        eprintln!("Origin CORS tidak valid: {} ({})", origin, error);
                        None
                    }
                }
            })
            .collect(),

        Err(_) if cfg!(debug_assertions) => vec![
            "http://localhost:5173".parse().unwrap(),
            "http://localhost:5174".parse().unwrap(),
        ],

        Err(_) => {
            panic!("DASHBOARD_ORIGIN wajib diatur untuk deployment production");
        }
    };

    if origins.is_empty() {
        panic!("DASHBOARD_ORIGIN tidak berisi origin yang valid");
    }

    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([
            header::CONTENT_TYPE,
            header::HeaderName::from_static("x-upload-token"),
        ]);

    // 4. API Routes
    let app = Router::new()
        .route("/reports", get(api::get_reports))
        .route(
            "/reports/latex",
            get(api::get_latex_report_info).post(api::upload_latex_report),
        )
        .route("/reports/latex/latest.pdf", get(api::download_latex_report))
        .route("/ota/ping", axum::routing::post(api::ota_ping))
        .route("/ota/start", axum::routing::post(api::ota_start))
        .route("/ota/run-status", axum::routing::get(api::ota_run_status))
        .route("/stats", get(api::get_stats))
        .route("/stats/latency", get(api::get_latency_stats))
        .route("/stats/inference-distribution", get(api::get_inference_distribution))
        .route("/stats/ingestion-health", get(api::get_ingestion_health))
        .route("/stats/ota-campaigns", get(api::get_ota_campaign_stats))
        .route("/stats/device-availability", get(api::get_device_availability))
        .route("/firmware/upload", post(api::upload_firmware))
        .route(
            "/ota/firmware/{device_id}/{version}",
            get(api::download_firmware),
        )
        .route("/ota/check/{device_id}/{version}", get(api::check_firmware))
        .route(
            "/devices/{device_id}/firmware-version",
            get(api::get_device_firmware_version),
        );

    let app = app
        .layer(cors)
        .layer(DefaultBodyLimit::max(6 * 1024 * 1024));
    // 5. Port hosting
    let port: u16 = std::env::var("PORT")
        .unwrap_or_else(|_| "3000".to_string())
        .parse()
        .expect("PORT harus berupa angka port yang valid");

    let address = format!("0.0.0.0:{}", port);

    let listener = tokio::net::TcpListener::bind(&address)
        .await
        .unwrap_or_else(|error| panic!("Gagal menjalankan server di {}: {}", address, error));

    println!("API berjalan di {}", address);

    // 6. Jalankan API
    axum::serve(listener, app).await.expect("Server berhenti");
}
