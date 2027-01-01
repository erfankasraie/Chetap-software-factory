use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgPool, types::Json as SqlJson};

use crate::{AppState, auth, github};

async fn record_sync_failure(
    pool: &PgPool,
    actor_id: &str,
    reason_code: &str,
) -> Result<(), sqlx::Error> {
    let mut transaction = pool.begin().await?;
    sqlx::query(
        "UPDATE ops_integration_sync_state
         SET last_error_code = $1
         WHERE provider = 'github'",
    )
    .bind(reason_code)
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "INSERT INTO ops_audit_events
            (actor_type, actor_id, action, target_type, target_id, outcome, metadata)
         VALUES ('user', $1, 'github.repositories.sync', 'integration', 'github', 'failure',
                 jsonb_build_object('reason_code', $2))",
    )
    .bind(actor_id)
    .bind(reason_code)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await
}

fn parse_github_timestamp(value: Option<&str>) -> Result<Option<DateTime<Utc>>, ()> {
    value
        .map(|value| {
            DateTime::parse_from_rfc3339(value)
                .map(|timestamp| timestamp.with_timezone(&Utc))
                .map_err(|_| ())
        })
        .transpose()
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/repositories", get(list_repositories))
        .route("/api/v1/integrations/github", get(github_status))
        .route(
            "/api/v1/integrations/github/sync",
            post(sync_github_repositories),
        )
}

#[derive(Deserialize)]
struct RepositoryQuery {
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn list_repositories(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<RepositoryQuery>,
) -> auth::ApiResult<Json<Value>> {
    let _viewer = auth::authenticate(&headers, &state.pool).await?;
    let limit = query.limit.unwrap_or(100).clamp(1, 100);
    let offset = query.offset.unwrap_or(0).clamp(0, 4_900);

    let repositories = sqlx::query_scalar::<_, SqlJson<Value>>(
        "SELECT COALESCE(json_agg(json_build_object(
            'id', repository.id,
            'provider_id', repository.provider_id,
            'full_name', repository.full_name,
            'default_branch', repository.default_branch,
            'visibility', repository.visibility,
            'archived', repository.archived,
            'is_private', repository.is_private,
            'is_fork', repository.is_fork,
            'html_url', repository.html_url,
            'clone_url', repository.clone_url,
            'pushed_at', repository.pushed_at,
            'provider_updated_at', repository.provider_updated_at,
            'synced_at', repository.synced_at
        ) ORDER BY repository.full_name), '[]'::json)
        FROM (
            SELECT *
            FROM ops_repositories
            WHERE provider = 'github' AND available = true
            ORDER BY full_name
            LIMIT $1 OFFSET $2
        ) repository",
    )
    .bind(limit)
    .bind(offset)
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "repository_inventory_unavailable",
            "Could not read the repository inventory.",
        )
    })?;

    let total = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*)
         FROM ops_repositories
         WHERE provider = 'github' AND available = true",
    )
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "repository_inventory_unavailable",
            "Could not count the repository inventory.",
        )
    })?;

    Ok(Json(json!({
        "repositories": repositories.0,
        "total": total,
        "limit": limit,
        "offset": offset
    })))
}

async fn github_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> auth::ApiResult<Json<Value>> {
    let _viewer = auth::authenticate(&headers, &state.pool).await?;
    let status = sqlx::query_as::<_, (Option<String>, Option<String>, Option<String>, i32)>(
        "SELECT last_attempt_at::text, last_success_at::text, last_error_code, repositories_seen
         FROM ops_integration_sync_state
         WHERE provider = 'github'",
    )
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "integration_status_unavailable",
            "Could not read GitHub integration status.",
        )
    })?;

    let (last_attempt_at, last_success_at, last_error_code, repositories_seen) =
        status.unwrap_or((None, None, None, 0));
    let repository_count = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*)
         FROM ops_repositories
         WHERE provider = 'github' AND available = true",
    )
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "repository_inventory_unavailable",
            "Could not count the repository inventory.",
        )
    })?;

    Ok(Json(json!({
        "configured": state.github_app.is_some(),
        "repository_count": repository_count,
        "repositories_seen": repositories_seen,
        "last_attempt_at": last_attempt_at,
        "last_success_at": last_success_at,
        "last_error_code": last_error_code,
        "required_permissions": ["metadata:read", "contents:read"]
    })))
}

