use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::types::Json as SqlJson;
use uuid::Uuid;

use crate::{
    AppState,
    auth::{ApiResult, authenticate, digest, error, new_secret, require_any_role},
};

#[derive(Deserialize)]
struct EnrollmentTokenRequest {
    host_name: String,
}

#[derive(Deserialize)]
struct EnrollmentRequest {
    enrollment_token: String,
    host_name: String,
    hostname: String,
    platform: String,
    architecture: String,
    agent_version: String,
    public_key_base64: String,
}

#[derive(Deserialize)]
struct HeartbeatPayload {
    sequence: i64,
    #[serde(default)]
    agent_version: Option<String>,
    #[serde(default)]
    metrics: Value,
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/hosts", get(list_hosts))
        .route(
            "/api/v1/hosts/enrollment-tokens",
            post(create_enrollment_token),
        )
        .route("/api/v1/agents/enroll", post(enroll_agent))
        .route("/api/v1/agents/heartbeat", post(heartbeat))
}

async fn create_enrollment_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<EnrollmentTokenRequest>,
) -> ApiResult<Json<Value>> {
    let actor = authenticate(&headers, &state.pool).await?;
    require_any_role(&actor, &["owner", "admin", "operator"])?;

    let host_name = input.host_name.trim();
    if host_name.is_empty() || host_name.len() > 120 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_host_name",
            "Host name must contain 1 to 120 characters.",
        ));
    }

    let token = new_secret();
    let mut tx = state.pool.begin().await.map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The database is unavailable.",
        )
    })?;

    let result = sqlx::query_as::<_, (Uuid, String)>(
        "INSERT INTO ops_agent_enrollment_tokens (token_hash, host_name, expires_at, created_by)
         VALUES ($1, $2, now() + interval '15 minutes', $3)
         RETURNING id, expires_at::text",
    )
    .bind(digest(&token))
    .bind(host_name)
    .bind(actor.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "enrollment_token_failed",
            "Could not create the enrolment token.",
        )
    })?;

    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type, actor_id, action, target_type, target_id, outcome)
         VALUES ('user', $1, 'agent.enrollment_token.create', 'host', $2, 'success')",
    )
    .bind(actor.user_id.to_string())
    .bind(host_name)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "audit_write_failed", "Could not record the token creation event."))?;

    tx.commit().await.map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "transaction_failed",
            "Could not commit the enrolment token.",
        )
    })?;

    Ok(Json(json!({
        "id": result.0,
        "host_name": host_name,
        "enrollment_token": token,
        "expires_at": result.1,
        "expires_in_seconds": 900,
        "usage": "Use this token once with POST /api/v1/agents/enroll. The plaintext token is not stored and cannot be retrieved again."
    })))
}

async fn enroll_agent(
    State(state): State<AppState>,
    Json(input): Json<EnrollmentRequest>,
) -> ApiResult<Json<Value>> {
    let host_name = input.host_name.trim();
    let hostname = input.hostname.trim();
    let platform = input.platform.trim();
    let architecture = input.architecture.trim();
    let agent_version = input.agent_version.trim();

    if host_name.is_empty()
        || host_name.len() > 120
        || hostname.is_empty()
        || hostname.len() > 255
        || platform.is_empty()
        || platform.len() > 80
        || architecture.is_empty()
        || architecture.len() > 80
        || agent_version.is_empty()
        || agent_version.len() > 80
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_agent_identity",
            "Host, platform, architecture, and agent version fields are required and must be within their size limits.",
        ));
    }

    let public_key = STANDARD
        .decode(input.public_key_base64.trim())
        .map_err(|_| {
            error(
                StatusCode::BAD_REQUEST,
                "invalid_public_key",
                "The Agent public key must be valid Base64.",
            )
        })?;
    if public_key.len() != 32 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_public_key",
            "An Ed25519 public key must contain 32 bytes.",
        ));
    }
    let public_key_bytes: [u8; 32] = public_key.as_slice().try_into().map_err(|_| {
        error(
            StatusCode::BAD_REQUEST,
            "invalid_public_key",
            "The Ed25519 public key is malformed.",
        )
    })?;
    VerifyingKey::from_bytes(&public_key_bytes).map_err(|_| {
        error(
            StatusCode::BAD_REQUEST,
            "invalid_public_key",
            "The Ed25519 public key is invalid.",
        )
    })?;

    let mut tx = state.pool.begin().await.map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The database is unavailable.",
        )
    })?;

    let token_id = sqlx::query_scalar::<_, Uuid>(
        "SELECT id
         FROM ops_agent_enrollment_tokens
         WHERE token_hash = $1
           AND host_name = $2
           AND consumed_at IS NULL
           AND expires_at > now()
         FOR UPDATE",
    )
    .bind(digest(&input.enrollment_token))
    .bind(host_name)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "Could not validate the enrolment token.",
        )
    })?
    .ok_or_else(|| {
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_enrollment_token",
            "The enrolment token is invalid, expired, or already used.",
        )
    })?;

    let host_exists =
        sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM ops_hosts WHERE name = $1)")
            .bind(host_name)
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| {
                error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "database_error",
                    "Could not inspect host inventory.",
                )
            })?;

    if host_exists {
        return Err(error(
            StatusCode::CONFLICT,
            "host_already_registered",
            "A host with this inventory name already exists.",
        ));
    }

    let host_id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO ops_hosts (name, hostname, platform, architecture, status)
         VALUES ($1, $2, $3, $4, 'pending')
         RETURNING id",
    )
    .bind(host_name)
    .bind(hostname)
    .bind(platform)
    .bind(architecture)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "host_registration_failed",
            "Could not register the host.",
        )
    })?;

    let agent_id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO ops_agents (host_id, agent_version, public_key, status)
         VALUES ($1, $2, $3, 'active')
         RETURNING id",
    )
    .bind(host_id)
    .bind(agent_version)
    .bind(public_key)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "agent_registration_failed",
            "Could not register the Agent.",
        )
    })?;

    sqlx::query("UPDATE ops_agent_enrollment_tokens SET consumed_at = now() WHERE id = $1")
        .bind(token_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "token_consume_failed",
                "Could not consume the enrolment token.",
            )
        })?;

    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type, actor_id, action, target_type, target_id, outcome)
         VALUES ('agent', $1, 'agent.enroll', 'host', $2, 'success')",
    )
    .bind(agent_id.to_string())
    .bind(host_id.to_string())
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "audit_write_failed", "Could not record the Agent registration."))?;

    tx.commit().await.map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "transaction_failed",
            "Could not commit Agent registration.",
        )
    })?;

    Ok(Json(json!({
        "status": "enrolled",
        "host_id": host_id,
        "agent_id": agent_id,
        "agent_status": "active",
        "heartbeat_endpoint": "/api/v1/agents/heartbeat",
        "signature_algorithm": "Ed25519",
        "signature_input": "Domain separator line + Agent UUID line + exact raw HTTP request body bytes."
    })))
}

