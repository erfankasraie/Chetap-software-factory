use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction, types::Json as SqlJson};
use uuid::Uuid;

use crate::{AppState, auth};

const MAX_RUNNER_REQUEST_BYTES: usize = 65_536;
const LEASE_SECONDS: i64 = 90;
const MAX_PARALLEL_JOBS: i16 = 4;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnrollmentTokenRequest {
    host_id: String,
    runner_name: String,
    allowed_profiles: Vec<String>,
    max_parallel_jobs: Option<i16>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnrollmentRequest {
    enrollment_token: String,
    public_key_base64: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HeartbeatRequest {
    state: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimRequest {}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LeaseRequest {
    attempt_id: String,
    lease_token: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CompletionRequest {
    attempt_id: String,
    lease_token: String,
    outcome: String,
    exit_code: Option<i32>,
    failure_code: Option<String>,
    summary: Option<String>,
}

#[derive(Debug, Clone)]
struct SignedRunnerRequest {
    runner_id: Uuid,
    sequence: i64,
}

#[derive(Debug)]
struct RunnerContext {
    host_id: Uuid,
    name: String,
    allowed_profiles: Vec<String>,
    max_parallel_jobs: i16,
    runner_state: String,
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/runners", get(list_runners))
        .route(
            "/api/v1/runners/enrollment-tokens",
            post(create_enrollment_token),
        )
        .route("/api/v1/runners/enroll", post(enroll_runner))
        .route("/api/v1/runners/{runner_id}/revoke", post(revoke_runner))
        .route("/api/v1/runners/heartbeat", post(runner_heartbeat))
        .route("/api/v1/runners/claim", post(claim_job))
        .route("/api/v1/runners/lease/renew", post(renew_lease))
        .route("/api/v1/runners/complete", post(complete_job))
}

fn next_runner_state(requested: &str, has_active_attempt: bool) -> &'static str {
    if requested == "draining" {
        "draining"
    } else if has_active_attempt {
        "busy"
    } else if requested == "busy" {
        "busy"
    } else {
        "ready"
    }
}

fn valid_profiles(profiles: &[String]) -> bool {
    !profiles.is_empty()
        && profiles.len() <= 2
        && profiles
            .iter()
            .all(|profile| matches!(profile.as_str(), "quick" | "full"))
        && profiles
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            == profiles.len()
}

fn valid_runner_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 120
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        && !value.starts_with('.')
}

fn valid_lease_token(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_failure_code(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn signing_message(runner_id: Uuid, sequence: i64, body: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(body.len() + 128);
    message.extend_from_slice(b"chetap-ops-runner-request-v1\n");
    message.extend_from_slice(runner_id.to_string().as_bytes());
    message.push(b'\n');
    message.extend_from_slice(sequence.to_string().as_bytes());
    message.push(b'\n');
    message.extend_from_slice(body);
    message
}

async fn verify_signed_request(
    state: &AppState,
    headers: &HeaderMap,
    body: &Bytes,
) -> auth::ApiResult<SignedRunnerRequest> {
    if body.is_empty() || body.len() > MAX_RUNNER_REQUEST_BYTES {
        return Err(auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_runner_request_size",
            "Runner request body must contain between 1 byte and 64 KiB.",
        ));
    }

    let runner_id = headers
        .get("x-ops-runner-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or_else(|| {
            auth::error(
                StatusCode::UNAUTHORIZED,
                "invalid_runner_identity",
                "A valid x-ops-runner-id header is required.",
            )
        })?;

    let sequence = headers
        .get("x-ops-runner-sequence")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|value| *value > 0)
        .ok_or_else(|| {
            auth::error(
                StatusCode::BAD_REQUEST,
                "invalid_runner_sequence",
                "A positive x-ops-runner-sequence header is required.",
            )
        })?;

    let signature_bytes = headers
        .get("x-ops-runner-signature")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| STANDARD.decode(value).ok())
        .ok_or_else(|| {
            auth::error(
                StatusCode::UNAUTHORIZED,
                "invalid_runner_signature",
                "A Base64 Ed25519 runner signature is required.",
            )
        })?;

    let public_key = sqlx::query_scalar::<_, Vec<u8>>(
        "SELECT public_key FROM ops_runners WHERE id = $1 AND status = 'active'",
    )
    .bind(runner_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "runner_identity_unavailable",
            "Could not load Runner identity.",
        )
    })?
    .ok_or_else(|| {
        auth::error(
            StatusCode::UNAUTHORIZED,
            "unknown_runner",
            "Runner is unknown or revoked.",
        )
    })?;

    let key_bytes: [u8; 32] = public_key.as_slice().try_into().map_err(|_| {
        auth::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "invalid_runner_key",
            "Stored Runner public key is invalid.",
        )
    })?;
    let verifying_key = VerifyingKey::from_bytes(&key_bytes).map_err(|_| {
        auth::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "invalid_runner_key",
            "Stored Runner public key is invalid.",
        )
    })?;
    let signature = Signature::from_slice(&signature_bytes).map_err(|_| {
        auth::error(
            StatusCode::UNAUTHORIZED,
            "invalid_runner_signature",
            "Runner signature is malformed.",
        )
    })?;
    verifying_key
        .verify_strict(&signing_message(runner_id, sequence, body), &signature)
        .map_err(|_| {
            auth::error(
                StatusCode::UNAUTHORIZED,
                "invalid_runner_signature",
                "Runner request signature verification failed.",
            )
        })?;

    Ok(SignedRunnerRequest {
        runner_id,
        sequence,
    })
}