async fn sync_github_repositories(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> auth::ApiResult<Json<Value>> {
    let actor = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&actor, &["owner", "admin", "operator"])?;

    let Some(config) = state.github_app.as_ref() else {
        return Err(auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "github_not_configured",
            "GitHub App integration is not configured.",
        ));
    };

    let sync_reserved = sqlx::query_scalar::<_, String>(
        "UPDATE ops_integration_sync_state
         SET last_attempt_at = now(), last_error_code = NULL
         WHERE provider = 'github'
           AND (
               last_attempt_at IS NULL
               OR last_attempt_at <= now() - interval '5 minutes'
           )
         RETURNING provider",
    )
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "integration_status_unavailable",
            "Could not reserve a GitHub synchronization attempt.",
        )
    })?;

    if sync_reserved.is_none() {
        return Err(auth::error(
            StatusCode::TOO_MANY_REQUESTS,
            "github_sync_rate_limited",
            "A GitHub inventory synchronization was attempted recently. Try again after five minutes.",
        ));
    }

    let repositories = match github::fetch_installation_repositories(config).await {
        Ok(repositories) => repositories,
        Err(_) => {
            let actor_id = actor.user_id.to_string();
            record_sync_failure(&state.pool, &actor_id, "provider_unavailable")
                .await
                .map_err(|_| {
                    auth::error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "audit_write_failed",
                        "Could not record the failed GitHub synchronization attempt.",
                    )
                })?;

            return Err(auth::error(
                StatusCode::BAD_GATEWAY,
                "github_inventory_unavailable",
                "GitHub repository inventory could not be retrieved. No inventory changes were applied.",
            ));
        }
    };

    let parsed_timestamps: Result<Vec<_>, ()> = repositories
        .iter()
        .map(|repository| {
            let pushed_at = parse_github_timestamp(repository.pushed_at.as_deref())?;
            let provider_updated_at = parse_github_timestamp(repository.updated_at.as_deref())?;
            Ok((pushed_at, provider_updated_at))
        })
        .collect();

    let parsed_timestamps = match parsed_timestamps {
        Ok(timestamps) => timestamps,
        Err(_) => {
            let actor_id = actor.user_id.to_string();
            record_sync_failure(&state.pool, &actor_id, "invalid_provider_metadata")
                .await
                .map_err(|_| {
                    auth::error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "audit_write_failed",
                        "Could not record invalid GitHub repository metadata.",
                    )
                })?;
            return Err(auth::error(
                StatusCode::BAD_GATEWAY,
                "github_invalid_metadata",
                "GitHub returned an invalid repository timestamp; no inventory changes were applied.",
            ));
        }
    };

    let mut transaction = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The repository inventory database is unavailable.",
        )
    })?;
    let mut provider_ids = Vec::with_capacity(repositories.len());

    for (repository, (pushed_at, provider_updated_at)) in repositories.iter().zip(parsed_timestamps)
    {
        let provider_id = repository.id.to_string();
        provider_ids.push(provider_id.clone());
        let visibility = match repository.visibility.as_deref() {
            Some("public" | "private" | "internal") => {
                repository.visibility.as_deref().unwrap_or("unknown")
            }
            _ if repository.private => "private",
            _ => "public",
        };
        let default_branch = repository.default_branch.as_deref().unwrap_or("—");
        let html_url = repository
            .html_url
            .as_deref()
            .filter(|value| value.starts_with("https://github.com/") && !value.contains('@'));
        let clone_url = repository
            .clone_url
            .as_deref()
            .filter(|value| value.starts_with("https://github.com/") && !value.contains('@'));

        sqlx::query(
            "INSERT INTO ops_repositories (
                provider, provider_id, full_name, default_branch, visibility, archived,
                synced_at, is_private, is_fork, html_url, clone_url, pushed_at,
                provider_updated_at, available
             ) VALUES (
                'github', $1, $2, $3, $4, $5, now(), $6, $7, $8, $9,
                $10, $11, true
             )
             ON CONFLICT (provider, provider_id) DO UPDATE SET
                full_name = EXCLUDED.full_name,
                default_branch = EXCLUDED.default_branch,
                visibility = EXCLUDED.visibility,
                archived = EXCLUDED.archived,
                synced_at = now(),
                is_private = EXCLUDED.is_private,
                is_fork = EXCLUDED.is_fork,
                html_url = EXCLUDED.html_url,
                clone_url = EXCLUDED.clone_url,
                pushed_at = EXCLUDED.pushed_at,
                provider_updated_at = EXCLUDED.provider_updated_at,
                available = true,
                updated_at = now()",
        )
        .bind(&provider_id)
        .bind(&repository.full_name)
        .bind(default_branch)
        .bind(visibility)
        .bind(repository.archived)
        .bind(repository.private)
        .bind(repository.fork)
        .bind(html_url)
        .bind(clone_url)
        .bind(pushed_at)
        .bind(provider_updated_at)
        .execute(&mut *transaction)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "repository_persistence_failed",
                "The repository inventory could not be saved; the previous inventory was preserved.",
            )
        })?;
    }

    sqlx::query(
        "UPDATE ops_repositories
         SET available = false, updated_at = now()
         WHERE provider = 'github' AND NOT (provider_id = ANY($1))",
    )
    .bind(&provider_ids)
    .execute(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "repository_persistence_failed",
            "The repository inventory could not be reconciled; the previous inventory was preserved.",
        )
    })?;

    let repository_count = i32::try_from(repositories.len()).unwrap_or(i32::MAX);
    sqlx::query(
        "UPDATE ops_integration_sync_state
         SET last_attempt_at = now(), last_success_at = now(),
             last_error_code = NULL, repositories_seen = $1
         WHERE provider = 'github'",
    )
    .bind(repository_count)
    .execute(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "integration_state_update_failed",
            "Could not update GitHub integration status.",
        )
    })?;

    sqlx::query(
        "INSERT INTO ops_audit_events
            (actor_type, actor_id, action, target_type, target_id, outcome, metadata)
         VALUES ('user', $1, 'github.repositories.sync', 'integration', 'github', 'success',
                 jsonb_build_object('repository_count', $2))",
    )
    .bind(actor.user_id.to_string())
    .bind(repository_count)
    .execute(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_write_failed",
            "Could not record the GitHub synchronization event.",
        )
    })?;

    transaction.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "repository_commit_failed",
            "Could not commit the GitHub repository inventory.",
        )
    })?;

    Ok(Json(json!({
        "status": "synchronized",
        "repositories_synced": repository_count
    })))
}

#[cfg(test)]
mod tests {
    use super::parse_github_timestamp;

    #[test]
    fn provider_timestamps_are_parsed_as_utc() {
        let timestamp = parse_github_timestamp(Some("2027-01-01T08:30:00+03:00"))
            .expect("valid GitHub timestamp should parse")
            .expect("timestamp should be present");
        assert_eq!(timestamp.to_rfc3339(), "2027-01-01T05:30:00+00:00");
    }

    #[test]
    fn absent_or_invalid_provider_timestamps_are_distinguished() {
        assert_eq!(
            parse_github_timestamp(None).expect("missing value is allowed"),
            None
        );
        assert!(parse_github_timestamp(Some("not-a-timestamp")).is_err());
    }
}
