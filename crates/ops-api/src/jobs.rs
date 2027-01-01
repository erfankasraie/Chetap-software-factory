use std::collections::HashSet;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::types::Json as SqlJson;
use uuid::Uuid;

use crate::{
    AppState,
    auth::{self, AuthContext},
    components,
};

const DEFAULT_MAX_ATTEMPTS: i16 = 3;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateJobRequest {
    repository_full_name: String,
    commit_sha: String,
    changed_paths: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct JobListQuery {
    limit: Option<i64>,
    offset: Option<i64>,
    status: Option<String>,
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/jobs", get(list_jobs).post(create_job))
        .route("/api/v1/jobs/{job_id}", get(get_job))
        .route("/api/v1/jobs/{job_id}/cancel", post(cancel_job))
        .route("/api/v1/jobs/{job_id}/retry", post(retry_job))
}

fn is_job_operator(context: &AuthContext) -> bool {
    context
        .roles
        .iter()
        .any(|role| matches!(role.as_str(), "owner" | "admin" | "operator"))
}

fn valid_commit_sha(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_idempotency_key(value: &str) -> bool {
    (16..=128).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
}

fn valid_job_status(value: &str) -> bool {
    matches!(
        value,
        "queued" | "scheduled" | "running" | "succeeded" | "failed" | "cancelled" | "expired"
    )
}

fn parse_job_id(value: &str) -> auth::ApiResult<Uuid> {
    Uuid::parse_str(value).map_err(|_| {
        auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_job_id",
            "The job identifier is invalid.",
        )
    })
}

async fn current_manifest(pool: &sqlx::PgPool) -> auth::ApiResult<components::ComponentManifest> {
    let manifest = components::builtin_manifest().map_err(|_| {
        auth::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "component_manifest_invalid",
            "The built-in component manifest failed validation.",
        )
    })?;
    let persisted = sqlx::query_as::<_, (String, String)>(
        "SELECT manifest_version, manifest_sha256 FROM ops_component_catalog_state WHERE id = 1",
    )
    .fetch_optional(pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "component_catalog_unavailable",
            "Could not verify the synchronized component catalog.",
        )
    })?;
    let digest = components::builtin_manifest_digest();
    let matches = persisted.as_ref().is_some_and(|(version, stored_digest)| {
        version == &manifest.manifest_version && stored_digest == &digest
    });
    if !matches {
        return Err(auth::error(
            StatusCode::CONFLICT,
            "component_catalog_not_synced",
            "Synchronize the current component catalog before requesting a validation job.",
        ));
    }
    Ok(manifest)
}