async fn advance_runner_sequence(
    tx: &mut Transaction<'_, Postgres>,
    identity: &SignedRunnerRequest,
) -> auth::ApiResult<RunnerContext> {
    sqlx::query_as::<_, (Uuid, String, Vec<String>, i16, String)>(
        "UPDATE ops_runners
         SET last_sequence = $2, last_seen_at = now()
         WHERE id = $1 AND status = 'active' AND last_sequence < $2
         RETURNING host_id, name, allowed_profiles, max_parallel_jobs, runner_state",
    )
    .bind(identity.runner_id)
    .bind(identity.sequence)
    .fetch_optional(&mut **tx)
    .await
    .map(|row| {
        row.map(
            |(host_id, name, allowed_profiles, max_parallel_jobs, runner_state)| RunnerContext {
                host_id,
                name,
                allowed_profiles,
                max_parallel_jobs,
                runner_state,
            },
        )
    })
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "runner_sequence_unavailable",
            "Could not persist Runner request sequence.",
        )
    })?
    .ok_or_else(|| {
        auth::error(
            StatusCode::CONFLICT,
            "runner_request_replayed",
            "Runner sequence was already accepted or is older than the last accepted sequence.",
        )
    })
}

async fn create_enrollment_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<EnrollmentTokenRequest>,
) -> auth::ApiResult<Json<Value>> {
    let actor = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&actor, &["owner", "admin", "operator"])?;

    let host_id = Uuid::parse_str(input.host_id.trim()).map_err(|_| {
        auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_host_id",
            "A valid host UUID is required.",
        )
    })?;
    let runner_name = input.runner_name.trim();
    if !valid_runner_name(runner_name)
        || !valid_profiles(&input.allowed_profiles)
        || input.max_parallel_jobs.unwrap_or(1) < 1
        || input.max_parallel_jobs.unwrap_or(1) > MAX_PARALLEL_JOBS
    {
        return Err(auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_runner_enrollment",
            "Runner name, one or more Quick/Full profiles, and a concurrency limit from 1 to 4 are required.",
        ));
    }

    let host_ready = sqlx::query_scalar::<_, bool>(
        "SELECT h.status = 'online'
                AND h.last_heartbeat_at > now() - interval '5 minutes'
                AND EXISTS (
                    SELECT 1 FROM ops_agents agent
                    WHERE agent.host_id = h.id AND agent.status = 'active'
                )
         FROM ops_hosts h WHERE h.id = $1",
    )
    .bind(host_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "host_inventory_unavailable",
            "Could not validate the target host.",
        )
    })?
    .unwrap_or(false);
    if !host_ready {
        return Err(auth::error(
            StatusCode::CONFLICT,
            "runner_host_not_ready",
            "A Runner can only be enrolled on a host with a fresh, active Host Agent heartbeat.",
        ));
    }

    let duplicate = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (
            SELECT 1 FROM ops_runners
            WHERE host_id = $1 AND name = $2
        )",
    )
    .bind(host_id)
    .bind(runner_name)
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "runner_inventory_unavailable",
            "Could not inspect existing Runner identities.",
        )
    })?;
    if duplicate {
        return Err(auth::error(
            StatusCode::CONFLICT,
            "runner_name_in_use",
            "An active Runner with this name already exists on the host.",
        ));
    }

    let token = auth::new_secret();
    let mut tx = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "Could not start Runner enrollment token transaction.",
        )
    })?;
    let expires = sqlx::query_as::<_, (Uuid, String)>(
        "INSERT INTO ops_runner_enrollment_tokens (
            token_hash, host_id, runner_name, allowed_profiles, max_parallel_jobs,
            expires_at, created_by
         )
         VALUES ($1, $2, $3, $4, $5, now() + interval '15 minutes', $6)
         RETURNING id, expires_at::text",
    )
    .bind(auth::digest(&token))
    .bind(host_id)
    .bind(runner_name)
    .bind(&input.allowed_profiles)
    .bind(input.max_parallel_jobs.unwrap_or(1))
    .bind(actor.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "runner_enrollment_token_failed",
            "Could not create the Runner enrollment token.",
        )
    })?;

    sqlx::query(
        "INSERT INTO ops_audit_events (
            actor_type, actor_id, action, target_type, target_id, outcome, metadata
         )
         VALUES ('user', $1, 'runner.enrollment_token.create', 'host', $2, 'success',
                 jsonb_build_object('runner_name', $3, 'profiles', $4, 'max_parallel_jobs', $5))",
    )
    .bind(actor.user_id.to_string())
    .bind(host_id.to_string())
    .bind(runner_name)
    .bind(&input.allowed_profiles)
    .bind(input.max_parallel_jobs.unwrap_or(1))
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_write_failed",
            "Could not record Runner enrollment token creation.",
        )
    })?;

    tx.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "transaction_failed",
            "Could not commit Runner enrollment token creation.",
        )
    })?;

    Ok(Json(json!({
        "id": expires.0,
        "host_id": host_id,
        "runner_name": runner_name,
        "allowed_profiles": input.allowed_profiles,
        "max_parallel_jobs": input.max_parallel_jobs.unwrap_or(1),
        "enrollment_token": token,
        "expires_at": expires.1,
        "expires_in_seconds": 900
    })))
}

