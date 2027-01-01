mod agents;
mod auth;

use axum::{
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use sqlx::PgPool;
use tower_http::{set_header::SetResponseHeaderLayer, trace::TraceLayer};

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) pool: PgPool,
    pub(crate) bootstrap_token: Option<String>,
}

pub fn app(pool: PgPool, bootstrap_token: Option<String>) -> Router {
    Router::new()
        .route("/healthz", get(health))
        .route("/readyz", get(readiness))
        .route("/api/v1/system", get(system_overview))
        .merge(auth::routes())
        .merge(agents::routes())
        .with_state(AppState { pool, bootstrap_token })
        .layer(DefaultBodyLimit::max(65_536))
        .layer(SetResponseHeaderLayer::if_not_present(
            axum::http::header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-store"),
        ))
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
        "SELECT EXISTS(
            SELECT 1 FROM _sqlx_migrations
            WHERE version = 3 AND success = true
        )",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap_or(false);

    if database_ready {
        (
            StatusCode::OK,
            Json(json!({
                "status": "ready",
                "dependencies": { "database": "ready", "schema": "ready" }
            })),
        )
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "not_ready",
                "reason": "database_or_schema_unavailable",
                "required": ["postgresql", "ops_core_migrations", "auth_security_migrations"]
            })),
        )
    }
}

async fn system_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> auth::ApiResult<Json<Value>> {
    let _viewer = auth::authenticate(&headers, &state.pool).await?;
    let hosts = count_rows(&state.pool, "ops_hosts")
        .await
        .map_err(|_| auth::error(StatusCode::SERVICE_UNAVAILABLE, "inventory_unavailable", "Could not read host inventory."))?;
    let agents = count_rows(&state.pool, "ops_agents")
        .await
        .map_err(|_| auth::error(StatusCode::SERVICE_UNAVAILABLE, "inventory_unavailable", "Could not read Agent inventory."))?;
    let repositories = count_rows(&state.pool, "ops_repositories")
        .await
        .map_err(|_| auth::error(StatusCode::SERVICE_UNAVAILABLE, "inventory_unavailable", "Could not read repository inventory."))?;
    let jobs = count_rows(&state.pool, "ops_jobs")
        .await
        .map_err(|_| auth::error(StatusCode::SERVICE_UNAVAILABLE, "inventory_unavailable", "Could not read job inventory."))?;

    Ok(Json(json!({
        "mode": "runtime",
        "data_source": "postgresql",
        "integrations": {
            "github": { "configured": false },
            "cloudflare": { "configured": false },
            "host_agents": { "registered": agents },
            "job_runners": { "registered": 0 }
        },
        "inventory": {
            "hosts": hosts,
            "agents": agents,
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
    })))
}

fn inventory_count_statement(table: &str) -> Option<&'static str> {
    match table {
        "ops_hosts" => Some("SELECT COUNT(*) FROM ops_hosts"),
        "ops_agents" => Some("SELECT COUNT(*) FROM ops_agents WHERE status = 'active'"),
        "ops_repositories" => Some("SELECT COUNT(*) FROM ops_repositories"),
        "ops_jobs" => Some("SELECT COUNT(*) FROM ops_jobs"),
        _ => None,
    }
}

async fn count_rows(pool: &PgPool, table: &str) -> Result<i64, sqlx::Error> {
    let Some(statement) = inventory_count_statement(table) else {
        return Ok(0);
    };

    sqlx::query_scalar::<_, i64>(statement)
        .fetch_one(pool)
        .await
}

#[cfg(test)]
mod tests {
    use super::inventory_count_statement;

    #[test]
    fn inventory_queries_are_limited_to_known_tables() {
        assert_eq!(
            inventory_count_statement("ops_hosts"),
            Some("SELECT COUNT(*) FROM ops_hosts")
        );
        assert_eq!(
            inventory_count_statement("ops_agents"),
            Some("SELECT COUNT(*) FROM ops_agents WHERE status = 'active'")
        );
        assert_eq!(
            inventory_count_statement("ops_repositories"),
            Some("SELECT COUNT(*) FROM ops_repositories")
        );
        assert_eq!(
            inventory_count_statement("ops_jobs"),
            Some("SELECT COUNT(*) FROM ops_jobs")
        );
        assert_eq!(inventory_count_statement("ops_users; DROP TABLE ops_hosts"), None);
    }
}
