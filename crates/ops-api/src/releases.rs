use crate::{
    AppState, auth,
    components::{self, DeliverySpec},
    deployer::{self, BrokerRequest, BrokerResponse},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::types::Json as SqlJson;
use std::{collections::BTreeMap, time::Duration};
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;
const REPOSITORY: &str = "erfankasraie/Chetap-print-server";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArtifactAttestation {
    repository_full_name: String,
    release_unit: String,
    artifact_key: String,
    image_id: String,
    source_commit_sha: String,
    manifest_version: String,
    manifest_sha256: String,
    validation_status: String,
    validation_run_url: String,
    signature: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OperationRequest {
    operation: String,
    repository_full_name: String,
    release_unit: String,
    artifact_id: Option<Uuid>,
    reason: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReconcileRequest {
    release_unit: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RejectRequest {
    reason: String,
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/releases", get(list_releases))
        .route("/api/v1/releases/artifacts", post(register_artifact))
        .route("/api/v1/releases/operations", post(request_operation))
        .route(
            "/api/v1/releases/operations/{id}/approve",
            post(approve_operation),
        )
        .route(
            "/api/v1/releases/operations/{id}/reject",
            post(reject_operation),
        )
        .route("/api/v1/releases/reconcile", post(reconcile_release))
}
fn valid_sha(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64)
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn valid_image(s: &str) -> bool {
    s.strip_prefix("sha256:").is_some_and(|h| {
        h.len() == 64
            && h.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}
fn valid_reason(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 500 && !s.contains('\0')
}
fn same_target(a: &DeliverySpec, b: &DeliverySpec) -> bool {
    a.release_unit == b.release_unit
        && a.artifact_key == b.artifact_key
        && a.strategy == b.strategy
        && a.compose_files == b.compose_files
        && a.services == b.services
        && a.compose_profiles == b.compose_profiles
        && a.rollback_mode == b.rollback_mode
}
fn find_delivery(repo: &str, unit: &str) -> Result<DeliverySpec, &'static str> {
    let manifest = components::builtin_manifest().map_err(|_| "manifest_invalid")?;
    let repository = manifest
        .repositories
        .iter()
        .find(|r| r.full_name == repo)
        .ok_or("repository_not_declared")?;
    let mut found: Option<DeliverySpec> = None;
    let mut production_component = false;
    for component in &repository.components {
        if let Some(spec) = &component.delivery {
            if spec.release_unit == unit {
                if found
                    .as_ref()
                    .is_some_and(|previous| !same_target(previous, spec))
                {
                    return Err("release_unit_metadata_conflict");
                }
                if found.is_none() {
                    found = Some(spec.clone());
                }
                production_component |= component.operational_status == "production_service";
            }
        }
    }
    let spec = found.ok_or("release_unit_not_declared")?;
    if !production_component
        || spec.strategy != "compose_service"
        || spec.rollback_mode != "image_digest"
        || spec.services.len() != 1
        || spec.compose_files.is_empty()
    {
        return Err("release_unit_not_eligible");
    }
    Ok(spec)
}
fn attestation_message(a: &ArtifactAttestation) -> Vec<u8> {
    [
        "chetap-ops-artifact-v1",
        a.repository_full_name.as_str(),
        a.release_unit.as_str(),
        a.artifact_key.as_str(),
        a.image_id.as_str(),
        a.source_commit_sha.as_str(),
        a.manifest_version.as_str(),
        a.manifest_sha256.as_str(),
        a.validation_status.as_str(),
        a.validation_run_url.as_str(),
    ]
    .join("\n")
    .into_bytes()
}
fn decode_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}
fn verify_attestation(a: &ArtifactAttestation) -> Result<String, &'static str> {
    let secret = std::env::var("OPS_ARTIFACT_ATTESTATION_SECRET")
        .map_err(|_| "attestation_verification_unconfigured")?;
    if secret.len() < 32 || secret.len() > 256 {
        return Err("attestation_verification_unconfigured");
    }
    let signature = decode_hex(&a.signature).ok_or("invalid_attestation_signature")?;
    if signature.len() != 32 || a.signature.len() != 64 {
        return Err("invalid_attestation_signature");
    }
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|_| "attestation_verification_unconfigured")?;
    let message = attestation_message(a);
    mac.update(&message);
    mac.verify_slice(&signature)
        .map_err(|_| "invalid_attestation_signature")?;
    Ok(format!("{:x}", Sha256::digest(message)))
}
fn bad(code: &'static str, msg: &'static str) -> auth::ApiError {
    auth::error(StatusCode::BAD_REQUEST, code, msg)
}
fn unavailable(code: &'static str, msg: &'static str) -> auth::ApiError {
    auth::error(StatusCode::SERVICE_UNAVAILABLE, code, msg)
}
fn conflict(code: &'static str, msg: &'static str) -> auth::ApiError {
    auth::error(StatusCode::CONFLICT, code, msg)
}
async fn repository_id(pool: &sqlx::PgPool) -> auth::ApiResult<Uuid> {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM ops_repositories WHERE provider = 'github' AND full_name = $1 AND available = true",
    ).bind(REPOSITORY).fetch_optional(pool).await
        .map_err(|_| unavailable("repository_inventory_unavailable", "Could not read verified repository inventory."))?
        .ok_or_else(|| conflict("repository_not_verified", "The source repository is not in the verified GitHub inventory."))
}
fn verify_broker_target(
    response: &BrokerResponse,
    delivery: &DeliverySpec,
) -> auth::ApiResult<()> {
    let expected_service = delivery.services.first().map(String::as_str);
    if response.release_unit.as_deref() != Some(delivery.release_unit.as_str())
        || response.service.as_deref() != expected_service
    {
        return Err(conflict(
            "broker_target_mismatch",
            "The host broker target does not match the reviewed component delivery manifest.",
        ));
    }
    if !response.ok {
        return Err(conflict(
            "release_preflight_failed",
            "The restricted Docker broker rejected the deployment preflight.",
        ));
    }
    Ok(())
}

fn broker_current(
    response: &BrokerResponse,
    delivery: &DeliverySpec,
) -> auth::ApiResult<String> {
    verify_broker_target(response, delivery)?;
    response.current_image_id.clone().ok_or_else(|| {
        conflict(
            "release_state_unavailable",
            "The broker did not return an immutable current image ID.",
        )
    })
}
async fn list_releases(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> auth::ApiResult<Json<Value>> {
    let _viewer = auth::authenticate(&headers, &state.pool).await?;
    let manifest = components::builtin_manifest().map_err(|_| {
        auth::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "manifest_invalid",
            "The component manifest is invalid.",
        )
    })?;
    let executor_available = deployer::is_available().await;
    let mut unique: BTreeMap<String, (DeliverySpec, String)> = BTreeMap::new();
    for repo in manifest
        .repositories
        .iter()
        .filter(|r| r.full_name == REPOSITORY)
    {
        for component in &repo.components {
            if component.operational_status != "production_service" {
                continue;
            }
            if let Some(d) = &component.delivery {
                unique
                    .entry(d.release_unit.clone())
                    .or_insert((d.clone(), component.key.clone()));
            }
        }
    }
    let repo_id = repository_id(&state.pool).await.ok();
    let mut targets = Vec::new();
    for (unit, (d, component_key)) in unique {
        let state_row = if let Some(id) = repo_id {
            sqlx::query_as::<_, (Option<String>, Option<String>, Option<Uuid>, Option<Uuid>, String)>(
                "SELECT current_image_id, previous_image_id, current_artifact_id, previous_artifact_id, updated_at::text
                 FROM ops_release_unit_state WHERE repository_id = $1 AND release_unit = $2",
            ).bind(id).bind(&unit).fetch_optional(&state.pool).await
                .map_err(|_| unavailable("release_state_unavailable", "Could not read release state."))?
        } else {
            None
        };
        let observed = if executor_available {
            deployer::call(
                BrokerRequest::for_unit("inspect", &unit),
                Duration::from_secs(20),
            )
            .await
            .ok()
            .filter(|r| {
                r.ok
                    && r.release_unit.as_deref() == Some(unit.as_str())
                    && r.service.as_deref() == d.services.first().map(String::as_str)
            })
        } else {
            None
        };
        targets.push(json!({
            "repository_full_name": REPOSITORY, "component_key": component_key,
            "release_unit": unit, "artifact_key": d.artifact_key, "strategy": d.strategy,
            "compose_files": d.compose_files, "services": d.services, "compose_profiles": d.compose_profiles,
            "broker_target_ready": observed.is_some(),
            "observed_image_id": observed.as_ref().and_then(|r| r.current_image_id.clone()),
            "observed_state": observed.as_ref().and_then(|r| r.state.clone()),
            "observed_health": observed.as_ref().and_then(|r| r.health.clone()),
            "current_image_id": state_row.as_ref().and_then(|r| r.0.clone()),
            "previous_image_id": state_row.as_ref().and_then(|r| r.1.clone()),
            "current_artifact_id": state_row.as_ref().and_then(|r| r.2),
            "previous_artifact_id": state_row.as_ref().and_then(|r| r.3),
            "state_updated_at": state_row.as_ref().map(|r| r.4.clone())
        }));
    }
    let artifacts = sqlx::query_scalar::<_, SqlJson<Value>>(
        "SELECT COALESCE(json_agg(item ORDER BY item->>'registered_at' DESC), '[]'::json)
         FROM (SELECT json_build_object(
             'id', a.id, 'repository_full_name', r.full_name, 'release_unit', a.release_unit,
             'artifact_key', a.artifact_key, 'image_id', a.image_id, 'source_commit_sha', a.source_commit_sha,
             'manifest_version', a.manifest_version, 'validation_run_url', a.validation_run_url,
             'registered_at', a.registered_at
         ) AS item FROM ops_release_artifacts a
         JOIN ops_repositories r ON r.id = a.repository_id
         WHERE r.full_name = $1 ORDER BY a.registered_at DESC LIMIT 50) recent",
    ).bind(REPOSITORY).fetch_one(&state.pool).await
        .map_err(|_| unavailable("release_artifacts_unavailable", "Could not read verified artifacts."))?;
    let operations = sqlx::query_scalar::<_, SqlJson<Value>>(
        "SELECT COALESCE(json_agg(item ORDER BY item->>'created_at' DESC), '[]'::json)
         FROM (SELECT json_build_object(
             'id', o.id, 'release_unit', o.release_unit, 'operation', o.operation,
             'target_image_id', o.target_image_id, 'expected_current_image_id', o.expected_current_image_id,
             'status', o.status, 'reason', o.reason, 'result_code', o.result_code,
             'result_summary', o.result_summary, 'requested_by', o.requested_by,
             'approved_by', o.approved_by, 'created_at', o.created_at,
             'approved_at', o.approved_at, 'finished_at', o.finished_at
         ) AS item FROM ops_release_operations o
         JOIN ops_repositories r ON r.id = o.repository_id
         WHERE r.full_name = $1 ORDER BY o.created_at DESC LIMIT 50) recent",
    ).bind(REPOSITORY).fetch_one(&state.pool).await
        .map_err(|_| unavailable("release_operations_unavailable", "Could not read release history."))?;
    Ok(Json(json!({
        "executor": { "configured": executor_available, "available": executor_available },
        "targets": targets, "artifacts": artifacts.0, "operations": operations.0
    })))
}
async fn register_artifact(
    State(state): State<AppState>,
    Json(a): Json<ArtifactAttestation>,
) -> auth::ApiResult<(StatusCode, Json<Value>)> {
    let expected_prefix = format!("https://github.com/{REPOSITORY}/actions/runs/");
    if a.repository_full_name != REPOSITORY
        || a.release_unit.is_empty()
        || a.artifact_key.is_empty()
        || !valid_image(&a.image_id)
        || !valid_sha(&a.source_commit_sha)
        || a.validation_status != "passed"
        || a.validation_run_url.len() > 1024
        || !a.validation_run_url.starts_with(&expected_prefix)
        || a.validation_run_url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(bad(
            "invalid_artifact_attestation",
            "Artifact attestation fields are invalid.",
        ));
    }
    let manifest = components::builtin_manifest().map_err(|_| {
        auth::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "manifest_invalid",
            "The component manifest is invalid.",
        )
    })?;
    if a.manifest_version != manifest.manifest_version
        || a.manifest_sha256 != components::builtin_manifest_digest()
    {
        return Err(conflict(
            "manifest_mismatch",
            "Artifact was produced against a different component manifest.",
        ));
    }
    let delivery = find_delivery(&a.repository_full_name, &a.release_unit).map_err(|code| {
        bad(
            code,
            "The selected release unit is not an eligible production target.",
        )
    })?;
    if delivery.artifact_key != a.artifact_key {
        return Err(conflict(
            "artifact_key_mismatch",
            "The artifact key does not match the component manifest.",
        ));
    }
    let attestation_hash = verify_attestation(&a).map_err(|code| {
        auth::error(
            if code == "attestation_verification_unconfigured" {
                StatusCode::SERVICE_UNAVAILABLE
            } else {
                StatusCode::UNAUTHORIZED
            },
            code,
            "The artifact attestation could not be verified.",
        )
    })?;
    let repo_id = repository_id(&state.pool).await?;
    let broker = deployer::call(
        BrokerRequest::verify(&a.release_unit, &a.image_id),
        Duration::from_secs(20),
    )
    .await
    .map_err(|_| {
        unavailable(
            "deployer_unavailable",
            "The restricted Docker broker is unavailable.",
        )
    })?;
    verify_broker_target(&broker, &delivery)?;
    if !broker.ok {
        return Err(conflict(
            "artifact_image_not_found",
            "The attested image is not present on the production Docker host.",
        ));
    }
    let id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO ops_release_artifacts (
            repository_id, release_unit, artifact_key, image_id, source_commit_sha,
            manifest_version, manifest_sha256, validation_run_url, validation_status, attestation_sha256
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'passed',$9)
         ON CONFLICT (repository_id, release_unit, image_id) DO UPDATE
            SET attestation_sha256 = EXCLUDED.attestation_sha256
          WHERE ops_release_artifacts.artifact_key = EXCLUDED.artifact_key
            AND ops_release_artifacts.source_commit_sha = EXCLUDED.source_commit_sha
            AND ops_release_artifacts.manifest_version = EXCLUDED.manifest_version
            AND ops_release_artifacts.manifest_sha256 = EXCLUDED.manifest_sha256
            AND ops_release_artifacts.validation_run_url = EXCLUDED.validation_run_url
         RETURNING id",
    ).bind(repo_id).bind(&a.release_unit).bind(&a.artifact_key).bind(&a.image_id)
        .bind(&a.source_commit_sha).bind(&a.manifest_version).bind(&a.manifest_sha256)
        .bind(&a.validation_run_url).bind(attestation_hash).fetch_optional(&state.pool).await
        .map_err(|_| conflict("artifact_registration_failed", "Could not register the verified artifact."))?
        .ok_or_else(|| conflict("artifact_identity_conflict", "This image ID is already registered with different build evidence."))?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id, "release_unit": a.release_unit, "image_id": a.image_id, "validation_status": "passed"
        })),
    ))
}
async fn request_operation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(a): Json<OperationRequest>,
) -> auth::ApiResult<(StatusCode, Json<Value>)> {
    let actor = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&actor, &["owner", "admin", "operator"])?;
    if a.repository_full_name != REPOSITORY
        || !matches!(a.operation.as_str(), "promote" | "rollback")
        || a.reason
            .as_deref()
            .is_some_and(|s| s.len() > 500 || s.contains('\0'))
    {
        return Err(bad(
            "invalid_release_operation",
            "Release operation request is invalid.",
        ));
    }
    let delivery = find_delivery(&a.repository_full_name, &a.release_unit).map_err(|code| {
        bad(
            code,
            "The release unit is not eligible for production deployment.",
        )
    })?;
    let service = delivery.services.first().cloned().ok_or_else(|| {
        bad(
            "release_target_missing",
            "Release unit has no Compose service.",
        )
    })?;
    let repo_id = repository_id(&state.pool).await?;
    let observed = deployer::call(
        BrokerRequest::for_unit("inspect", &a.release_unit),
        Duration::from_secs(20),
    )
    .await
    .map_err(|_| {
        unavailable(
            "deployer_unavailable",
            "The restricted Docker broker is unavailable.",
        )
    })?;
    let live = broker_current(&observed, &delivery)?;
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| unavailable("database_unavailable", "Release ledger is unavailable."))?;
    let state_row =
        sqlx::query_as::<_, (Option<String>, Option<String>, Option<Uuid>, Option<Uuid>)>(
            "SELECT current_image_id, previous_image_id, current_artifact_id, previous_artifact_id
         FROM ops_release_unit_state WHERE repository_id = $1 AND release_unit = $2 FOR UPDATE",
        )
        .bind(repo_id)
        .bind(&a.release_unit)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| unavailable("release_state_unavailable", "Could not lock release state."))?;
    let (current, previous, _current_artifact, previous_artifact) = match state_row {
        Some((Some(c), p, ca, pa)) => {
            if c != live {
                return Err(conflict(
                    "deployment_drift_detected",
                    "Running Compose image differs from the ledger. Reconcile before proceeding.",
                ));
            }
            (c, p, ca, pa)
        }
        Some((None, _, _, _)) => {
            return Err(conflict(
                "release_state_unknown",
                "Release state is unknown. Reconcile before proceeding.",
            ));
        }
        None => {
            sqlx::query("INSERT INTO ops_release_unit_state (repository_id, release_unit, artifact_key, service, current_image_id) VALUES ($1,$2,$3,$4,$5)")
                .bind(repo_id).bind(&a.release_unit).bind(&delivery.artifact_key).bind(&service).bind(&live)
                .execute(&mut *tx).await.map_err(|_| unavailable("release_state_initialize_failed", "Could not initialize release state."))?;
            (live.clone(), None, None, None)
        }
    };
    let (target, target_artifact) = if a.operation == "promote" {
        let artifact_id = a.artifact_id.ok_or_else(|| {
            bad(
                "artifact_required",
                "Choose a verified artifact to promote.",
            )
        })?;
        let artifact = sqlx::query_as::<_, (String, String)>(
            "SELECT image_id, artifact_key FROM ops_release_artifacts
             WHERE id = $1 AND repository_id = $2 AND release_unit = $3 AND validation_status = 'passed'",
        ).bind(artifact_id).bind(repo_id).bind(&a.release_unit).fetch_optional(&mut *tx).await
            .map_err(|_| unavailable("artifact_lookup_failed", "Could not verify selected artifact."))?
            .ok_or_else(|| conflict("artifact_not_eligible", "Selected artifact is missing or belongs to another release unit."))?;
        if artifact.1 != delivery.artifact_key {
            return Err(conflict(
                "artifact_key_mismatch",
                "Artifact key does not match the manifest.",
            ));
        }
        (artifact.0, Some(artifact_id))
    } else {
        (
            previous.ok_or_else(|| {
                conflict(
                    "rollback_unavailable",
                    "No previously known-good image is recorded.",
                )
            })?,
            previous_artifact,
        )
    };
    if target == current {
        return Err(conflict(
            "release_already_current",
            "The selected image is already running.",
        ));
    }
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ops_release_operations (id, repository_id, release_unit, operation, target_artifact_id,
            target_image_id, expected_current_image_id, requested_by, reason)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    ).bind(id).bind(repo_id).bind(&a.release_unit).bind(&a.operation).bind(target_artifact)
        .bind(&target).bind(&current).bind(actor.user_id).bind(a.reason.as_deref())
        .execute(&mut *tx).await
        .map_err(|_| conflict("release_operation_conflict", "An operation is already pending or executing for this unit."))?;
    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type, actor_id, action, target_type, target_id, outcome, metadata)
         VALUES ('user',$1,'release.operation.requested','release_operation',$2,'success',
          jsonb_build_object('release_unit',$3,'operation',$4,'target_image_id',$5,'expected_current_image_id',$6))",
    ).bind(actor.user_id.to_string()).bind(id.to_string()).bind(&a.release_unit)
        .bind(&a.operation).bind(&target).bind(&current).execute(&mut *tx).await
        .map_err(|_| unavailable("release_audit_failed", "Could not record release request."))?;
    tx.commit().await.map_err(|_| {
        unavailable(
            "release_transaction_failed",
            "Could not commit release request.",
        )
    })?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id, "release_unit": a.release_unit, "operation": a.operation,
            "target_image_id": target, "expected_current_image_id": current, "status": "pending_approval"
        })),
    ))
}
async fn approve_operation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> auth::ApiResult<Json<Value>> {
    let actor = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&actor, &["owner", "admin", "reviewer"])?;
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| unavailable("database_unavailable", "Release ledger is unavailable."))?;
    let op = sqlx::query_as::<_, (Uuid, String, String, String, String, Option<Uuid>)>(
        "SELECT repository_id, release_unit, operation, target_image_id, expected_current_image_id, requested_by
         FROM ops_release_operations WHERE id = $1 AND status = 'pending_approval' FOR UPDATE",
    ).bind(id).fetch_optional(&mut *tx).await
        .map_err(|_| unavailable("release_operation_lookup_failed", "Could not load pending release operation."))?
        .ok_or_else(|| conflict("release_operation_not_pending", "Release operation is no longer awaiting approval."))?;
    if op.5 == Some(actor.user_id) {
        return Err(auth::error(
            StatusCode::FORBIDDEN,
            "self_approval_forbidden",
            "Requester cannot approve their own release operation.",
        ));
    }
    sqlx::query("UPDATE ops_release_operations SET status='executing', approved_by=$2, approved_at=now(), updated_at=now() WHERE id=$1")
        .bind(id).bind(actor.user_id).execute(&mut *tx).await
        .map_err(|_| unavailable("release_operation_update_failed", "Could not authorize release operation."))?;
    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type,actor_id,action,target_type,target_id,outcome,metadata)
         VALUES ('user',$1,'release.operation.approved','release_operation',$2,'success',jsonb_build_object('release_unit',$3,'operation',$4))",
    ).bind(actor.user_id.to_string()).bind(id.to_string()).bind(&op.1).bind(&op.2)
        .execute(&mut *tx).await.map_err(|_| unavailable("release_audit_failed", "Could not audit release approval."))?;
    tx.commit().await.map_err(|_| {
        unavailable(
            "release_transaction_failed",
            "Could not commit release approval.",
        )
    })?;

    match deployer::call(
        BrokerRequest::apply(&op.1, &op.3, &op.4),
        Duration::from_secs(900),
    )
    .await
    {
        Ok(response) => finish_operation(&state, &actor.user_id, id, &op, response).await,
        Err(_) => finish_unknown(&state, &actor.user_id, id, &op).await,
    }
}
async fn finish_operation(
    state: &AppState,
    actor: &Uuid,
    id: Uuid,
    op: &(Uuid, String, String, String, String, Option<Uuid>),
    response: BrokerResponse,
) -> auth::ApiResult<Json<Value>> {
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| unavailable("database_unavailable", "Release ledger unavailable."))?;
    let rolled_back = response.rolled_back == Some(true);
    let rollback_failed = response.error_code.as_deref() == Some("rollback_failed");
    let succeeded = response.ok && response.current_image_id.as_deref() == Some(&op.3);
    let unknown = rollback_failed || (response.ok && !succeeded);
    let status = if unknown {
        "unknown"
    } else if succeeded {
        "succeeded"
    } else {
        "failed"
    };
    let code =
        response
            .error_code
            .as_deref()
            .unwrap_or(if succeeded { "ok" } else { "operation_failed" });
    let summary: String = response.message.chars().take(500).collect();
    let target_artifact = sqlx::query_scalar::<_, Option<Uuid>>(
        "SELECT target_artifact_id FROM ops_release_operations WHERE id=$1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| {
        unavailable(
            "release_operation_lookup_failed",
            "Could not load target artifact reference.",
        )
    })?;
    sqlx::query(
        "UPDATE ops_release_operations SET status=$2, result_code=$3, result_summary=$4,
         finished_at=now(), updated_at=now() WHERE id=$1 AND status='executing'",
    )
    .bind(id)
    .bind(status)
    .bind(code)
    .bind(&summary)
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        unavailable(
            "release_operation_update_failed",
            "Could not save operation result.",
        )
    })?;
    if succeeded {
        sqlx::query(
            "UPDATE ops_release_unit_state SET
             previous_image_id = CASE WHEN $5 = 'rollback' THEN NULL ELSE current_image_id END,
             previous_artifact_id = CASE WHEN $5 = 'rollback' THEN NULL ELSE current_artifact_id END,
             current_image_id = $3, current_artifact_id = $4,
             observed_at = now(), updated_at = now()
             WHERE repository_id = $1 AND release_unit = $2",
        ).bind(op.0).bind(&op.1).bind(&op.3).bind(target_artifact).bind(&op.2).execute(&mut *tx).await
            .map_err(|_| unavailable("release_state_update_failed", "Could not update current release state."))?;
    } else if unknown {
        sqlx::query("UPDATE ops_release_unit_state SET current_image_id=NULL, observed_at=now(), updated_at=now() WHERE repository_id=$1 AND release_unit=$2")
            .bind(op.0).bind(&op.1).execute(&mut *tx).await
            .map_err(|_| unavailable("release_state_update_failed", "Could not mark release state unknown."))?;
    }
    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type,actor_id,action,target_type,target_id,outcome,metadata)
         VALUES ('user',$1,'release.operation.completed','release_operation',$2,$3,
          jsonb_build_object('release_unit',$4,'result_code',$5,'rolled_back',$6))",
    ).bind(actor.to_string()).bind(id.to_string()).bind(if succeeded { "success" } else { "failure" })
        .bind(&op.1).bind(code).bind(rolled_back).execute(&mut *tx).await
        .map_err(|_| unavailable("release_audit_failed", "Could not audit release result."))?;
    tx.commit().await.map_err(|_| {
        unavailable(
            "release_transaction_failed",
            "Could not commit release result.",
        )
    })?;
    Ok(Json(json!({
        "id": id, "status": status, "result_code": code, "result_summary": summary,
        "rolled_back": rolled_back, "current_image_id": response.current_image_id,
        "health": response.health
    })))
}
async fn finish_unknown(
    state: &AppState,
    actor: &Uuid,
    id: Uuid,
    op: &(Uuid, String, String, String, String, Option<Uuid>),
) -> auth::ApiResult<Json<Value>> {
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| unavailable("database_unavailable", "Release ledger unavailable."))?;
    sqlx::query(
        "UPDATE ops_release_operations SET status='unknown', result_code='broker_unreachable',
         result_summary='Broker returned no verified result. Reconciliation is required.',
         finished_at=now(), updated_at=now() WHERE id=$1 AND status='executing'",
    )
    .bind(id)
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        unavailable(
            "release_operation_update_failed",
            "Could not mark operation unknown.",
        )
    })?;
    sqlx::query("UPDATE ops_release_unit_state SET current_image_id=NULL, observed_at=now(), updated_at=now() WHERE repository_id=$1 AND release_unit=$2")
        .bind(op.0).bind(&op.1).execute(&mut *tx).await
        .map_err(|_| unavailable("release_state_update_failed", "Could not mark release state unknown."))?;
    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type,actor_id,action,target_type,target_id,outcome,metadata)
         VALUES ('user',$1,'release.operation.unknown','release_operation',$2,'unknown',jsonb_build_object('release_unit',$3))",
    ).bind(actor.to_string()).bind(id.to_string()).bind(&op.1).execute(&mut *tx).await
        .map_err(|_| unavailable("release_audit_failed", "Could not audit unknown release result."))?;
    tx.commit().await.map_err(|_| {
        unavailable(
            "release_transaction_failed",
            "Could not commit unknown result.",
        )
    })?;
    Ok(Json(
        json!({ "id": id, "status": "unknown", "message": "Inspect and reconcile the running Compose service before another operation." }),
    ))
}
async fn reconcile_release(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ReconcileRequest>,
) -> auth::ApiResult<Json<Value>> {
    let actor = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&actor, &["owner", "admin", "operator"])?;
    let delivery = find_delivery(REPOSITORY, &input.release_unit).map_err(|code| {
        bad(
            code,
            "The selected release unit is not eligible for reconciliation.",
        )
    })?;
    let repo_id = repository_id(&state.pool).await?;
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM ops_release_operations
         WHERE repository_id=$1 AND release_unit=$2 AND status='executing'
           AND updated_at > now() - interval '15 minutes')",
    )
    .bind(repo_id)
    .bind(&input.release_unit)
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        unavailable(
            "release_operation_lookup_failed",
            "Could not check active release work.",
        )
    })?;
    if active {
        return Err(conflict(
            "release_operation_active",
            "A release operation is still executing. Reconcile only after it has stopped.",
        ));
    }
    let broker = deployer::call(
        BrokerRequest::for_unit("inspect", &input.release_unit),
        Duration::from_secs(20),
    )
    .await
    .map_err(|_| {
        unavailable(
            "deployer_unavailable",
            "The restricted Docker broker is unavailable.",
        )
    })?;
    let live = broker_current(&broker, &delivery)?;
    let service = delivery.services.first().cloned().unwrap_or_default();
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| unavailable("database_unavailable", "Release ledger unavailable."))?;
    sqlx::query(
        "INSERT INTO ops_release_unit_state (
            repository_id, release_unit, artifact_key, service, current_image_id, current_artifact_id
         ) VALUES ($1,$2,$3,$4,$5,
            (SELECT id FROM ops_release_artifacts WHERE repository_id=$1 AND release_unit=$2 AND image_id=$5))
         ON CONFLICT (repository_id, release_unit) DO UPDATE SET
            previous_image_id = CASE WHEN ops_release_unit_state.current_image_id IS DISTINCT FROM EXCLUDED.current_image_id
                THEN NULL ELSE ops_release_unit_state.previous_image_id END,
            previous_artifact_id = CASE WHEN ops_release_unit_state.current_image_id IS DISTINCT FROM EXCLUDED.current_image_id
                THEN NULL ELSE ops_release_unit_state.previous_artifact_id END,
            current_image_id=EXCLUDED.current_image_id,
            current_artifact_id=EXCLUDED.current_artifact_id,
            observed_at=now(), updated_at=now()",
    ).bind(repo_id).bind(&input.release_unit).bind(&delivery.artifact_key).bind(&service).bind(&live)
        .execute(&mut *tx).await
        .map_err(|_| unavailable("release_reconcile_failed", "Could not reconcile release state."))?;
    sqlx::query(
        "UPDATE ops_release_operations SET status='unknown', result_code='reconciled_after_interruption',
         result_summary='Operation was interrupted; live image state was inspected and reconciled.',
         finished_at=now(), updated_at=now()
         WHERE repository_id=$1 AND release_unit=$2 AND status='executing'
           AND updated_at <= now() - interval '15 minutes'",
    ).bind(repo_id).bind(&input.release_unit).execute(&mut *tx).await
        .map_err(|_| unavailable("release_reconcile_failed", "Could not close interrupted operation records."))?;
    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type,actor_id,action,target_type,target_id,outcome,metadata)
         VALUES ('user',$1,'release.state.reconciled','release_unit',$2,'success',
          jsonb_build_object('image_id',$3))",
    ).bind(actor.user_id.to_string()).bind(&input.release_unit).bind(&live)
        .execute(&mut *tx).await.map_err(|_| unavailable("release_audit_failed", "Could not audit reconciliation."))?;
    tx.commit().await.map_err(|_| {
        unavailable(
            "release_transaction_failed",
            "Could not commit reconciliation.",
        )
    })?;
    Ok(Json(
        json!({ "release_unit": input.release_unit, "current_image_id": live, "status": "reconciled" }),
    ))
}
async fn reject_operation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(input): Json<RejectRequest>,
) -> auth::ApiResult<Json<Value>> {
    let actor = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&actor, &["owner", "admin", "reviewer"])?;
    if !valid_reason(&input.reason) {
        return Err(bad(
            "invalid_rejection_reason",
            "A rejection reason is required.",
        ));
    }
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| unavailable("database_unavailable", "Release ledger unavailable."))?;
    let requester = sqlx::query_scalar::<_, Option<Uuid>>(
        "SELECT requested_by FROM ops_release_operations WHERE id=$1 AND status='pending_approval' FOR UPDATE",
    ).bind(id).fetch_optional(&mut *tx).await
        .map_err(|_| unavailable("release_operation_lookup_failed", "Could not load pending operation."))?
        .ok_or_else(|| conflict("release_operation_not_pending", "Release operation is no longer awaiting a decision."))?;
    if requester == Some(actor.user_id) {
        return Err(auth::error(
            StatusCode::FORBIDDEN,
            "self_review_forbidden",
            "Requester cannot review their own release operation.",
        ));
    }
    sqlx::query(
        "UPDATE ops_release_operations SET status='rejected', result_code='rejected',
         result_summary=$2, finished_at=now(), updated_at=now() WHERE id=$1",
    )
    .bind(id)
    .bind(&input.reason)
    .execute(&mut *tx)
    .await
    .map_err(|_| {
        unavailable(
            "release_operation_update_failed",
            "Could not reject release operation.",
        )
    })?;
    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type,actor_id,action,target_type,target_id,outcome,metadata)
         VALUES ('user',$1,'release.operation.rejected','release_operation',$2,'success',jsonb_build_object('reason',$3))",
    ).bind(actor.user_id.to_string()).bind(id.to_string()).bind(&input.reason)
        .execute(&mut *tx).await.map_err(|_| unavailable("release_audit_failed", "Could not audit rejection."))?;
    tx.commit()
        .await
        .map_err(|_| unavailable("release_transaction_failed", "Could not commit rejection."))?;
    Ok(Json(json!({ "id": id, "status": "rejected" })))
}
#[cfg(test)]
mod tests {
    use super::{valid_image, valid_reason, valid_sha};
    #[test]
    fn image_and_commit_identifiers_are_strict() {
        assert!(valid_image(&format!("sha256:{}", "b".repeat(64))));
        assert!(!valid_image("sha256:short"));
        assert!(valid_sha(&"a".repeat(40)));
        assert!(valid_sha(&"b".repeat(64)));
        assert!(!valid_sha("deadbeef"));
    }
    #[test]
    fn rejection_reasons_are_bounded() {
        assert!(valid_reason("wrong image or missing evidence"));
        assert!(!valid_reason("  "));
        assert!(!valid_reason(&"x".repeat(501)));
    }
}