async fn create_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateJobRequest>,
) -> auth::ApiResult<(StatusCode, Json<Value>)> {
    let actor = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&actor, &["owner", "admin", "operator", "developer"])?;

    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| valid_idempotency_key(value))
        .ok_or_else(|| {
            auth::error(
                StatusCode::BAD_REQUEST,
                "idempotency_key_required",
                "A valid Idempotency-Key header is required.",
            )
        })?;

    let repository_full_name = input.repository_full_name.trim().to_owned();
    let commit_sha = input.commit_sha.trim().to_ascii_lowercase();
    if repository_full_name.is_empty()
        || repository_full_name.len() > 255
        || repository_full_name.matches('/').count() != 1
        || !valid_commit_sha(&commit_sha)
        || input.changed_paths.is_empty()
        || input.changed_paths.len() > 500
        || input.changed_paths.iter().any(|path| path.len() > 1_024)
    {
        return Err(auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_job_request",
            "A repository, complete commit SHA, and 1–500 changed paths are required.",
        ));
    }

    let mut changed_paths = Vec::with_capacity(input.changed_paths.len());
    let mut seen = HashSet::new();
    for raw_path in &input.changed_paths {
        let path = raw_path.trim();
        if !path.is_empty() && seen.insert(path.to_owned()) {
            changed_paths.push(path.to_owned());
        }
    }
    if changed_paths.is_empty() {
        return Err(auth::error(
            StatusCode::BAD_REQUEST,
            "empty_changed_paths",
            "At least one non-empty changed path is required.",
        ));
    }

    let manifest = current_manifest(&state.pool).await?;
    let impact = components::calculate_impact(&manifest, &repository_full_name, &changed_paths)
        .map_err(|_| {
            auth::error(
                StatusCode::BAD_REQUEST,
                "invalid_job_impact",
                "The changed paths could not be mapped to the synchronized component catalog.",
            )
        })?;

    let repository = sqlx::query_as::<_, (Uuid, bool, bool)>(
        "SELECT id, archived, available
         FROM ops_repositories
         WHERE provider = 'github' AND lower(full_name) = lower($1)",
    )
    .bind(&repository_full_name)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "repository_inventory_unavailable",
            "Could not verify the repository inventory.",
        )
    })?
    .ok_or_else(|| {
        auth::error(
            StatusCode::NOT_FOUND,
            "repository_not_registered",
            "The repository must be present in the synchronized Ops inventory.",
        )
    })?;

    if repository.1 {
        return Err(auth::error(
            StatusCode::CONFLICT,
            "repository_archived",
            "Validation jobs cannot be requested for an archived repository.",
        ));
    }

    // SHA syntax and pinning are enforced here. Provider-level commit verification
    // remains pending because the current GitHub App has Metadata-only permission.
    let mut fingerprint_paths = changed_paths.clone();
    fingerprint_paths.sort();
    let manifest_digest = components::builtin_manifest_digest();
    let fingerprint = serde_json::to_string(&json!({
        "repository": repository_full_name.to_ascii_lowercase(),
        "commit_sha": commit_sha,
        "changed_paths": fingerprint_paths,
        "manifest_version": manifest.manifest_version,
        "manifest_sha256": manifest_digest
    }))
    .map_err(|_| {
        auth::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "job_fingerprint_failed",
            "Could not fingerprint the validation request.",
        )
    })?;
    let request_fingerprint = auth::digest(&fingerprint);

    let affected = impact
        .affected_components
        .iter()
        .map(|item| item.key.clone())
        .collect::<Vec<_>>();
    let prerequisites = impact
        .required_components
        .iter()
        .map(|item| item.key.clone())
        .collect::<Vec<_>>();
    let profile = impact.recommended_profile.clone();
    let payload = json!({
        "schema_version": 1,
        "manifest_version": manifest.manifest_version,
        "manifest_sha256": manifest_digest,
        "changed_paths": changed_paths,
        "matched_components": impact.matched_components,
        "affected_component_keys": affected,
        "required_component_keys": prerequisites,
        "manual_gates": impact.manual_gates,
        "requires_full_validation": impact.requires_full_validation,
        "repository_metadata_available": repository.2,
        "provider_commit_verification": "pending",
        "execution_enabled": false
    });

    let mut tx = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The durable job database is unavailable.",
        )
    })?;

    let inserted = sqlx::query_as::<_, (Uuid, String, String)>(
        "INSERT INTO ops_jobs (
            repository_id, commit_sha, kind, profile, status, requested_by,
            idempotency_key, payload, request_fingerprint, max_attempts
         )
         VALUES ($1, $2, 'component_validation', $3, 'queued', $4, $5, $6, $7, $8)
         ON CONFLICT (idempotency_key) DO NOTHING
         RETURNING id, status, created_at::text",
    )
    .bind(repository.0)
    .bind(&commit_sha)
    .bind(&profile)
    .bind(actor.user_id)
    .bind(idempotency_key)
    .bind(SqlJson(payload))
    .bind(&request_fingerprint)
    .bind(DEFAULT_MAX_ATTEMPTS)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "job_create_failed",
            "Could not persist the validation request.",
        )
    })?;

    let (job_id, status, created_at, created) = if let Some((id, status, created_at)) = inserted {
        sqlx::query(
            "INSERT INTO ops_audit_events
                (actor_type, actor_id, action, target_type, target_id, outcome, metadata)
             VALUES ('user', $1, 'job.request', 'job', $2, 'success',
                     jsonb_build_object('repository', $3, 'commit_prefix', left($4, 12), 'profile', $5, 'affected_component_count', $6, 'repository_metadata_available', $7))",
        )
        .bind(actor.user_id.to_string())
        .bind(id.to_string())
        .bind(&repository_full_name)
        .bind(&commit_sha)
        .bind(&profile)
        .bind(affected.len() as i32)
        .bind(repository.2)
        .execute(&mut *tx)
        .await
        .map_err(|_| auth::error(StatusCode::SERVICE_UNAVAILABLE, "job_audit_failed", "Could not record the validation request."))?;
        (id, status, created_at, true)
    } else {
        let existing = sqlx::query_as::<_, (Uuid, Uuid, Vec<u8>, String, String)>(
            "SELECT id, requested_by, request_fingerprint, status, created_at::text
             FROM ops_jobs WHERE idempotency_key = $1",
        )
        .bind(idempotency_key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "job_idempotency_lookup_failed",
                "Could not verify the existing request.",
            )
        })?
        .ok_or_else(|| {
            auth::error(
                StatusCode::CONFLICT,
                "job_idempotency_conflict",
                "The idempotency key is already in use.",
            )
        })?;

        if existing.1 != actor.user_id || existing.2 != request_fingerprint {
            return Err(auth::error(
                StatusCode::CONFLICT,
                "job_idempotency_conflict",
                "The idempotency key was already used for a different request.",
            ));
        }
        (existing.0, existing.3, existing.4, false)
    };

    tx.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "job_transaction_failed",
            "Could not commit the validation request.",
        )
    })?;

    Ok((
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(json!({
            "id": job_id,
            "kind": "component_validation",
            "profile": profile,
            "status": status,
            "created_at": created_at,
            "idempotent_replay": !created,
            "execution_enabled": false,
            "provider_commit_verification": "pending"
        })),
    ))
}