async fn heartbeat(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    if body.is_empty() || body.len() > 65_536 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_heartbeat_size",
            "Heartbeat body must contain between 1 byte and 64 KiB.",
        ));
    }

    let agent_id = headers
        .get("x-ops-agent-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or_else(|| {
            error(
                StatusCode::UNAUTHORIZED,
                "invalid_agent_identity",
                "A valid x-ops-agent-id header is required.",
            )
        })?;

    let signature_bytes = headers
        .get("x-ops-signature")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| STANDARD.decode(value).ok())
        .ok_or_else(|| {
            error(
                StatusCode::UNAUTHORIZED,
                "invalid_agent_signature",
                "A Base64 Ed25519 signature is required.",
            )
        })?;

    let payload: HeartbeatPayload = serde_json::from_slice(&body).map_err(|_| {
        error(
            StatusCode::BAD_REQUEST,
            "invalid_heartbeat_payload",
            "Heartbeat must be valid JSON with a positive sequence number.",
        )
    })?;
    if payload.sequence <= 0 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid_heartbeat_sequence",
            "Heartbeat sequence must be a positive integer.",
        ));
    }

    let public_key = sqlx::query_scalar::<_, Vec<u8>>(
        "SELECT public_key FROM ops_agents WHERE id = $1 AND status = 'active'",
    )
    .bind(agent_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "Could not load Agent credentials.",
        )
    })?
    .ok_or_else(|| {
        error(
            StatusCode::UNAUTHORIZED,
            "unknown_agent",
            "The Agent is unknown or revoked.",
        )
    })?;

    let key_bytes: [u8; 32] = public_key.as_slice().try_into().map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "invalid_agent_key",
            "The stored Agent public key is invalid.",
        )
    })?;
    let verifying_key = VerifyingKey::from_bytes(&key_bytes).map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "invalid_agent_key",
            "The stored Agent public key is invalid.",
        )
    })?;
    let signature = Signature::from_slice(&signature_bytes).map_err(|_| {
        error(
            StatusCode::UNAUTHORIZED,
            "invalid_agent_signature",
            "The Agent signature is malformed.",
        )
    })?;

    let signing_message = heartbeat_signing_message(agent_id, &body);
    verifying_key
        .verify_strict(&signing_message, &signature)
        .map_err(|_| {
            error(
                StatusCode::UNAUTHORIZED,
                "invalid_agent_signature",
                "Heartbeat signature verification failed.",
            )
        })?;

    let mut tx = state.pool.begin().await.map_err(|_| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The database is unavailable.",
        )
    })?;

    let host_id = sqlx::query_scalar::<_, Uuid>(
        "UPDATE ops_agents
         SET last_seen_at = now(), last_sequence = $2,
             agent_version = COALESCE($3, agent_version)
         WHERE id = $1 AND status = 'active' AND last_sequence < $2
         RETURNING host_id",
    )
    .bind(agent_id)
    .bind(payload.sequence)
    .bind(payload.agent_version.as_deref())
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "Could not update Agent heartbeat state.",
        )
    })?
    .ok_or_else(|| {
        error(
            StatusCode::CONFLICT,
            "heartbeat_replayed",
            "Heartbeat sequence was already accepted or is older than the last accepted sequence.",
        )
    })?;

    sqlx::query(
        "UPDATE ops_hosts SET status = 'online', last_heartbeat_at = now(), updated_at = now()
         WHERE id = $1",
    )
    .bind(host_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database_error",
            "Could not update host heartbeat state.",
        )
    })?;

    sqlx::query(
        "INSERT INTO ops_host_heartbeats (agent_id, sequence, payload)
         VALUES ($1, $2, $3)",
    )
    .bind(agent_id)
    .bind(payload.sequence)
    .bind(SqlJson(payload.metrics))
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "heartbeat_persist_failed",
            "Could not persist heartbeat telemetry.",
        )
    })?;

    tx.commit().await.map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "transaction_failed",
            "Could not commit heartbeat.",
        )
    })?;

    Ok(Json(json!({
        "status": "accepted",
        "agent_id": agent_id,
        "host_id": host_id,
        "sequence": payload.sequence
    })))
}