async fn enroll_runner(
    State(state): State<AppState>,
    Json(input): Json<EnrollmentRequest>,
) -> auth::ApiResult<Json<Value>> {
    if input.enrollment_token.len() < 32 || input.enrollment_token.len() > 128 {
        return Err(auth::error(
            StatusCode::UNAUTHORIZED,
            "invalid_runner_enrollment_token",
            "Runner enrollment token is invalid, expired, or already used.",
        ));
    }
    let public_key = STANDARD
        .decode(input.public_key_base64.trim())
        .map_err(|_| {
            auth::error(
                StatusCode::BAD_REQUEST,
                "invalid_runner_public_key",
                "Runner public key must be valid Base64.",
            )
        })?;
    let key_bytes: [u8; 32] = public_key.as_slice().try_into().map_err(|_| {
        auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_runner_public_key",
            "An Ed25519 public key must contain exactly 32 bytes.",
        )
    })?;
    VerifyingKey::from_bytes(&key_bytes).map_err(|_| {
        auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_runner_public_key",
            "Runner Ed25519 public key is invalid.",
        )
    })?;

    let mut tx = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The database is unavailable.",
        )
    })?;
    let token = sqlx::query_as::<_, (Uuid, Uuid, String, Vec<String>, i16)>(
        "SELECT id, host_id, runner_name, allowed_profiles, max_parallel_jobs
         FROM ops_runner_enrollment_tokens
         WHERE token_hash = $1 AND consumed_at IS NULL AND expires_at > now()
         FOR UPDATE",
    )
    .bind(auth::digest(&input.enrollment_token))
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "runner_enrollment_lookup_failed",
            "Could not validate the Runner enrollment token.",
        )
    })?
    .ok_or_else(|| {
        auth::error(
            StatusCode::UNAUTHORIZED,
            "invalid_runner_enrollment_token",
            "Runner enrollment token is invalid, expired, or already used.",
        )
    })?;

    let host_ready = sqlx::query_scalar::<_, bool>(
        "SELECT h.status = 'online'
                AND h.last_heartbeat_at > now() - interval '5 minutes'
                AND EXISTS (
                    SELECT 1 FROM ops_agents agent
                    WHERE agent.host_id = h.id AND agent.status = 'active'
                )
         FROM ops_hosts h WHERE h.id = $1",
    )
    .bind(token.1)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "host_inventory_unavailable",
            "Could not validate the Runner host.",
        )
    })?
    .unwrap_or(false);
    if !host_ready {
        return Err(auth::error(
            StatusCode::CONFLICT,
            "runner_host_not_ready",
            "The target host must have a fresh, active Host Agent heartbeat.",
        ));
    }

    let runner_id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO ops_runners (
            host_id, name, public_key, allowed_profiles, max_parallel_jobs
         )
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id",
    )
    .bind(token.1)
    .bind(&token.2)
    .bind(public_key)
    .bind(&token.3)
    .bind(token.4)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::CONFLICT,
            "runner_registration_failed",
            "Could not register this Runner identity; its name or public key may already be in use.",
        )
    })?;

    sqlx::query("UPDATE ops_runner_enrollment_tokens SET consumed_at = now() WHERE id = $1")
        .bind(token.0)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "runner_token_consume_failed",
                "Could not consume the enrollment token.",
            )
        })?;

    sqlx::query(
        "INSERT INTO ops_audit_events (
            actor_type, actor_id, action, target_type, target_id, outcome, metadata
         )
         VALUES ('runner', $1, 'runner.enroll', 'host', $2, 'success',
                 jsonb_build_object('runner_name', $3, 'profiles', $4, 'max_parallel_jobs', $5))",
    )
    .bind(runner_id.to_string())
    .bind(token.1.to_string())
    .bind(&token.2)
    .bind(&token.3)
    .bind(token.4)
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_write_failed",
            "Could not record Runner enrollment.",
        )
    })?;

    tx.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "transaction_failed",
            "Could not commit Runner enrollment.",
        )
    })?;

    Ok(Json(json!({
        "status": "enrolled",
        "runner_id": runner_id,
        "host_id": token.1,
        "runner_name": token.2,
        "allowed_profiles": token.3,
        "max_parallel_jobs": token.4,
        "signature_algorithm": "Ed25519",
        "signature_headers": {
            "runner_id": "x-ops-runner-id",
            "sequence": "x-ops-runner-sequence",
            "signature": "x-ops-runner-signature"
        },
        "signature_input": "chetap-ops-runner-request-v1 newline Runner UUID newline sequence newline exact raw HTTP request body"
    })))
}

async fn list_runners(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> auth::ApiResult<Json<Value>> {
    let viewer = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&viewer, &["owner", "admin", "operator"])?;

    let runners = sqlx::query_scalar::<_, SqlJson<Value>>(
        "SELECT COALESCE(json_agg(json_build_object(
            'id', runner.id,
            'name', runner.name,
            'host_id', runner.host_id,
            'host_name', host.name,
            'status', runner.status,
            'runner_state', CASE
                WHEN runner.runner_state = 'draining' THEN 'draining'
                WHEN runner.status = 'revoked' THEN runner.runner_state
                WHEN (
                    SELECT COUNT(*) FROM ops_job_attempts attempt
                    WHERE attempt.runner_id = runner.id
                      AND attempt.status = 'running'
                      AND attempt.lease_expires_at > now()
                ) > 0 THEN 'busy'
                ELSE 'ready'
            END,
            'allowed_profiles', to_json(runner.allowed_profiles),
            'max_parallel_jobs', runner.max_parallel_jobs,
            'active_attempts', (
                SELECT COUNT(*) FROM ops_job_attempts attempt
                WHERE attempt.runner_id = runner.id
                  AND attempt.status = 'running'
                  AND attempt.lease_expires_at > now()
            ),
            'last_seen_at', runner.last_seen_at,
            'last_sequence', runner.last_sequence,
            'created_at', runner.created_at,
            'revoked_at', runner.revoked_at
        ) ORDER BY host.name, runner.name), '[]'::json)
         FROM ops_runners runner
         JOIN ops_hosts host ON host.id = runner.host_id",
    )
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "runner_inventory_unavailable",
            "Could not load Runner inventory.",
        )
    })?;

    Ok(Json(json!({ "runners": runners.0 })))
}

