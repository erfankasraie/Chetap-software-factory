use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use chetap_factory_manifest::{ContractRegistry, Manifest, ManifestError};
use serde_json::{Value, json};
use sqlx::{PgPool, types::Json as SqlJson};
use uuid::Uuid;

use crate::{AppState, auth, github};

const DISCOVERY_COOLDOWN_SECONDS: i64 = 60;
const MANIFEST_CATALOG_LOCK: i64 = 724_219_009;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/repositories/{repository_id}/manifest",
            get(get_repository_manifest),
        )
        .route(
            "/api/v1/repositories/{repository_id}/manifest/discover",
            post(discover_repository_manifest),
        )
        .route(
            "/api/v1/repositories/{repository_id}/manifest/approve",
            post(approve_repository_manifest),
        )
        .route(
            "/api/v1/components/repository-manifests",
            get(repository_manifest_catalog),
        )
}

#[derive(Debug)]
struct RepositoryRecord {
    full_name: String,
    default_branch: String,
    available: bool,
}

async fn load_repository(
    pool: &PgPool,
    repository_id: Uuid,
) -> Result<Option<RepositoryRecord>, sqlx::Error> {
    sqlx::query_as::<_, (String, String, bool)>(
        "SELECT full_name, default_branch, available
         FROM ops_repositories
         WHERE id = $1 AND provider = 'github'",
    )
    .bind(repository_id)
    .fetch_optional(pool)
    .await
    .map(|value| {
        value.map(|(full_name, default_branch, available)| RepositoryRecord {
            full_name,
            default_branch,
            available,
        })
    })
}

async fn get_repository_manifest(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repository_id): Path<Uuid>,
) -> auth::ApiResult<Json<Value>> {
    let _viewer = auth::authenticate(&headers, &state.pool).await?;
    let repository = load_repository(&state.pool, repository_id)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "repository_manifest_unavailable",
                "Could not read repository metadata.",
            )
        })?
        .ok_or_else(|| {
            auth::error(
                StatusCode::NOT_FOUND,
                "repository_not_found",
                "The GitHub repository is not registered in Chetap Ops.",
            )
        })?;

    let state_json = sqlx::query_scalar::<_, SqlJson<Value>>(
        r#"
        SELECT json_build_object(
            'status', manifest_state.status,
            'approval_state', manifest_state.approval_state,
            'approved_at', manifest_state.approved_at,
            'approved_by', manifest_state.approved_by,
            'last_attempt_at', manifest_state.last_attempt_at,
            'last_discovered_at', manifest_state.last_discovered_at,
            'last_error_code', manifest_state.last_error_code,
            'latest', CASE WHEN latest.id IS NULL THEN NULL ELSE json_build_object(
                'snapshot_id', latest.id,
                'commit_sha', latest.commit_sha,
                'git_blob_sha', latest.git_blob_sha,
                'canonical_digest', latest.canonical_digest,
                'schema_version', latest.schema_version,
                'project', CASE WHEN latest.project_key IS NULL THEN NULL ELSE json_build_object(
                    'key', latest.project_key,
                    'name', latest.project_name,
                    'version', latest.project_version
                ) END,
                'discovery_status', latest.discovery_status,
                'manifest', latest.manifest,
                'validation_errors', latest.validation_errors,
                'validator_version', latest.validator_version,
                'discovered_at', latest.discovered_at
            ) END,
            'approved', CASE WHEN approved.id IS NULL THEN NULL ELSE json_build_object(
                'snapshot_id', approved.id,
                'commit_sha', approved.commit_sha,
                'git_blob_sha', approved.git_blob_sha,
                'canonical_digest', approved.canonical_digest,
                'schema_version', approved.schema_version,
                'project', CASE WHEN approved.project_key IS NULL THEN NULL ELSE json_build_object(
                    'key', approved.project_key,
                    'name', approved.project_name,
                    'version', approved.project_version
                ) END,
                'discovered_at', approved.discovered_at
            ) END
        )
        FROM ops_repository_manifest_state manifest_state
        LEFT JOIN ops_repository_manifest_snapshots latest
          ON latest.id = manifest_state.latest_snapshot_id
        LEFT JOIN ops_repository_manifest_snapshots approved
          ON approved.id = manifest_state.approved_snapshot_id
        WHERE manifest_state.repository_id = $1
        "#,
    )
    .bind(repository_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "repository_manifest_unavailable",
            "Could not read repository Manifest state.",
        )
    })?;

    let history = sqlx::query_scalar::<_, SqlJson<Value>>(
        r#"
        SELECT COALESCE(
            json_agg(
                json_build_object(
                    'snapshot_id', history.id,
                    'commit_sha', history.commit_sha,
                    'git_blob_sha', history.git_blob_sha,
                    'canonical_digest', history.canonical_digest,
                    'schema_version', history.schema_version,
                    'discovery_status', history.discovery_status,
                    'discovered_at', history.discovered_at
                )
                ORDER BY history.discovered_at DESC
            ),
            '[]'::json
        )
        FROM (
            SELECT id, commit_sha, git_blob_sha, canonical_digest, schema_version,
                   discovery_status, discovered_at
            FROM ops_repository_manifest_snapshots
            WHERE repository_id = $1
            ORDER BY discovered_at DESC
            LIMIT 20
        ) history
        "#,
    )
    .bind(repository_id)
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "repository_manifest_history_unavailable",
            "Could not read Manifest discovery history.",
        )
    })?;

    Ok(Json(json!({
        "repository": {
            "id": repository_id,
            "full_name": repository.full_name,
            "default_branch": repository.default_branch,
            "available": repository.available
        },
        "state": state_json.map(|value| value.0),
        "history": history.0
    })))
}

