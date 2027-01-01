use std::{env, error::Error};

use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
            tracing_subscriber::EnvFilter::new("chetap_ops_api=info,tower_http=info")
        }))
        .with(tracing_subscriber::fmt::layer())
        .init();

    let port = env::var("OPS_API_PORT")
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(8080);

    let address = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&address).await?;
    tracing::info!(%address, "Chetap Ops API listening");

    axum::serve(listener, chetap_ops_api::app()).await?;
    Ok(())
}