async fn list_jobs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<JobListQuery>,
) -> auth::ApiResult<Json<Value>> {
    let viewer = auth::authenticate(&headers, &state.pool).await?;
    let status = query.status.map(|value| value.trim().to_ascii_lowercase());
    if status
        .as_deref()
        .is_some_and(|value| !valid_job_status(value))
    {
        return Err(auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_job_status",
            "The job status filter is invalid.",
        ));
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    let offset = query.offset.unwrap_or(0).clamp(0, 5_000);
    let owner_filter = if is_job_operator(&viewer) {
        None
    } else {
        Some(viewer.user_id)
    };

    let total = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM ops_jobs job
         WHERE ($1::uuid IS NULL OR job.requested_by = $1)
           AND ($2::text IS NULL OR job.status = $2)",
    )
    .bind(owner_filter)
    .bind(&status)
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "job_inventory_unavailable",
            "Could not read the job queue.",
        )
    })?;

    let jobs = sqlx::query_scalar::<_, SqlJson<Value>>(
        "SELECT COALESCE(json_agg(row_data ORDER BY created_at DESC), '[]'::json)
         FROM (
            SELECT json_build_object(
                'id', job.id,
                'repository', repository.full_name,
                'commit_sha', job.commit_sha,
                'kind', job.kind,
                'profile', job.profile,
                'status', job.status,
                'attempt_count', (SELECT COUNT(*) FROM ops_job_attempts attempt WHERE attempt.job_id = job.id),
                'max_attempts', job.max_attempts,
                'retry_count', job.retry_count,
                'created_at', job.created_at,
                'next_attempt_at', job.next_attempt_at,
                'started_at', job.started_at,
                'finished_at', job.finished_at,
                'cancel_requested_at', job.cancel_requested_at,
                'failure_code', job.failure_code,
                'affected_component_count', jsonb_array_length(COALESCE(job.payload->'affected_component_keys', '[]'::jsonb)),
                'manual_gates', COALESCE(job.payload->'manual_gates', '[]'::jsonb)
            ) AS row_data,
            job.created_at
            FROM ops_jobs job
            LEFT JOIN ops_repositories repository ON repository.id = job.repository_id
            WHERE ($1::uuid IS NULL OR job.requested_by = $1)
              AND ($2::text IS NULL OR job.status = $2)
            ORDER BY job.created_at DESC
            LIMIT $3 OFFSET $4
         ) selected",
    )
    .bind(owner_filter)
    .bind(&status)
    .bind(limit)
    .bind(offset)
    .fetch_one(&state.pool)
    .await
    .map_err(|_| auth::error(StatusCode::SERVICE_UNAVAILABLE, "job_inventory_unavailable", "Could not read the job queue."))?;

    Ok(Json(json!({
        "jobs": jobs.0,
        "total": total,
        "limit": limit,
        "offset": offset,
        "execution_enabled": false
    })))
}