async fn reserve_discovery_attempt(
    pool: &PgPool,
    repository_id: Uuid,
) -> Result<bool, sqlx::Error> {
    let reserved = sqlx::query_scalar::<_, Uuid>(
        r#"
        INSERT INTO ops_repository_manifest_state (
            repository_id, status, approval_state, last_attempt_at
        )
        VALUES ($1, 'never_discovered', 'none', now())
        ON CONFLICT (repository_id) DO UPDATE SET
            last_attempt_at = now(),
            updated_at = now()
        WHERE ops_repository_manifest_state.last_attempt_at IS NULL
           OR ops_repository_manifest_state.last_attempt_at
                <= now() - make_interval(secs => $2::double precision)
        RETURNING repository_id
        "#,
    )
    .bind(repository_id)
    .bind(DISCOVERY_COOLDOWN_SECONDS as f64)
    .fetch_optional(pool)
    .await?;
    Ok(reserved.is_some())
}

async fn record_provider_failure(
    pool: &PgPool,
    repository_id: Uuid,
    actor_id: Uuid,
    reason_code: &'static str,
) -> Result<(), sqlx::Error> {
    let mut transaction = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(MANIFEST_CATALOG_LOCK)
        .execute(&mut *transaction)
        .await?;

    sqlx::query(
        "UPDATE ops_repository_manifest_state
         SET status = 'provider_error',
             last_error_code = $2,
             last_discovered_at = now(),
             updated_at = now()
         WHERE repository_id = $1",
    )
    .bind(repository_id)
    .bind(reason_code)
    .execute(&mut *transaction)
    .await?;

    sqlx::query(
        "INSERT INTO ops_audit_events
            (actor_type, actor_id, action, target_type, target_id, outcome, metadata)
         VALUES ('user', $1, 'repository.manifest.discover', 'repository', $2, 'failure',
                 jsonb_build_object('reason_code', $3))",
    )
    .bind(actor_id.to_string())
    .bind(repository_id.to_string())
    .bind(reason_code)
    .execute(&mut *transaction)
    .await?;

    transaction.commit().await
}

fn determine_approval_state(
    discovery_status: &str,
    current_digest: Option<&str>,
    approved_digest: Option<&str>,
) -> &'static str {
    if discovery_status == "valid" {
        if current_digest.is_some() && current_digest == approved_digest {
            "approved"
        } else {
            "pending"
        }
    } else if approved_digest.is_some() {
        "blocked"
    } else {
        "none"
    }
}

