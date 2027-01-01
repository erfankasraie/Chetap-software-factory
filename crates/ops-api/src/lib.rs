use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::get};
use serde_json::{Value, json};
use tower_http::trace::TraceLayer;

pub fn app() -> Router {
    Router::new()
        .route("/healthz", get(health))
        .route("/readyz", get(readiness))
        .route("/api/v1/system", get(system_overview))
        .layer(TraceLayer::new_for_http())
}

async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "chetap-ops-api",
        "mode": "bootstrap"
    }))
}

async fn readiness() -> impl IntoResponse {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "status": "not_ready",
            "reason": "runtime_dependencies_not_configured",
            "required": ["database", "identity", "job_store"],
            "mode": "bootstrap"
        })),
    )
}

async fn system_overview() -> Json<Value> {
    Json(system_overview_payload())
}

fn system_overview_payload() -> Value {
    json!({
        "mode": "bootstrap",
        "data_source": "none",
        "integrations": {
            "github": { "configured": false },
            "cloudflare": { "configured": false },
            "host_agents": { "registered": 0 },
            "job_runners": { "registered": 0 }
        },
        "capabilities": {
            "repository_sync": false,
            "ci_execution": false,
            "preview_provisioning": false,
            "release_promotion": false,
            "rollback": false,
            "host_mutations": false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::system_overview_payload;

    #[test]
    fn bootstrap_never_claims_integrations_are_connected() {
        let payload = system_overview_payload();

        assert_eq!(payload["mode"], "bootstrap");
        assert_eq!(payload["data_source"], "none");
        assert_eq!(payload["integrations"]["github"]["configured"], false);
        assert_eq!(payload["integrations"]["cloudflare"]["configured"], false);
        assert_eq!(payload["integrations"]["host_agents"]["registered"], 0);
    }

    #[test]
    fn privileged_capabilities_start_disabled() {
        let payload = system_overview_payload();

        assert_eq!(payload["capabilities"]["ci_execution"], false);
        assert_eq!(payload["capabilities"]["preview_provisioning"], false);
        assert_eq!(payload["capabilities"]["release_promotion"], false);
        assert_eq!(payload["capabilities"]["rollback"], false);
        assert_eq!(payload["capabilities"]["host_mutations"], false);
    }
}