async fn get_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(job_id): Path<String>,
) -> auth::ApiResult<Json<Value>> {
    let viewer = auth::authenticate(&headers, &state.pool).await?;
    let job_id = parse_job_id(&job_id)?;
    let owner_filter = if is_job_operator(&viewer) {
        None
    } else {
        Some(viewer.user_id)
    };

    let job = sqlx::query_scalar::<_, SqlJson<Value>>(
        "SELECT json_build_object(
            'id', job.id,
            'repository', repository.full_name,
            'commit_sha', job.commit_sha,
            'kind', job.kind,
            'profile', job.profile,
            'status', job.status,
            'attempt_count', (SELECT COUNT(*) FROM ops_job_attempts attempt WHERE attempt.job_id = job.id),
            'max_attempts', job.max_attempts,
            'retry_count', job.retry_count,
            'created_at', job.created_at,
            'next_attempt_at', job.next_attempt_at,
            'started_at', job.started_at,
            'finished_at', job.finished_at,
            'cancel_requested_at', job.cancel_requested_at,
            'failure_code', job.failure_code,
            'request', json_build_object(
                'manifest_version', job.payload->>'manifest_version',
                'manifest_sha256', job.payload->>'manifest_sha256',
                'changed_paths', COALESCE(job.payload->'changed_paths', '[]'::jsonb),
                'matched_components', COALESCE(job.payload->'matched_components', '[]'::jsonb),
                'affected_component_keys', COALESCE(job.payload->'affected_component_keys', '[]'::jsonb),
                'required_component_keys', COALESCE(job.payload->'required_component_keys', '[]'::jsonb),
                'manual_gates', COALESCE(job.payload->'manual_gates', '[]'::jsonb),
                'requires_full_validation', COALESCE((job.payload->>'requires_full_validation')::boolean, false),
                'repository_metadata_available', COALESCE((job.payload->>'repository_metadata_available')::boolean, false),
                'provider_commit_verification', COALESCE(job.payload->>'provider_commit_verification', 'pending')
            )
        )
        FROM ops_jobs job
        LEFT JOIN ops_repositories repository ON repository.id = job.repository_id
        WHERE job.id = $1 AND ($2::uuid IS NULL OR job.requested_by = $2)",
    )
    .bind(job_id)
    .bind(owner_filter)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| auth::error(StatusCode::SERVICE_UNAVAILABLE, "job_read_failed", "Could not read the requested job."))?
    .ok_or_else(|| auth::error(StatusCode::NOT_FOUND, "job_not_found", "The job does not exist or is not visible to this account."))?;

    let attempts = sqlx::query_scalar::<_, SqlJson<Value>>(
        "SELECT COALESCE(json_agg(json_build_object(
            'attempt_number', selected.attempt_number,
            'status', selected.status,
            'started_at', selected.started_at,
            'finished_at', selected.finished_at,
            'exit_code', selected.exit_code,
            'failure_code', selected.failure_code
         ) ORDER BY selected.attempt_number), '[]'::json)
         FROM (
            SELECT attempt_number, status, started_at, finished_at, exit_code, failure_code
            FROM ops_job_attempts WHERE job_id = $1 ORDER BY attempt_number
         ) selected",
    )
    .bind(job_id)
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "job_attempts_unavailable",
            "Could not read job attempt history.",
        )
    })?;

    Ok(Json(
        json!({ "job": job.0, "attempts": attempts.0, "execution_enabled": false }),
    ))
}