async fn revoke_runner(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(runner_id): Path<String>,
) -> auth::ApiResult<Json<Value>> {
    let actor = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&actor, &["owner", "admin", "operator"])?;
    let runner_id = Uuid::parse_str(&runner_id).map_err(|_| {
        auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_runner_id",
            "Runner identifier is invalid.",
        )
    })?;

    let mut tx = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The database is unavailable.",
        )
    })?;
    let runner = sqlx::query_as::<_, (Uuid, String, String)>(
        "UPDATE ops_runners
         SET status = 'revoked', runner_state = 'draining', revoked_at = now()
         WHERE id = $1 AND status = 'active'
         RETURNING host_id, name, status",
    )
    .bind(runner_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "runner_revoke_failed",
            "Could not revoke Runner identity.",
        )
    })?
    .ok_or_else(|| {
        auth::error(
            StatusCode::NOT_FOUND,
            "runner_not_found",
            "Runner does not exist or is already revoked.",
        )
    })?;

    let active_attempts = sqlx::query_as::<_, (Uuid, Uuid, i32, i16, bool)>(
        "SELECT attempt.id, attempt.job_id, attempt.attempt_number, job.max_attempts,
                (job.cancel_requested_at IS NOT NULL)
         FROM ops_job_attempts attempt
         JOIN ops_jobs job ON job.id = attempt.job_id
         WHERE attempt.runner_id = $1 AND attempt.status = 'running'
         FOR UPDATE OF attempt, job",
    )
    .bind(runner_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "runner_attempts_revoke_failed",
            "Could not inspect Runner attempts during revocation.",
        )
    })?;

    for (attempt_id, job_id, attempt_number, max_attempts, cancel_requested) in active_attempts {
        sqlx::query(
            "UPDATE ops_job_attempts
             SET status = 'expired', finished_at = now(), failure_code = 'runner_revoked',
                 lease_owner = NULL, lease_token_hash = NULL, lease_expires_at = NULL,
                 updated_at = now()
             WHERE id = $1 AND status = 'running'",
        )
        .bind(attempt_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "runner_attempt_revoke_failed",
                "Could not close an attempt owned by the revoked Runner.",
            )
        })?;

        let (job_status, should_retry) = if cancel_requested {
            ("cancelled", false)
        } else if attempt_number >= i32::from(max_attempts) {
            ("expired", false)
        } else {
            ("queued", true)
        };
        sqlx::query(
            "UPDATE ops_jobs
             SET status = $2,
                 retry_count = retry_count + CASE WHEN $3 THEN 1 ELSE 0 END,
                 next_attempt_at = CASE WHEN $3 THEN now() + interval '15 seconds' ELSE next_attempt_at END,
                 finished_at = CASE WHEN $2 IN ('cancelled', 'expired') THEN now() ELSE NULL END,
                 failure_code = 'runner_revoked',
                 updated_at = now()
             WHERE id = $1",
        )
        .bind(job_id)
        .bind(job_status)
        .bind(should_retry)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            auth::error(StatusCode::SERVICE_UNAVAILABLE, "job_runner_revoke_failed", "Could not transition a Job after Runner revocation.")
        })?;
        sqlx::query(
            "INSERT INTO ops_audit_events (actor_type, action, target_type, target_id, outcome, metadata)
             VALUES ('system', 'job.runner_revoked', 'job', $1, 'failure',
                     jsonb_build_object('runner_id', $2, 'attempt_number', $3, 'retry_scheduled', $4))",
        )
        .bind(job_id.to_string())
        .bind(runner_id.to_string())
        .bind(attempt_number)
        .bind(should_retry)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            auth::error(StatusCode::SERVICE_UNAVAILABLE, "job_runner_revoke_audit_failed", "Could not audit a Job interrupted by Runner revocation.")
        })?;
    }

    sqlx::query(
        "INSERT INTO ops_audit_events (
            actor_type, actor_id, action, target_type, target_id, outcome, metadata
         )
         VALUES ('user', $1, 'runner.revoke', 'host', $2, 'success',
                 jsonb_build_object('runner_id', $3, 'runner_name', $4))",
    )
    .bind(actor.user_id.to_string())
    .bind(runner.0.to_string())
    .bind(runner_id.to_string())
    .bind(runner.1)
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_write_failed",
            "Could not record Runner revocation.",
        )
    })?;

    tx.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "transaction_failed",
            "Could not commit Runner revocation.",
        )
    })?;
    Ok(Json(json!({ "id": runner_id, "status": runner.2 })))
}