fn validation_errors_json(error: &ManifestError) -> Value {
    match error {
        ManifestError::Invalid(errors) => Value::Array(
            errors
                .issues
                .iter()
                .map(|issue| {
                    json!({
                        "code": issue.code,
                        "path": issue.path,
                        "message": issue.message
                    })
                })
                .collect(),
        ),
        _ => {
            let message: String = error.to_string().chars().take(2_000).collect();
            json!([{
                "code": "manifest.parse_error",
                "path": "$",
                "message": message
            }])
        }
    }
}

async fn discover_repository_manifest(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repository_id): Path<Uuid>,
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

    let repository = load_repository(&state.pool, repository_id)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "repository_inventory_unavailable",
                "Could not read repository metadata.",
            )
        })?
        .ok_or_else(|| {
            auth::error(
                StatusCode::NOT_FOUND,
                "repository_not_found",
                "The GitHub repository is not registered in Chetap Ops.",
            )
        })?;

    if !repository.available {
        return Err(auth::error(
            StatusCode::CONFLICT,
            "repository_unavailable",
            "The repository is no longer available to the configured GitHub App installation.",
        ));
    }

    let reserved = reserve_discovery_attempt(&state.pool, repository_id)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "manifest_discovery_reservation_failed",
                "Could not reserve a Manifest discovery attempt.",
            )
        })?;
    if !reserved {
        return Err(auth::error(
            StatusCode::TOO_MANY_REQUESTS,
            "manifest_discovery_rate_limited",
            "This repository was scanned recently. Retry after one minute.",
        ));
    }

    let read = match github::fetch_repository_manifest(
        config,
        &repository.full_name,
        &repository.default_branch,
    )
    .await
    {
        Ok(read) => read,
        Err(error) => {
            record_provider_failure(&state.pool, repository_id, actor.user_id, error.code())
                .await
                .map_err(|_| {
                    auth::error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "manifest_failure_audit_failed",
                        "Could not persist the failed Manifest discovery event.",
                    )
                })?;

            let (status, code, message) = match error {
                github::RepositoryManifestFetchError::ContentsPermissionRequired => (
                    StatusCode::PRECONDITION_FAILED,
                    "contents_permission_required",
                    "The GitHub App needs Contents: Read permission and must be reinstalled.",
                ),
                github::RepositoryManifestFetchError::InvalidRepository => (
                    StatusCode::BAD_REQUEST,
                    "invalid_repository_metadata",
                    "The repository identity or default branch is invalid.",
                ),
                github::RepositoryManifestFetchError::RateLimited => (
                    StatusCode::TOO_MANY_REQUESTS,
                    "github_rate_limited",
                    "GitHub refused the request or applied a rate limit. Try again later.",
                ),
                github::RepositoryManifestFetchError::RepositoryUnavailable => (
                    StatusCode::BAD_GATEWAY,
                    "github_repository_unavailable",
                    "GitHub could not resolve the repository's configured default branch.",
                ),
                github::RepositoryManifestFetchError::ProviderUnavailable => (
                    StatusCode::BAD_GATEWAY,
                    "github_manifest_unavailable",
                    "GitHub could not provide the repository's current Manifest.",
                ),
                github::RepositoryManifestFetchError::InvalidResponse => (
                    StatusCode::BAD_GATEWAY,
                    "github_manifest_invalid_response",
                    "GitHub returned a malformed or oversized Manifest response.",
                ),
            };
            return Err(auth::error(status, code, message));
        }
    };

    let mut discovery_status = "missing";
    let mut blob_sha: Option<String> = None;
    let mut canonical_digest: Option<String> = None;
    let mut schema_version: Option<i32> = None;
    let mut project_key: Option<String> = None;
    let mut project_name: Option<String> = None;
    let mut project_version: Option<String> = None;
    let mut manifest_json: Option<Value> = None;
    let mut validation_errors = json!([]);
    let mut has_valid_manifest = false;

    if let Some(file) = read.file.as_ref() {
        blob_sha = Some(file.blob_sha.clone());
        match Manifest::parse_yaml(&file.content) {
            Ok(manifest) => {
                let digest = manifest.canonical_digest().map_err(|_| {
                    auth::error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "manifest_digest_failed",
                        "Could not compute the canonical Manifest digest.",
                    )
                })?;
                let serialized = serde_json::to_value(&manifest).map_err(|_| {
                    auth::error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "manifest_normalization_failed",
                        "Could not normalize the validated Manifest.",
                    )
                })?;

                discovery_status = "valid";
                canonical_digest = Some(digest);
                schema_version = Some(manifest.schema_version as i32);
                project_key = Some(manifest.project.key);
                project_name = Some(manifest.project.name);
                project_version = manifest.project.version;
                manifest_json = Some(serialized);
                has_valid_manifest = true;
            }
            Err(error) => {
                discovery_status = "invalid";
                validation_errors = validation_errors_json(&error);
            }
        }
    }

    let mut transaction = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "manifest_persistence_unavailable",
            "The Manifest snapshot database is unavailable.",
        )
    })?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(MANIFEST_CATALOG_LOCK)
        .execute(&mut *transaction)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "manifest_catalog_lock_unavailable",
                "Could not serialize Manifest snapshot persistence.",
            )
        })?;

    let approved_baseline = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT approved.id, approved.canonical_digest
         FROM ops_repository_manifest_state manifest_state
         JOIN ops_repository_manifest_snapshots approved
           ON approved.id = manifest_state.approved_snapshot_id
         WHERE manifest_state.repository_id = $1",
    )
    .bind(repository_id)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "approved_manifest_lookup_failed",
            "Could not read the last approved Manifest baseline.",
        )
    })?;

    let approved_digest = approved_baseline
        .as_ref()
        .map(|(_, digest)| digest.as_str());
    let approval_state = determine_approval_state(
        discovery_status,
        canonical_digest.as_deref(),
        approved_digest,
    );

    let inserted_snapshot_id = sqlx::query_scalar::<_, Uuid>(
        r#"
        INSERT INTO ops_repository_manifest_snapshots (
            repository_id, commit_sha, git_blob_sha, canonical_digest, schema_version,
            project_key, project_name, project_version, discovery_status, manifest,
            validation_errors, validator_version, discovered_by
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
        ON CONFLICT (repository_id, commit_sha, validator_version) DO NOTHING
        RETURNING id
        "#,
    )
    .bind(repository_id)
    .bind(&read.commit_sha)
    .bind(&blob_sha)
    .bind(&canonical_digest)
    .bind(schema_version)
    .bind(&project_key)
    .bind(&project_name)
    .bind(&project_version)
    .bind(discovery_status)
    .bind(manifest_json.map(SqlJson))
    .bind(SqlJson(validation_errors.clone()))
    .bind(chetap_factory_manifest::VALIDATOR_VERSION)
    .bind(actor.user_id)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "manifest_snapshot_persist_failed",
            "Could not persist the Manifest snapshot.",
        )
    })?;

    let snapshot_id = match inserted_snapshot_id {
        Some(snapshot_id) => snapshot_id,
        None => {
            let existing = sqlx::query_as::<_, (Uuid, Option<String>, Option<String>, String)>(
                "SELECT id, git_blob_sha, canonical_digest, discovery_status
                 FROM ops_repository_manifest_snapshots
                 WHERE repository_id = $1
                   AND commit_sha = $2
                   AND validator_version = $3",
            )
            .bind(repository_id)
            .bind(&read.commit_sha)
            .bind(chetap_factory_manifest::VALIDATOR_VERSION)
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| {
                auth::error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "manifest_snapshot_lookup_failed",
                    "Could not reuse the existing immutable Manifest snapshot.",
                )
            })?;

            if existing.1 != blob_sha
                || existing.2 != canonical_digest
                || existing.3 != discovery_status
            {
                return Err(auth::error(
                    StatusCode::CONFLICT,
                    "manifest_snapshot_immutable_conflict",
                    "The same commit produced a different Manifest snapshot; the existing immutable record was preserved.",
                ));
            }
            existing.0
        }
    };

    // A new commit with the same canonical digest inherits the existing human
    // approval. Copy the approved component rows to the new immutable snapshot
    // before advancing the approved pointer; no second approval is necessary.
    if approval_state == "approved"
        && let Some((previous_approved_snapshot_id, _)) = approved_baseline.as_ref()
        && *previous_approved_snapshot_id != snapshot_id
    {
        sqlx::query(
            r#"
            INSERT INTO ops_repository_manifest_components (
                snapshot_id, component_key, component_name, component_type, root_path, component
            )
            SELECT $1, component_key, component_name, component_type, root_path, component
            FROM ops_repository_manifest_components
            WHERE snapshot_id = $2
            ON CONFLICT (snapshot_id, component_key) DO NOTHING
            "#,
        )
        .bind(snapshot_id)
        .bind(previous_approved_snapshot_id)
        .execute(&mut *transaction)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "manifest_component_clone_failed",
                "Could not carry forward an unchanged approved component catalog.",
            )
        })?;
    }

    sqlx::query(
        "UPDATE ops_repository_manifest_state
         SET latest_snapshot_id = $2,
             approved_snapshot_id = CASE
                 WHEN $4 = 'approved' THEN $2
                 ELSE approved_snapshot_id
             END,
             status = $3,
             approval_state = $4,
             last_discovered_at = now(),
             last_error_code = NULL,
             updated_at = now()
         WHERE repository_id = $1",
    )
    .bind(repository_id)
    .bind(snapshot_id)
    .bind(discovery_status)
    .bind(approval_state)
    .execute(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "manifest_state_update_failed",
            "Could not update the repository Manifest state.",
        )
    })?;

    sqlx::query(
        "INSERT INTO ops_audit_events
            (actor_type, actor_id, action, target_type, target_id, outcome, metadata)
         VALUES ('user', $1, 'repository.manifest.discover', 'repository', $2, 'success',
                 jsonb_build_object(
                    'commit_sha', $3,
                    'git_blob_sha', $4,
                    'canonical_digest', $5,
                    'discovery_status', $6,
                    'approval_state', $7
                 ))",
    )
    .bind(actor.user_id.to_string())
    .bind(repository_id.to_string())
    .bind(&read.commit_sha)
    .bind(&blob_sha)
    .bind(&canonical_digest)
    .bind(discovery_status)
    .bind(approval_state)
    .execute(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "manifest_audit_write_failed",
            "Could not record the Manifest discovery event.",
        )
    })?;

    transaction.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "manifest_snapshot_commit_failed",
            "Could not commit the Manifest snapshot.",
        )
    })?;

    Ok(Json(json!({
        "status": discovery_status,
        "approval_state": approval_state,
        "repository": repository.full_name,
        "commit_sha": read.commit_sha,
        "git_blob_sha": blob_sha,
        "canonical_digest": canonical_digest,
        "schema_version": schema_version,
        "project": {
            "key": project_key,
            "name": project_name,
            "version": project_version
        },
        "snapshot_id": snapshot_id,
        "validation_errors": validation_errors
    })))
}