async fn cancel_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(job_id): Path<String>,
) -> auth::ApiResult<Json<Value>> {
    let actor = auth::authenticate(&headers, &state.pool).await?;
    let job_id = parse_job_id(&job_id)?;
    let mut tx = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The job queue database is unavailable.",
        )
    })?;

    let current = sqlx::query_as::<_, (Option<Uuid>, String, Option<String>)>(
        "SELECT requested_by, status, cancel_requested_at::text
         FROM ops_jobs WHERE id = $1 FOR UPDATE",
    )
    .bind(job_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "job_read_failed",
            "Could not load the job before cancellation.",
        )
    })?
    .ok_or_else(|| {
        auth::error(
            StatusCode::NOT_FOUND,
            "job_not_found",
            "The requested job does not exist.",
        )
    })?;

    if current.0 != Some(actor.user_id) && !is_job_operator(&actor) {
        return Err(auth::error(
            StatusCode::FORBIDDEN,
            "job_cancel_forbidden",
            "Only the requester or an Ops operator may cancel this job.",
        ));
    }

    let new_status = match current.1.as_str() {
        "queued" | "scheduled" => {
            sqlx::query(
                "UPDATE ops_jobs SET status = 'cancelled',
                    cancel_requested_at = COALESCE(cancel_requested_at, now()),
                    finished_at = now(), updated_at = now()
                 WHERE id = $1",
            )
            .bind(job_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| {
                auth::error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "job_cancel_failed",
                    "Could not cancel the queued job.",
                )
            })?;
            sqlx::query(
                "UPDATE ops_job_attempts
                 SET status = 'cancelled', finished_at = now(), updated_at = now()
                 WHERE job_id = $1 AND status = 'scheduled'",
            )
            .bind(job_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| {
                auth::error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "job_attempt_cancel_failed",
                    "Could not cancel scheduled attempts.",
                )
            })?;
            "cancelled"
        }
        "running" => {
            if current.2.is_none() {
                sqlx::query("UPDATE ops_jobs SET cancel_requested_at = now(), updated_at = now() WHERE id = $1 AND cancel_requested_at IS NULL")
                    .bind(job_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| auth::error(StatusCode::SERVICE_UNAVAILABLE, "job_cancel_failed", "Could not request cancellation."))?;
            }
            "running"
        }
        _ => {
            return Err(auth::error(
                StatusCode::CONFLICT,
                "job_not_cancellable",
                "Only queued, scheduled, or running jobs can be cancelled.",
            ));
        }
    };

    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type, actor_id, action, target_type, target_id, outcome, metadata)
         VALUES ('user', $1, 'job.cancel', 'job', $2, 'success', jsonb_build_object('resulting_status', $3))",
    )
    .bind(actor.user_id.to_string())
    .bind(job_id.to_string())
    .bind(new_status)
    .execute(&mut *tx)
    .await
    .map_err(|_| auth::error(StatusCode::SERVICE_UNAVAILABLE, "job_audit_failed", "Could not record the cancellation event."))?;

    tx.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "job_transaction_failed",
            "Could not commit the cancellation request.",
        )
    })?;
    Ok(Json(
        json!({ "id": job_id, "status": new_status, "cancel_requested": true }),
    ))
}

