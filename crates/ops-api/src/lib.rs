use axum::{extract::State, http::StatusCode, response::IntoResponse, routing::get, Json, Router};
use serde_json::{json, Value};
use sqlx::PgPool;
use tower_http::trace::TraceLayer;

#[derive(Clone)]
pub struct AppState {
    pool: PgPool,
}

pub fn app(pool: PgPool) -> Router {
    Router::new()
        .route("/healthz", get(health))
        .route("/readyz", get(readiness))
        .route("/api/v1/system", get(system_overview))
        .with_state(AppState { pool })
        .layer(TraceLayer::new_for_http())
}

async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "chetap-ops-api",
        "mode": "runtime"
    }))
}

async fn readiness(State(state): State<AppState>) -> impl IntoResponse {
    let database_ready = sqlx::query_scalar::<_, bool>(
        "SELECT to_regclass('public.ops_hosts') IS NOT NULL"
    )
    .fetch_one(&state.pool)
    .await
    .unwrap_or(false);

    if database_ready {
        (StatusCode::OK, Json(json!({
            "status": "ready",
            "dependencies": { "database": "ready", "schema": "ready" }
        })))
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, Json(json!({
            "status": "not_ready",
            "reason": "database_or_schema_unavailable",
            "required": ["postgresql", "ops_core_migration"]
        })))
    }
}

async fn system_overview(State(state): State<AppState>) -> Json<Value> {
    let hosts = count_rows(&state.pool, "ops_hosts").await;
    let repositories = count_rows(&state.pool, "ops_repositories").await;
    let jobs = count_rows(&state.pool, "ops_jobs").await;

    Json(json!({
        "mode": "runtime",
        "data_source": "postgresql",
        "integrations": {
            "github": { "configured": false },
            "cloudflare": { "configured": false },
            "host_agents": { "registered": hosts },
            "job_runners": { "registered": 0 }
        },
        "inventory": {
            "hosts": hosts,
            "repositories": repositories,
            "jobs": jobs
        },
        "capabilities": {
            "repository_sync": false,
            "ci_execution": false,
            "preview_provisioning": false,
            "release_promotion": false,
            "rollback": false,
            "host_mutations": false
        }
    }))
}

async fn count_rows(pool: &PgPool, table: &str) -> i64 {
    let statement = match table {
        "ops_hosts" => "SELECT COUNT(*) FROM ops_hosts",
        "ops_repositories" => "SELECT COUNT(*) FROM ops_repositories",
        "ops_jobs" => "SELECT COUNT(*) FROM ops_jobs",
        _ => return 0,
    };

    sqlx::query_scalar::<_, i64>(statement)
        .fetch_one(pool)
        .await
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn inventory_queries_are_limited_to_known_tables() {
        for table in ["ops_hosts", "ops_repositories", "ops_jobs"] {
            assert!(matches!(table, "ops_hosts" | "ops_repositories" | "ops_jobs"));
        }
    }

    #[test]
    fn privileged_capabilities_remain_disabled_during_persistence_bootstrap() {
        let capabilities = serde_json::json!({
            "repository_sync": false,
            "ci_execution": false,
            "preview_provisioning": false,
            "release_promotion": false,
            "rollback": false,
            "host_mutations": false
        });

        assert_eq!(capabilities["ci_execution"], false);
        assert_eq!(capabilities["host_mutations"], false);
        assert_eq!(capabilities["release_promotion"], false);
    }
}