async fn runner_heartbeat(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> auth::ApiResult<Json<Value>> {
    let identity = verify_signed_request(&state, &headers, &body).await?;
    let request: HeartbeatRequest = serde_json::from_slice(&body).map_err(|_| {
        auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_runner_heartbeat",
            "Runner heartbeat JSON is invalid.",
        )
    })?;
    if !matches!(request.state.as_str(), "ready" | "busy" | "draining") {
        return Err(auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_runner_state",
            "Runner state must be ready, busy, or draining.",
        ));
    }

    let mut tx = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The database is unavailable.",
        )
    })?;
    let runner = advance_runner_sequence(&mut tx, &identity).await?;
    let has_active_attempt = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (
            SELECT 1 FROM ops_job_attempts
            WHERE runner_id = $1 AND status = 'running' AND lease_expires_at > now()
        )",
    )
    .bind(identity.runner_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "runner_attempts_unavailable",
            "Could not inspect Runner active attempts.",
        )
    })?;
    let runner_state = next_runner_state(&request.state, has_active_attempt);
    sqlx::query("UPDATE ops_runners SET runner_state = $2 WHERE id = $1")
        .bind(identity.runner_id)
        .bind(runner_state)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "runner_heartbeat_failed",
                "Could not persist Runner heartbeat.",
            )
        })?;
    tx.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "transaction_failed",
            "Could not commit Runner heartbeat.",
        )
    })?;

    Ok(Json(json!({
        "status": "accepted",
        "runner_id": identity.runner_id,
        "host_id": runner.host_id,
        "sequence": identity.sequence,
        "runner_state": runner_state
    })))
}

async fn reap_expired_attempts(tx: &mut Transaction<'_, Postgres>) -> auth::ApiResult<usize> {
    let expired = sqlx::query_as::<_, (Uuid, Uuid, i32, i16, bool)>(
        "SELECT attempt.id, attempt.job_id, attempt.attempt_number, job.max_attempts,
                (job.cancel_requested_at IS NOT NULL)
         FROM ops_job_attempts attempt
         JOIN ops_jobs job ON job.id = attempt.job_id
         WHERE attempt.status = 'running'
           AND attempt.runner_id IS NOT NULL
           AND attempt.lease_expires_at <= now()
         ORDER BY attempt.lease_expires_at
         LIMIT 100
         FOR UPDATE OF attempt, job SKIP LOCKED",
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "lease_reaper_failed",
            "Could not inspect expired Runner leases.",
        )
    })?;

    for (attempt_id, job_id, attempt_number, max_attempts, cancel_requested) in &expired {
        sqlx::query(
            "UPDATE ops_job_attempts
             SET status = 'expired', finished_at = now(), failure_code = 'lease_expired',
                 lease_owner = NULL, lease_token_hash = NULL, lease_expires_at = NULL,
                 updated_at = now()
             WHERE id = $1 AND status = 'running'",
        )
        .bind(attempt_id)
        .execute(&mut **tx)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "lease_reap_failed",
                "Could not expire a stale Runner attempt.",
            )
        })?;

        let (status, should_retry) = if *cancel_requested {
            ("cancelled", false)
        } else if *attempt_number >= i32::from(*max_attempts) {
            ("expired", false)
        } else {
            ("queued", true)
        };
        sqlx::query(
            "UPDATE ops_jobs
             SET status = $2,
                 retry_count = retry_count + CASE WHEN $3 THEN 1 ELSE 0 END,
                 next_attempt_at = CASE WHEN $3 THEN now() + interval '15 seconds' ELSE next_attempt_at END,
                 finished_at = CASE WHEN $2 IN ('cancelled', 'expired') THEN now() ELSE NULL END,
                 failure_code = 'lease_expired',
                 updated_at = now()
             WHERE id = $1",
        )
        .bind(job_id)
        .bind(status)
        .bind(should_retry)
        .execute(&mut **tx)
        .await
        .map_err(|_| {
            auth::error(StatusCode::SERVICE_UNAVAILABLE, "lease_reap_job_failed", "Could not update a Job after its Runner lease expired.")
        })?;
        sqlx::query(
            "INSERT INTO ops_audit_events (
                actor_type, action, target_type, target_id, outcome, metadata
             )
             VALUES ('system', 'job.lease.expired', 'job', $1, 'failure',
                     jsonb_build_object('attempt_number', $2, 'retry_scheduled', $3))",
        )
        .bind(job_id.to_string())
        .bind(attempt_number)
        .bind(should_retry)
        .execute(&mut **tx)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "lease_reap_audit_failed",
                "Could not record the expired lease.",
            )
        })?;
    }

    Ok(expired.len())
}

