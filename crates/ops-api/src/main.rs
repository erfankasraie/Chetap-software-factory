use std::{env, error::Error};

use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new("chetap_ops_api=info,tower_http=info")
            }),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let database_url = env::var("DATABASE_URL")?;
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect_lazy(&database_url)?;

    match sqlx::migrate!("./migrations").run(&pool).await {
        Ok(()) => tracing::info!("Ops database migrations are up to date"),
        Err(error) => {
            tracing::error!(%error, "Ops database migration failed; API will remain unready")
        }
    }

    let github_app = chetap_ops_api::GitHubAppConfig::from_env()?;
    if github_app.is_none() {
        tracing::info!("GitHub App is not configured; repository synchronization is disabled");
    }

    let port = env::var("OPS_API_PORT")
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(8080);

    let address = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&address).await?;
    tracing::info!(%address, "Chetap Ops API listening");

    let bootstrap_token = env::var("OPS_BOOTSTRAP_TOKEN")
        .ok()
        .filter(|value| !value.trim().is_empty());
    if bootstrap_token.is_none() {
        tracing::warn!(
            "OPS_BOOTSTRAP_TOKEN is not configured; initial Owner bootstrap is disabled"
        );
    }

    axum::serve(
        listener,
        chetap_ops_api::app_with_github(pool, bootstrap_token, github_app),
    )
    .await?;
    Ok(())
}
