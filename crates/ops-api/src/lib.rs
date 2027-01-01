mod agents;
mod auth;
mod component_api;
mod components;
mod deployer;
mod github;
mod jobs;
mod releases;
mod repositories;
mod repository_manifests;
mod runners;

pub use github::GitHubAppConfig;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgPool, types::Json as SqlJson};
use tower_http::{set_header::SetResponseHeaderLayer, trace::TraceLayer};

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) pool: PgPool,
    pub(crate) bootstrap_token: Option<String>,
    pub(crate) github_app: Option<GitHubAppConfig>,
}

pub fn app(pool: PgPool, bootstrap_token: Option<String>) -> Router {
    app_with_github(pool, bootstrap_token, None)
}

pub fn app_with_github(
    pool: PgPool,
    bootstrap_token: Option<String>,
    github_app: Option<GitHubAppConfig>,
) -> Router {
    Router::new()
        .route("/healthz", get(health))
        .route("/readyz", get(readiness))
        .route("/api/v1/system", get(system_overview))
        .route("/api/v1/audit", get(list_audit_events))
        .merge(auth::routes())
        .merge(agents::routes())
        .merge(repositories::routes())
        .merge(repository_manifests::routes())
        .merge(component_api::routes())
        .merge(jobs::routes())
        .merge(runners::routes())
        .merge(releases::routes())
        .with_state(AppState {
            pool,
            bootstrap_token,
            github_app,
        })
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
            WHERE version = 9 AND success = true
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
                "required": ["postgresql", "ops_core_migrations", "auth_security_github_component_catalog_release_control_and_repository_manifest_migrations"]
            })),
        )
    }
}

async fn system_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> auth::ApiResult<Json<Value>> {
    let _viewer = auth::authenticate(&headers, &state.pool).await?;
    let deployer_available = deployer::is_available().await;
    let artifact_registration_enabled = deployer_available
        && std::env::var("OPS_ARTIFACT_ATTESTATION_SECRET").is_ok_and(|secret| secret.len() >= 32);
    let hosts = count_rows(&state.pool, "ops_hosts").await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "inventory_unavailable",
            "Could not read host inventory.",
        )
    })?;
    let agents = count_rows(&state.pool, "ops_agents").await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "inventory_unavailable",
            "Could not read Agent inventory.",
        )
    })?;
    let repositories = count_rows(&state.pool, "ops_repositories")
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "inventory_unavailable",
                "Could not read repository inventory.",
            )
        })?;
    let components = count_rows(&state.pool, "ops_components")
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "inventory_unavailable",
                "Could not read component inventory.",
            )
        })?;
    let jobs = count_rows(&state.pool, "ops_jobs").await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "inventory_unavailable",
            "Could not read job inventory.",
        )
    })?;
    let runners = count_rows(&state.pool, "ops_runners").await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "inventory_unavailable",
            "Could not read Runner inventory.",
        )
    })?;

    Ok(Json(json!({
        "mode": "runtime",
        "data_source": "postgresql",
        "integrations": {
            "github": { "configured": state.github_app.is_some() },
            "cloudflare": { "configured": false },
            "host_agents": { "registered": agents },
            "job_runners": { "registered": runners }
        },
        "inventory": {
            "hosts": hosts,
            "agents": agents,
            "repositories": repositories,
            "components": components,
            "jobs": jobs,
            "runners": runners
        },
        "capabilities": {
            "repository_sync": state.github_app.is_some(),
            "repository_manifest_discovery": state.github_app.is_some(),
            "ci_execution": false,
            "preview_provisioning": false,
            "release_artifact_registration": artifact_registration_enabled,
            "release_promotion": deployer_available,
            "rollback": deployer_available,
            "host_mutations": false
        }
    })))
}

#[derive(Deserialize)]
struct AuditQuery {
    limit: Option<i64>,
}

async fn list_audit_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuditQuery>,
) -> auth::ApiResult<Json<Value>> {
    let viewer = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&viewer, &["owner", "admin", "operator"])?;
    let limit = query.limit.unwrap_or(20).clamp(1, 50);

    let events = sqlx::query_scalar::<_, SqlJson<Value>>(
        "SELECT COALESCE(
            json_agg(json_build_object(
                'id', event.id,
                'actor_type', event.actor_type,
                'action', event.action,
                'target_type', event.target_type,
                'target_id', CASE WHEN event.target_type = 'host' THEN event.target_id ELSE NULL END,
                'outcome', event.outcome,
                'occurred_at', event.occurred_at
            ) ORDER BY event.id DESC),
            '[]'::json
        )
        FROM (
            SELECT id, actor_type, action, target_type, target_id, outcome, occurred_at
            FROM ops_audit_events
            ORDER BY id DESC
            LIMIT $1
        ) event",
    )
    .bind(limit)
    .fetch_one(&state.pool)
    .await
    .map_err(|_| auth::error(StatusCode::SERVICE_UNAVAILABLE, "audit_unavailable", "Could not read the operational audit log."))?;

    Ok(Json(json!({ "events": events.0 })))
}

fn inventory_count_statement(table: &str) -> Option<&'static str> {
    match table {
        "ops_hosts" => Some("SELECT COUNT(*) FROM ops_hosts"),
        "ops_agents" => Some("SELECT COUNT(*) FROM ops_agents WHERE status = 'active'"),
        "ops_repositories" => Some("SELECT COUNT(*) FROM ops_repositories WHERE available = true"),
        "ops_components" => Some(
            "SELECT COUNT(*) FROM ops_components WHERE catalog_managed = true AND enabled = true",
        ),
        "ops_jobs" => Some("SELECT COUNT(*) FROM ops_jobs"),
        "ops_runners" => Some("SELECT COUNT(*) FROM ops_runners WHERE status = 'active'"),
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
            inventory_count_statement("ops_components"),
            Some(
                "SELECT COUNT(*) FROM ops_components WHERE catalog_managed = true AND enabled = true"
            )
        );
        assert_eq!(
            inventory_count_statement("ops_repositories"),
            Some("SELECT COUNT(*) FROM ops_repositories WHERE available = true")
        );
        assert_eq!(
            inventory_count_statement("ops_jobs"),
            Some("SELECT COUNT(*) FROM ops_jobs")
        );
        assert_eq!(
            inventory_count_statement("ops_runners"),
            Some("SELECT COUNT(*) FROM ops_runners WHERE status = 'active'")
        );
        assert_eq!(
            inventory_count_statement("ops_users; DROP TABLE ops_hosts"),
            None
        );
    }
}