async fn approve_repository_manifest(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(repository_id): Path<Uuid>,
) -> auth::ApiResult<Json<Value>> {
    let actor = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&actor, &["owner", "admin"])?;

    let Some(config) = state.github_app.as_ref() else {
        return Err(auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "github_not_configured",
            "GitHub App integration is not configured.",
        ));
    };

    let candidate =
        sqlx::query_as::<_, (Uuid, String, String, String, String, String, SqlJson<Value>)>(
            r#"
        SELECT
            snapshot.id,
            snapshot.commit_sha,
            snapshot.git_blob_sha,
            snapshot.canonical_digest,
            repository.full_name,
            repository.default_branch,
            snapshot.manifest
        FROM ops_repository_manifest_state manifest_state
        JOIN ops_repository_manifest_snapshots snapshot
          ON snapshot.id = manifest_state.latest_snapshot_id
        JOIN ops_repositories repository
          ON repository.id = manifest_state.repository_id
        WHERE manifest_state.repository_id = $1
          AND manifest_state.status = 'valid'
          AND manifest_state.approval_state = 'pending'
          AND snapshot.discovery_status = 'valid'
          AND repository.available = true
        "#,
        )
        .bind(repository_id)
        .fetch_optional(&state.pool)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "manifest_approval_lookup_failed",
                "Could not inspect the latest Manifest approval candidate.",
            )
        })?
        .ok_or_else(|| {
            auth::error(
                StatusCode::CONFLICT,
                "manifest_not_pending",
                "There is no valid, newly discovered Manifest awaiting approval.",
            )
        })?;

    let (
        snapshot_id,
        commit_sha,
        blob_sha,
        canonical_digest,
        full_name,
        default_branch,
        manifest_json,
    ) = candidate;

    let current = github::fetch_repository_manifest(config, &full_name, &default_branch)
        .await
        .map_err(|error| match error {
            github::RepositoryManifestFetchError::ContentsPermissionRequired => auth::error(
                StatusCode::PRECONDITION_FAILED,
                "contents_permission_required",
                "The GitHub App needs Contents: Read permission and must be reinstalled.",
            ),
            github::RepositoryManifestFetchError::RateLimited => auth::error(
                StatusCode::TOO_MANY_REQUESTS,
                "github_rate_limited",
                "GitHub refused the approval verification request. Try again later.",
            ),
            _ => auth::error(
                StatusCode::BAD_GATEWAY,
                "manifest_freshness_check_failed",
                "Could not verify the repository's current default-branch Manifest.",
            ),
        })?;

    let file_matches = current.file.as_ref().is_some_and(|file| {
        current.commit_sha == commit_sha
            && file.commit_sha == commit_sha
            && file.blob_sha == blob_sha
    });
    if !file_matches {
        let _ = sqlx::query(
            "UPDATE ops_repository_manifest_state
             SET last_error_code = 'branch_advanced_before_approval', updated_at = now()
             WHERE repository_id = $1 AND latest_snapshot_id = $2",
        )
        .bind(repository_id)
        .bind(snapshot_id)
        .execute(&state.pool)
        .await;

        return Err(auth::error(
            StatusCode::CONFLICT,
            "manifest_snapshot_stale",
            "The default branch changed after discovery. Discover the Manifest again before approving it.",
        ));
    }

    let candidate_manifest: Manifest = serde_json::from_value(manifest_json.0).map_err(|_| {
        auth::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "stored_manifest_invalid",
            "The stored validated Manifest could not be decoded.",
        )
    })?;

    let other_approved = sqlx::query_scalar::<_, SqlJson<Value>>(
        r#"
        SELECT snapshot.manifest
        FROM ops_repository_manifest_state manifest_state
        JOIN ops_repository_manifest_snapshots snapshot
          ON snapshot.id = manifest_state.approved_snapshot_id
        JOIN ops_repositories repository
          ON repository.id = manifest_state.repository_id
        WHERE manifest_state.repository_id <> $1
          AND repository.available = true
          AND snapshot.discovery_status = 'valid'
        ORDER BY manifest_state.repository_id
        "#,
    )
    .bind(repository_id)
    .fetch_all(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "contract_registry_unavailable",
            "Could not load approved repository Manifests for contract validation.",
        )
    })?;

    let mut manifests = Vec::with_capacity(other_approved.len() + 1);
    manifests.push(candidate_manifest.clone());
    for stored in other_approved {
        let manifest = serde_json::from_value::<Manifest>(stored.0).map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "approved_manifest_invalid",
                "An approved repository Manifest is no longer compatible with the current schema engine.",
            )
        })?;
        manifests.push(manifest);
    }

    ContractRegistry::from_manifests(&manifests).map_err(|_| {
        auth::error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "manifest_contract_validation_failed",
            "The Manifest's provided and consumed contracts conflict with the connected approved repositories.",
        )
    })?;

    let mut transaction = state.pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "manifest_approval_database_unavailable",
            "The Manifest approval database is unavailable.",
        )
    })?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(MANIFEST_CATALOG_LOCK)
        .execute(&mut *transaction)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "manifest_catalog_lock_unavailable",
                "Could not serialize Manifest catalog approval.",
            )
        })?;

    let current_state = sqlx::query_as::<_, (Option<Uuid>, String, String)>(
        "SELECT latest_snapshot_id, status, approval_state
         FROM ops_repository_manifest_state
         WHERE repository_id = $1
         FOR UPDATE",
    )
    .bind(repository_id)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "manifest_state_unavailable",
            "Could not recheck the Manifest approval candidate.",
        )
    })?;

    if !current_state.is_some_and(|(latest, status, approval)| {
        latest == Some(snapshot_id) && status == "valid" && approval == "pending"
    }) {
        return Err(auth::error(
            StatusCode::CONFLICT,
            "manifest_approval_candidate_changed",
            "The pending Manifest changed while approval was being prepared. Refresh and retry.",
        ));
    }

    for component in &candidate_manifest.components {
        let component_json = serde_json::to_value(component).map_err(|_| {
            auth::error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "component_catalog_serialization_failed",
                "Could not serialize a validated component definition.",
            )
        })?;
        let component_type = component_type_name(component.component_type);

        sqlx::query(
            r#"
            INSERT INTO ops_repository_manifest_components (
                snapshot_id, component_key, component_name, component_type, root_path, component
            )
            VALUES ($1, $2, $3, $4, $5, $6)
            ON CONFLICT (snapshot_id, component_key) DO UPDATE SET
                component_name = EXCLUDED.component_name,
                component_type = EXCLUDED.component_type,
                root_path = EXCLUDED.root_path,
                component = EXCLUDED.component
            "#,
        )
        .bind(snapshot_id)
        .bind(&component.key)
        .bind(&component.name)
        .bind(component_type)
        .bind(&component.root)
        .bind(SqlJson(component_json))
        .execute(&mut *transaction)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "manifest_component_catalog_persist_failed",
                "Could not materialize the approved repository component catalog.",
            )
        })?;
    }

    sqlx::query(
        "UPDATE ops_repository_manifest_state
         SET approved_snapshot_id = $2,
             approval_state = 'approved',
             approved_at = now(),
             approved_by = $3,
             last_error_code = NULL,
             updated_at = now()
         WHERE repository_id = $1",
    )
    .bind(repository_id)
    .bind(snapshot_id)
    .bind(actor.user_id)
    .execute(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "manifest_approval_state_update_failed",
            "Could not commit the Manifest approval state.",
        )
    })?;

    let component_count = i32::try_from(candidate_manifest.components.len()).unwrap_or(i32::MAX);
    sqlx::query(
        "INSERT INTO ops_audit_events
            (actor_type, actor_id, action, target_type, target_id, outcome, metadata)
         VALUES ('user', $1, 'repository.manifest.approve', 'repository', $2, 'success',
                 jsonb_build_object(
                    'snapshot_id', $3,
                    'commit_sha', $4,
                    'canonical_digest', $5,
                    'component_count', $6
                 ))",
    )
    .bind(actor.user_id.to_string())
    .bind(repository_id.to_string())
    .bind(snapshot_id)
    .bind(&commit_sha)
    .bind(&canonical_digest)
    .bind(component_count)
    .execute(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "manifest_approval_audit_failed",
            "Could not record the Manifest approval decision.",
        )
    })?;

    transaction.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "manifest_approval_commit_failed",
            "Could not commit the Manifest approval and component catalog.",
        )
    })?;

    Ok(Json(json!({
        "status": "approved",
        "approval_state": "approved",
        "repository": full_name,
        "snapshot_id": snapshot_id,
        "commit_sha": commit_sha,
        "git_blob_sha": blob_sha,
        "canonical_digest": canonical_digest,
        "component_count": component_count,
        "execution_enabled": false
    })))
}