async fn list_hosts(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let _viewer = authenticate(&headers, &state.pool).await?;

    let hosts = sqlx::query_scalar::<_, SqlJson<Value>>(
        "SELECT COALESCE(
            json_agg(json_build_object(
                'id', h.id,
                'name', h.name,
                'hostname', h.hostname,
                'platform', h.platform,
                'architecture', h.architecture,
                'status', h.status,
                'last_heartbeat_at', h.last_heartbeat_at,
                'last_heartbeat', (
                    SELECT json_build_object(
                        'sequence', hb.sequence,
                        'received_at', hb.received_at,
                        'metrics', hb.payload
                    )
                    FROM ops_host_heartbeats hb
                    JOIN ops_agents active_agent
                      ON active_agent.id = hb.agent_id
                     AND active_agent.host_id = h.id
                     AND active_agent.status = 'active'
                    ORDER BY hb.received_at DESC
                    LIMIT 1
                ),
                'freshness', CASE
                    WHEN h.last_heartbeat_at IS NULL THEN 'never'
                    WHEN h.last_heartbeat_at > now() - interval '90 seconds' THEN 'fresh'
                    WHEN h.last_heartbeat_at > now() - interval '5 minutes' THEN 'delayed'
                    ELSE 'stale'
                END,
                'agent_count', h.agent_count,
                'labels', h.labels,
                'capacity', h.capacity
            ) ORDER BY h.name),
            '[]'::json
        )
        FROM (
            SELECT h.*,
                (SELECT COUNT(*) FROM ops_agents a WHERE a.host_id = h.id AND a.status = 'active') AS agent_count
            FROM ops_hosts h
        ) h",
    )
    .fetch_one(&state.pool)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "inventory_query_failed", "Could not load host inventory."))?;

    Ok(Json(hosts.0))
}

fn heartbeat_signing_message(agent_id: Uuid, body: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(body.len() + 64);
    message.extend_from_slice(b"chetap-ops-agent-heartbeat-v1\n");
    message.extend_from_slice(agent_id.to_string().as_bytes());
    message.push(b'\n');
    message.extend_from_slice(body);
    message
}

#[cfg(test)]
mod tests {
    use super::heartbeat_signing_message;
    use ed25519_dalek::{Signer, SigningKey};
    use uuid::Uuid;

    #[test]
    fn heartbeat_signature_is_bound_to_agent_identity_and_exact_body() {
        let signing_key = SigningKey::from_bytes(&[42_u8; 32]);
        let agent_id = Uuid::from_u128(1);
        let body = br#"{"sequence":1}"#;
        let message = heartbeat_signing_message(agent_id, body);
        let mut expected_message = b"chetap-ops-agent-heartbeat-v1\n".to_vec();
        expected_message.extend_from_slice(agent_id.to_string().as_bytes());
        expected_message.push(b'\n');
        expected_message.extend_from_slice(body);
        assert_eq!(message, expected_message);

        let signature = signing_key.sign(&message);

        assert!(
            signing_key
                .verifying_key()
                .verify_strict(&message, &signature)
                .is_ok()
        );

        let other_agent_message = heartbeat_signing_message(Uuid::from_u128(2), body);
        assert!(
            signing_key
                .verifying_key()
                .verify_strict(&other_agent_message, &signature)
                .is_err()
        );

        let changed_body = heartbeat_signing_message(agent_id, br#"{"sequence":2}"#);
        assert!(
            signing_key
                .verifying_key()
                .verify_strict(&changed_body, &signature)
                .is_err()
        );
    }
}