async fn retry_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(job_id): Path<String>,
) -> auth::ApiResult<Json<Value>> {
    let actor = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&actor, &["owner", "admin", "operator"])?;
    let job_id = parse_job_id(&job_id)?;
    let mut tx = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The job queue database is unavailable.",
        )
    })?;

    let current = sqlx::query_as::<_, (String, i16, i16)>(
        "SELECT status, max_attempts, retry_count FROM ops_jobs WHERE id = $1 FOR UPDATE",
    )
    .bind(job_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "job_read_failed",
            "Could not load the job before retry.",
        )
    })?
    .ok_or_else(|| {
        auth::error(
            StatusCode::NOT_FOUND,
            "job_not_found",
            "The requested job does not exist.",
        )
    })?;

    if !matches!(current.0.as_str(), "failed" | "expired") {
        return Err(auth::error(
            StatusCode::CONFLICT,
            "job_not_retryable",
            "Only failed or expired jobs can be retried.",
        ));
    }

    let (attempt_count, active_attempts, has_retryable_attempt) =
        sqlx::query_as::<_, (i64, bool, bool)>(
            "SELECT COUNT(*),
                COALESCE(BOOL_OR(status IN ('scheduled', 'running')), false),
                COALESCE(BOOL_OR(status IN ('failed', 'expired')), false)
         FROM ops_job_attempts WHERE job_id = $1",
        )
        .bind(job_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "job_attempts_unavailable",
                "Could not verify attempt history.",
            )
        })?;

    if active_attempts
        || !has_retryable_attempt
        || attempt_count == 0
        || attempt_count >= i64::from(current.1)
    {
        return Err(auth::error(
            StatusCode::CONFLICT,
            "job_retry_limit_reached",
            "The job has no retryable failed attempt or has reached its configured attempt limit.",
        ));
    }

    sqlx::query(
        "UPDATE ops_jobs SET status = 'queued', retry_count = retry_count + 1,
            next_attempt_at = now(), finished_at = NULL, cancel_requested_at = NULL,
            failure_code = NULL, updated_at = now()
         WHERE id = $1",
    )
    .bind(job_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "job_retry_failed",
            "Could not return the failed job to the durable queue.",
        )
    })?;

    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type, actor_id, action, target_type, target_id, outcome, metadata)
         VALUES ('user', $1, 'job.retry', 'job', $2, 'success', jsonb_build_object('attempt_count', $3, 'retry_count', $4))",
    )
    .bind(actor.user_id.to_string())
    .bind(job_id.to_string())
    .bind(attempt_count as i32)
    .bind(current.2 + 1)
    .execute(&mut *tx)
    .await
    .map_err(|_| auth::error(StatusCode::SERVICE_UNAVAILABLE, "job_audit_failed", "Could not record the retry event."))?;

    tx.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "job_transaction_failed",
            "Could not commit the retry request.",
        )
    })?;
    Ok(Json(json!({
        "id": job_id,
        "status": "queued",
        "retry_count": current.2 + 1,
        "max_attempts": current.1,
        "execution_enabled": false
    })))
}

#[cfg(test)]
mod tests {
    use super::{is_job_operator, valid_commit_sha, valid_idempotency_key, valid_job_status};
    use crate::auth::AuthContext;
    use uuid::Uuid;

    fn context(roles: &[&str]) -> AuthContext {
        AuthContext {
            user_id: Uuid::nil(),
            session_id: Uuid::nil(),
            email: "jobs@example.invalid".to_owned(),
            display_name: "Jobs Test".to_owned(),
            roles: roles.iter().map(|role| (*role).to_owned()).collect(),
        }
    }

    #[test]
    fn commit_sha_must_be_a_full_hex_object_id() {
        assert!(valid_commit_sha(&"a".repeat(40)));
        assert!(valid_commit_sha(&"b".repeat(64)));
        assert!(!valid_commit_sha("deadbeef"));
        assert!(!valid_commit_sha(&"g".repeat(40)));
        assert!(!valid_commit_sha(&"a".repeat(41)));
    }

    #[test]
    fn idempotency_keys_are_bounded_and_header_safe() {
        assert!(valid_idempotency_key("d3b07384d113edec"));
        assert!(valid_idempotency_key("request:2027-01-01:one"));
        assert!(!valid_idempotency_key("short"));
        assert!(!valid_idempotency_key("bad key with spaces"));
        assert!(!valid_idempotency_key(&"x".repeat(129)));
    }

    #[test]
    fn status_filter_accepts_only_known_lifecycle_states() {
        for status in [
            "queued",
            "scheduled",
            "running",
            "succeeded",
            "failed",
            "cancelled",
            "expired",
        ] {
            assert!(valid_job_status(status));
        }
        assert!(!valid_job_status("pending"));
        assert!(!valid_job_status("deleted"));
    }

    #[test]
    fn only_ops_roles_can_see_all_jobs_or_retry() {
        assert!(is_job_operator(&context(&["operator"])));
        assert!(is_job_operator(&context(&["owner"])));
        assert!(is_job_operator(&context(&["admin"])));
        assert!(!is_job_operator(&context(&["developer"])));
        assert!(!is_job_operator(&context(&["viewer"])));
    }
}