async fn claim_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> auth::ApiResult<Json<Value>> {
    let identity = verify_signed_request(&state, &headers, &body).await?;
    let _: ClaimRequest = serde_json::from_slice(&body).map_err(|_| {
        auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_runner_claim",
            "Runner claim body must be an empty JSON object.",
        )
    })?;

    let mut tx = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The database is unavailable.",
        )
    })?;
    let runner = advance_runner_sequence(&mut tx, &identity).await?;
    let reaped_attempts = reap_expired_attempts(&mut tx).await?;

    if runner.runner_state == "draining" {
        tx.commit().await.map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "transaction_failed",
                "Could not commit draining Runner poll.",
            )
        })?;
        return Ok(Json(json!({
            "runner_id": identity.runner_id,
            "job": null,
            "reason": "runner_draining",
            "reaped_attempts": reaped_attempts,
            "execution_enabled": false
        })));
    }

    if runner.max_parallel_jobs < 1 || runner.allowed_profiles.is_empty() {
        tx.commit().await.map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "transaction_failed",
                "Could not commit Runner poll.",
            )
        })?;
        return Ok(Json(json!({
            "runner_id": identity.runner_id,
            "job": null,
            "reason": "runner_not_configured",
            "reaped_attempts": reaped_attempts,
            "execution_enabled": false
        })));
    }

    let active_attempts = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM ops_job_attempts
         WHERE runner_id = $1 AND status = 'running' AND lease_expires_at > now()",
    )
    .bind(identity.runner_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "runner_capacity_unavailable",
            "Could not inspect active Runner attempts.",
        )
    })?;

    if active_attempts >= i64::from(runner.max_parallel_jobs) || runner.name.is_empty() {
        tx.commit().await.map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "transaction_failed",
                "Could not commit Runner poll.",
            )
        })?;
        return Ok(Json(json!({
            "runner_id": identity.runner_id,
            "job": null,
            "reason": "capacity_reached",
            "reaped_attempts": reaped_attempts,
            "execution_enabled": false
        })));
    }

    let selected = sqlx::query_as::<_, (Uuid, String, Option<String>, String, SqlJson<Value>, i16)>(
        "SELECT job.id, repository.full_name, job.commit_sha, job.profile, job.payload, job.max_attempts
         FROM ops_jobs job
         JOIN ops_repositories repository ON repository.id = job.repository_id
         WHERE job.status = 'queued'
           AND job.next_attempt_at <= now()
           AND job.cancel_requested_at IS NULL
           AND job.profile = ANY($1)
           AND COALESCE((job.payload->>'execution_enabled')::boolean, false) = true
           AND job.payload->>'provider_commit_verification' = 'verified'
           AND jsonb_array_length(COALESCE(job.payload->'manual_gates', '[]'::jsonb)) = 0
           AND (
                SELECT COUNT(*) FROM ops_job_attempts previous
                WHERE previous.job_id = job.id
           ) < job.max_attempts
         ORDER BY job.created_at, job.id
         LIMIT 1
         FOR UPDATE OF job SKIP LOCKED",
    )
    .bind(&runner.allowed_profiles)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(StatusCode::SERVICE_UNAVAILABLE, "job_claim_failed", "Could not claim an eligible validation Job.")
    })?;

    let Some((job_id, repository, commit_sha, profile, payload, _max_attempts)) = selected else {
        sqlx::query(
            "UPDATE ops_runners
             SET runner_state = CASE WHEN $2 > 0 THEN 'busy' ELSE 'ready' END
             WHERE id = $1",
        )
        .bind(identity.runner_id)
        .bind(active_attempts)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "runner_state_update_failed",
                "Could not update Runner readiness.",
            )
        })?;
        tx.commit().await.map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "transaction_failed",
                "Could not commit empty Runner claim.",
            )
        })?;
        return Ok(Json(json!({
            "runner_id": identity.runner_id,
            "job": null,
            "reason": "no_eligible_jobs",
            "reaped_attempts": reaped_attempts,
            "execution_enabled": false
        })));
    };

    let attempt_number = sqlx::query_scalar::<_, i32>(
        "SELECT COALESCE(MAX(attempt_number), 0) + 1
         FROM ops_job_attempts WHERE job_id = $1",
    )
    .bind(job_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "attempt_sequence_failed",
            "Could not allocate a Job attempt number.",
        )
    })?;

    let lease_token = auth::new_secret();
    let attempt = sqlx::query_as::<_, (Uuid, String)>(
        "INSERT INTO ops_job_attempts (
            job_id, host_id, runner_id, attempt_number, status, started_at,
            lease_owner, lease_token_hash, lease_expires_at, heartbeat_at
         )
         VALUES ($1, $2, $3, $4, 'running', now(), $5, $6, now() + make_interval(secs => $7), now())
         RETURNING id, lease_expires_at::text",
    )
    .bind(job_id)
    .bind(runner.host_id)
    .bind(identity.runner_id)
    .bind(attempt_number)
    .bind(&runner.name)
    .bind(auth::digest(&lease_token))
    .bind(LEASE_SECONDS as f64)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::CONFLICT,
            "job_attempt_conflict",
            "Another Runner already claimed this Job.",
        )
    })?;

    sqlx::query(
        "UPDATE ops_jobs
         SET status = 'running', started_at = COALESCE(started_at, now()), updated_at = now()
         WHERE id = $1 AND status = 'queued'",
    )
    .bind(job_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "job_claim_update_failed",
            "Could not transition the Job to running.",
        )
    })?;

    sqlx::query("UPDATE ops_runners SET runner_state = 'busy' WHERE id = $1")
        .bind(identity.runner_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "runner_state_update_failed",
                "Could not update Runner state.",
            )
        })?;

    sqlx::query(
        "INSERT INTO ops_audit_events (
            actor_type, actor_id, action, target_type, target_id, outcome, metadata
         )
         VALUES ('runner', $1, 'job.claim', 'job', $2, 'success',
                 jsonb_build_object('attempt_number', $3, 'profile', $4))",
    )
    .bind(identity.runner_id.to_string())
    .bind(job_id.to_string())
    .bind(attempt_number)
    .bind(&profile)
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "job_claim_audit_failed",
            "Could not record Job claim.",
        )
    })?;

    tx.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "transaction_failed",
            "Could not commit Job claim.",
        )
    })?;

    let request = &payload.0;
    Ok(Json(json!({
        "runner_id": identity.runner_id,
        "job": {
            "id": job_id,
            "attempt_id": attempt.0,
            "attempt_number": attempt_number,
            "repository": repository,
            "commit_sha": commit_sha,
            "profile": profile,
            "lease_token": lease_token,
            "lease_expires_at": attempt.1,
            "lease_seconds": LEASE_SECONDS,
            "validation_plan": {
                "manifest_version": request.get("manifest_version"),
                "manifest_sha256": request.get("manifest_sha256"),
                "changed_paths": request.get("changed_paths"),
                "affected_component_keys": request.get("affected_component_keys"),
                "required_component_keys": request.get("required_component_keys"),
                "manual_gates": request.get("manual_gates")
            },
            "execution_enabled": true,
            "commands_included": false
        }
    })))
}

