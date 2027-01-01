#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    chetap_factory_local_service::run_from_env().await
}