fn component_type_name(component_type: chetap_factory_manifest::ComponentType) -> &'static str {
    use chetap_factory_manifest::ComponentType;
    match component_type {
        ComponentType::Service => "service",
        ComponentType::WebApplication => "web_application",
        ComponentType::Worker => "worker",
        ComponentType::Library => "library",
        ComponentType::Cli => "cli",
        ComponentType::Tooling => "tooling",
        ComponentType::EmbeddedFrontend => "embedded_frontend",
    }
}

async fn repository_manifest_catalog(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> auth::ApiResult<Json<Value>> {
    let _viewer = auth::authenticate(&headers, &state.pool).await?;

    let catalog = sqlx::query_scalar::<_, SqlJson<Value>>(
        r#"
        SELECT json_build_object(
            'repository_count', (
                SELECT COUNT(DISTINCT snapshot.repository_id)
                FROM ops_repository_manifest_components component
                JOIN ops_repository_manifest_snapshots snapshot
                  ON snapshot.id = component.snapshot_id
                JOIN ops_repository_manifest_state manifest_state
                  ON manifest_state.repository_id = snapshot.repository_id
                 AND manifest_state.approved_snapshot_id = snapshot.id
            ),
            'component_count', (
                SELECT COUNT(*)
                FROM ops_repository_manifest_components component
                JOIN ops_repository_manifest_snapshots snapshot
                  ON snapshot.id = component.snapshot_id
                JOIN ops_repository_manifest_state manifest_state
                  ON manifest_state.repository_id = snapshot.repository_id
                 AND manifest_state.approved_snapshot_id = snapshot.id
            ),
            'components', (
                SELECT COALESCE(
                    json_agg(
                        json_build_object(
                            'repository_id', repository.id,
                            'repository', repository.full_name,
                            'default_branch', repository.default_branch,
                            'component_key', component.component_key,
                            'name', component.component_name,
                            'type', component.component_type,
                            'root', component.root_path,
                            'triggers', component.component->'triggers',
                            'exclude_paths', COALESCE(component.component->'exclude_paths', '[]'::jsonb),
                            'depends_on', component.component->'depends_on',
                            'build', component.component->'build',
                            'tests', component.component->'tests',
                            'contracts', component.component->'contracts',
                            'snapshot_id', snapshot.id,
                            'commit_sha', snapshot.commit_sha,
                            'git_blob_sha', snapshot.git_blob_sha,
                            'canonical_digest', snapshot.canonical_digest,
                            'approved_at', manifest_state.approved_at,
                            'approved_by', manifest_state.approved_by,
                            'latest_status', manifest_state.status,
                            'approval_state', manifest_state.approval_state,
                            'repository_available', repository.available,
                            'is_current', CASE
                                WHEN manifest_state.status = 'provider_error' THEN NULL
                                ELSE latest_snapshot.canonical_digest = snapshot.canonical_digest
                            END
                        )
                        ORDER BY repository.full_name, component.component_key
                    ),
                    '[]'::json
                )
                FROM ops_repository_manifest_components component
                JOIN ops_repository_manifest_snapshots snapshot
                  ON snapshot.id = component.snapshot_id
                JOIN ops_repository_manifest_state manifest_state
                  ON manifest_state.repository_id = snapshot.repository_id
                 AND manifest_state.approved_snapshot_id = snapshot.id
                LEFT JOIN ops_repository_manifest_snapshots latest_snapshot
                  ON latest_snapshot.id = manifest_state.latest_snapshot_id
                JOIN ops_repositories repository
                  ON repository.id = snapshot.repository_id
            )
        )
        "#,
    )
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "repository_manifest_catalog_unavailable",
            "Could not read the approved repository Manifest component catalog.",
        )
    })?;

    Ok(Json(catalog.0))
}

#[cfg(test)]
mod tests {
    use super::determine_approval_state;

    #[test]
    fn first_valid_manifest_requires_approval() {
        assert_eq!(
            determine_approval_state("valid", Some("sha256:a"), None),
            "pending"
        );
    }

    #[test]
    fn semantically_unchanged_manifest_inherits_approval() {
        assert_eq!(
            determine_approval_state("valid", Some("sha256:a"), Some("sha256:a")),
            "approved"
        );
    }

    #[test]
    fn changed_valid_manifest_stays_pending() {
        assert_eq!(
            determine_approval_state("valid", Some("sha256:b"), Some("sha256:a")),
            "pending"
        );
    }

    #[test]
    fn invalid_or_missing_manifest_blocks_an_existing_approved_baseline() {
        assert_eq!(
            determine_approval_state("invalid", None, Some("sha256:a")),
            "blocked"
        );
        assert_eq!(
            determine_approval_state("missing", None, Some("sha256:a")),
            "blocked"
        );
    }

    #[test]
    fn invalid_or_missing_manifest_without_a_baseline_is_not_approvable() {
        assert_eq!(determine_approval_state("invalid", None, None), "none");
        assert_eq!(determine_approval_state("missing", None, None), "none");
    }
}