async fn renew_lease(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> auth::ApiResult<Json<Value>> {
    let identity = verify_signed_request(&state, &headers, &body).await?;
    let request: LeaseRequest = serde_json::from_slice(&body).map_err(|_| {
        auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_lease_request",
            "Runner lease-renewal JSON is invalid.",
        )
    })?;
    let attempt_id = Uuid::parse_str(&request.attempt_id).map_err(|_| {
        auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_attempt_id",
            "Job attempt identifier is invalid.",
        )
    })?;
    if !valid_lease_token(&request.lease_token) {
        return Err(auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_lease_token",
            "Lease token is invalid.",
        ));
    }

    let mut tx = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The database is unavailable.",
        )
    })?;
    advance_runner_sequence(&mut tx, &identity).await?;

    let renewed = sqlx::query_as::<_, (String, bool)>(
        "UPDATE ops_job_attempts attempt
         SET lease_expires_at = now() + make_interval(secs => $4),
             heartbeat_at = now(), updated_at = now()
         FROM ops_jobs job
         WHERE attempt.id = $1
           AND attempt.job_id = job.id
           AND attempt.runner_id = $2
           AND attempt.status = 'running'
           AND attempt.lease_expires_at > now()
           AND attempt.lease_token_hash = $3
         RETURNING attempt.lease_expires_at::text, (job.cancel_requested_at IS NOT NULL)",
    )
    .bind(attempt_id)
    .bind(identity.runner_id)
    .bind(auth::digest(&request.lease_token))
    .bind(LEASE_SECONDS as f64)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "lease_renew_failed",
            "Could not renew Runner lease.",
        )
    })?
    .ok_or_else(|| {
        auth::error(
            StatusCode::CONFLICT,
            "lease_not_owned_or_expired",
            "Lease is expired, revoked, or does not belong to this Runner.",
        )
    })?;

    tx.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "transaction_failed",
            "Could not commit lease renewal.",
        )
    })?;
    Ok(Json(json!({
        "status": "renewed",
        "attempt_id": attempt_id,
        "lease_expires_at": renewed.0,
        "cancel_requested": renewed.1,
        "lease_seconds": LEASE_SECONDS
    })))
}

async fn complete_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> auth::ApiResult<Json<Value>> {
    let identity = verify_signed_request(&state, &headers, &body).await?;
    let request: CompletionRequest = serde_json::from_slice(&body).map_err(|_| {
        auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_completion_request",
            "Runner completion JSON is invalid.",
        )
    })?;
    let attempt_id = Uuid::parse_str(&request.attempt_id).map_err(|_| {
        auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_attempt_id",
            "Job attempt identifier is invalid.",
        )
    })?;
    if !valid_lease_token(&request.lease_token)
        || !matches!(
            request.outcome.as_str(),
            "succeeded" | "failed" | "cancelled"
        )
        || request
            .summary
            .as_ref()
            .is_some_and(|summary| summary.len() > 500 || summary.chars().any(char::is_control))
        || request
            .failure_code
            .as_ref()
            .is_some_and(|code| !valid_failure_code(code))
        || (request.outcome == "succeeded" && request.exit_code != Some(0))
        || (request.outcome == "failed"
            && (request.exit_code.is_none_or(|code| code == 0) || request.failure_code.is_none()))
    {
        return Err(auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_runner_completion",
            "Runner completion must contain a valid outcome, matching exit code and a bounded failure code/summary.",
        ));
    }

    let mut tx = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The database is unavailable.",
        )
    })?;
    advance_runner_sequence(&mut tx, &identity).await?;

    let current = sqlx::query_as::<_, (Uuid, Uuid, i32, i16, bool, Vec<u8>)>(
        "SELECT attempt.job_id, attempt.runner_id, attempt.attempt_number, job.max_attempts,
                (job.cancel_requested_at IS NOT NULL), attempt.lease_token_hash
         FROM ops_job_attempts attempt
         JOIN ops_jobs job ON job.id = attempt.job_id
         WHERE attempt.id = $1
           AND attempt.status = 'running'
           AND attempt.lease_expires_at > now()
         FOR UPDATE OF attempt, job",
    )
    .bind(attempt_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "attempt_read_failed",
            "Could not validate active Job attempt.",
        )
    })?
    .ok_or_else(|| {
        auth::error(
            StatusCode::CONFLICT,
            "attempt_not_active",
            "Job attempt is no longer active or its lease has expired.",
        )
    })?;

    if current.1 != identity.runner_id || current.5 != auth::digest(&request.lease_token) {
        return Err(auth::error(
            StatusCode::FORBIDDEN,
            "attempt_lease_mismatch",
            "This Runner does not own the requested Job lease.",
        ));
    }

    let outcome = if current.4 {
        "cancelled"
    } else {
        request.outcome.as_str()
    };
    let failure_code = if outcome == "failed" {
        request.failure_code.as_deref()
    } else {
        None
    };
    let evidence = json!({
        "runner_id": identity.runner_id,
        "outcome": outcome,
        "summary": request.summary,
        "reported_exit_code": request.exit_code
    });

    sqlx::query(
        "UPDATE ops_job_attempts
         SET status = $2, finished_at = now(), exit_code = $3, failure_code = $4,
             evidence = $5, lease_owner = NULL, lease_token_hash = NULL,
             lease_expires_at = NULL, updated_at = now()
         WHERE id = $1",
    )
    .bind(attempt_id)
    .bind(outcome)
    .bind(request.exit_code)
    .bind(failure_code)
    .bind(SqlJson(evidence))
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "attempt_completion_failed",
            "Could not persist Runner attempt result.",
        )
    })?;

    let (job_status, retry_scheduled) = match outcome {
        "succeeded" => ("succeeded", false),
        "cancelled" => ("cancelled", false),
        _ if current.2 < i32::from(current.3) => ("queued", true),
        _ => ("failed", false),
    };
    sqlx::query(
        "UPDATE ops_jobs
         SET status = $2,
             retry_count = retry_count + CASE WHEN $3 THEN 1 ELSE 0 END,
             next_attempt_at = CASE WHEN $3 THEN now() + interval '30 seconds' ELSE next_attempt_at END,
             finished_at = CASE WHEN $2 IN ('succeeded', 'cancelled', 'failed') THEN now() ELSE NULL END,
             failure_code = $4, updated_at = now()
         WHERE id = $1",
    )
    .bind(current.0)
    .bind(job_status)
    .bind(retry_scheduled)
    .bind(failure_code)
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(StatusCode::SERVICE_UNAVAILABLE, "job_completion_failed", "Could not transition Job after Runner completion.")
    })?;

    sqlx::query(
        "UPDATE ops_runners
         SET runner_state = CASE
            WHEN runner_state = 'draining' THEN 'draining'
            WHEN status = 'active' AND (
                SELECT COUNT(*) FROM ops_job_attempts
                WHERE runner_id = $1 AND status = 'running'
                  AND lease_expires_at > now()
            ) > 0 THEN 'busy'
            ELSE 'ready'
         END
         WHERE id = $1 AND status = 'active'",
    )
    .bind(identity.runner_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "runner_state_update_failed",
            "Could not update Runner state after completion.",
        )
    })?;

    sqlx::query(
        "INSERT INTO ops_audit_events (
            actor_type, actor_id, action, target_type, target_id, outcome, metadata
         )
         VALUES ('runner', $1, 'job.complete', 'job', $2, $3,
                 jsonb_build_object('attempt_number', $4, 'retry_scheduled', $5, 'failure_code', $6))",
    )
    .bind(identity.runner_id.to_string())
    .bind(current.0.to_string())
    .bind(job_status)
    .bind(current.2)
    .bind(retry_scheduled)
    .bind(failure_code)
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        auth::error(StatusCode::SERVICE_UNAVAILABLE, "job_completion_audit_failed", "Could not record Runner completion.")
    })?;

    tx.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "transaction_failed",
            "Could not commit Runner completion.",
        )
    })?;
    Ok(Json(json!({
        "job_id": current.0,
        "attempt_id": attempt_id,
        "status": job_status,
        "retry_scheduled": retry_scheduled,
        "execution_enabled": true
    })))
}

#[cfg(test)]
mod tests {
    use super::{
        next_runner_state, signing_message, valid_failure_code, valid_lease_token, valid_profiles,
        valid_runner_name,
    };
    use ed25519_dalek::{Signer, SigningKey};
    use uuid::Uuid;

    #[test]
    fn runner_signature_is_bound_to_identity_sequence_and_exact_body() {
        let key = SigningKey::from_bytes(&[77_u8; 32]);
        let runner_id = Uuid::from_u128(7);
        let body = br#"{"state":"ready"}"#;
        let message = signing_message(runner_id, 1, body);
        let signature = key.sign(&message);
        assert!(
            key.verifying_key()
                .verify_strict(&message, &signature)
                .is_ok()
        );
        assert!(
            key.verifying_key()
                .verify_strict(&signing_message(runner_id, 2, body), &signature)
                .is_err()
        );
        assert!(
            key.verifying_key()
                .verify_strict(&signing_message(Uuid::from_u128(8), 1, body), &signature)
                .is_err()
        );
        assert!(
            key.verifying_key()
                .verify_strict(
                    &signing_message(runner_id, 1, br#"{"state":"busy"}"#),
                    &signature
                )
                .is_err()
        );
    }

    #[test]
    fn drain_request_takes_precedence_over_active_work() {
        assert_eq!(next_runner_state("draining", true), "draining");
        assert_eq!(next_runner_state("ready", true), "busy");
        assert_eq!(next_runner_state("ready", false), "ready");
        assert_eq!(next_runner_state("busy", false), "busy");
    }

    #[test]
    fn runner_profiles_are_narrow_and_duplicate_free() {
        assert!(valid_profiles(&["quick".to_owned()]));
        assert!(valid_profiles(&["quick".to_owned(), "full".to_owned()]));
        assert!(!valid_profiles(&[]));
        assert!(!valid_profiles(&["integration".to_owned()]));
        assert!(!valid_profiles(&["quick".to_owned(), "quick".to_owned()]));
    }

    #[test]
    fn runner_names_and_lease_tokens_are_bounded() {
        assert!(valid_runner_name("redlab-quick-01"));
        assert!(!valid_runner_name("../redlab"));
        assert!(!valid_runner_name(".hidden"));
        assert!(valid_lease_token(&"a".repeat(64)));
        assert!(!valid_lease_token("short"));
        assert!(valid_failure_code("test_failed"));
        assert!(!valid_failure_code("Failure with spaces"));
    }
}
