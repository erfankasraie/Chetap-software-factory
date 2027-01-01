use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgPool, types::Json as SqlJson};
use uuid::Uuid;

use crate::{
    AppState, auth,
    components::{self, ComponentManifest, ImpactPlan},
};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/components", get(list_components))
        .route("/api/v1/components/sync", post(sync_component_catalog))
        .route("/api/v1/components/impact", post(analyze_component_impact))
}

async fn list_components(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> auth::ApiResult<Json<Value>> {
    let _viewer = auth::authenticate(&headers, &state.pool).await?;

    let catalog = sqlx::query_as::<_, (String, String, i32, i32, String)>(
        "SELECT manifest_version, manifest_sha256, repository_count, component_count, synced_at::text
         FROM ops_component_catalog_state
         WHERE id = 1",
    )
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "component_catalog_unavailable",
            "Could not read the component catalog state.",
        )
    })?;

    let catalog = catalog.map(
        |(manifest_version, manifest_sha256, repository_count, component_count, synced_at)| {
            json!({
                "manifest_version": manifest_version,
                "manifest_sha256": manifest_sha256,
                "repository_count": repository_count,
                "component_count": component_count,
                "synced_at": synced_at
            })
        },
    );

    let manifest = components::builtin_manifest().map_err(|_| {
        auth::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "component_manifest_invalid",
            "The built-in component manifest failed validation.",
        )
    })?;
    let declared_repositories = manifest
        .repositories
        .iter()
        .map(|repository| {
            json!({
                "full_name": repository.full_name,
                "default_branch": repository.default_branch,
                "component_count": repository.components.len()
            })
        })
        .collect::<Vec<_>>();

    let components = sqlx::query_scalar::<_, SqlJson<Value>>(
        "SELECT COALESCE(
            json_agg(
                json_build_object(
                    'id', component.id,
                    'key', component.key,
                    'root_path', component.root_path,
                    'kind', component.kind,
                    'manifest_version', component.manifest_version,
                    'name', component.manifest->>'name',
                    'description', component.manifest->>'description',
                    'operational_status', component.manifest->>'operational_status',
                    'trigger_paths', COALESCE(component.manifest->'trigger_paths', '[]'::jsonb),
                    'profiles', COALESCE((
                        SELECT json_agg(profile.key ORDER BY profile.key)
                        FROM jsonb_object_keys(COALESCE(component.manifest->'profiles', '{}'::jsonb)) AS profile(key)
                    ), '[]'::json),
                    'build_step_count', jsonb_array_length(COALESCE(component.manifest->'build', '[]'::jsonb)),
                    'manual_gates', COALESCE(component.manifest->'manual_gates', '[]'::jsonb),
                    'delivery', component.manifest->'delivery',
                    'repository', repository.full_name,
                    'default_branch', repository.default_branch,
                    'repository_available', repository.available,
                    'dependencies', COALESCE((
                        SELECT json_agg(dependency.key ORDER BY dependency.key)
                        FROM ops_component_dependencies edge
                        JOIN ops_components dependency ON dependency.id = edge.depends_on_id
                        WHERE edge.component_id = component.id
                          AND dependency.enabled = true
                    ), '[]'::json)
                )
                ORDER BY repository.full_name, component.key
            ),
            '[]'::json
        )
        FROM ops_components component
        JOIN ops_repositories repository ON repository.id = component.repository_id
        WHERE component.catalog_managed = true AND component.enabled = true",
    )
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "component_catalog_unavailable",
            "Could not read component inventory.",
        )
    })?;

    Ok(Json(json!({
        "catalog": catalog,
        "source_manifest": {
            "version": manifest.manifest_version,
            "sha256": components::builtin_manifest_digest()
        },
        "components": components.0,
        "declared_repositories": declared_repositories
    })))
}

async fn sync_component_catalog(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> auth::ApiResult<Json<Value>> {
    let actor = auth::authenticate(&headers, &state.pool).await?;
    auth::require_any_role(&actor, &["owner", "admin", "operator"])?;

    let manifest = components::builtin_manifest().map_err(|_| {
        auth::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "component_manifest_invalid",
            "The built-in component manifest failed validation.",
        )
    })?;
    sync_manifest(&state.pool, &actor.user_id, &manifest).await
}

async fn sync_manifest(
    pool: &PgPool,
    actor_id: &Uuid,
    manifest: &ComponentManifest,
) -> auth::ApiResult<Json<Value>> {
    let manifest_digest = components::builtin_manifest_digest();
    let mut transaction = pool.begin().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "database_unavailable",
            "The component catalog database is unavailable.",
        )
    })?;

    sqlx::query("SELECT pg_advisory_xact_lock(724219004)")
        .execute(&mut *transaction)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "catalog_lock_unavailable",
                "Could not serialize component catalog synchronization.",
            )
        })?;

    sqlx::query("UPDATE ops_components SET enabled = false WHERE catalog_managed = true")
        .execute(&mut *transaction)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "catalog_update_failed",
                "Could not stage the component catalog update.",
            )
        })?;

    sqlx::query("UPDATE ops_repositories SET catalog_managed = false WHERE catalog_managed = true")
        .execute(&mut *transaction)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "catalog_update_failed",
                "Could not stage repository catalog records.",
            )
        })?;

    sqlx::query(
        "DELETE FROM ops_component_dependencies
         WHERE component_id IN (
             SELECT id FROM ops_components WHERE catalog_managed = true
         )",
    )
    .execute(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "catalog_update_failed",
            "Could not stage component dependencies.",
        )
    })?;

    let mut repository_ids = HashMap::new();
    for repository in &manifest.repositories {
        let repository_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO ops_repositories (
                provider, provider_id, full_name, default_branch, visibility, archived,
                catalog_managed
             ) VALUES ('github', $1, $2, $3, 'unknown', false, true)
             ON CONFLICT (provider, provider_id) DO UPDATE SET
                full_name = EXCLUDED.full_name,
                default_branch = EXCLUDED.default_branch,
                catalog_managed = true,
                updated_at = now()
             RETURNING id",
        )
        .bind(&repository.repository_id)
        .bind(&repository.full_name)
        .bind(&repository.default_branch)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| {
            auth::error(
                StatusCode::SERVICE_UNAVAILABLE,
                "catalog_repository_persist_failed",
                "Could not register a repository from the component manifest.",
            )
        })?;
        repository_ids.insert(repository.full_name.clone(), repository_id);
    }

    let mut component_ids = HashMap::new();
    for repository in &manifest.repositories {
        let repository_id = *repository_ids
            .get(&repository.full_name)
            .expect("repository IDs were inserted above");

        for component in &repository.components {
            let component_manifest = serde_json::to_value(component).map_err(|_| {
                auth::error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "component_manifest_invalid",
                    "Could not serialize a validated component definition.",
                )
            })?;

            let component_id = sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO ops_components (
                    repository_id, key, root_path, kind, manifest,
                    catalog_managed, manifest_version, enabled
                 ) VALUES ($1, $2, $3, $4, $5, true, $6, true)
                 ON CONFLICT (repository_id, key) DO UPDATE SET
                    root_path = EXCLUDED.root_path,
                    kind = EXCLUDED.kind,
                    manifest = EXCLUDED.manifest,
                    catalog_managed = true,
                    manifest_version = EXCLUDED.manifest_version,
                    enabled = true,
                    updated_at = now()
                 RETURNING id",
            )
            .bind(repository_id)
            .bind(&component.key)
            .bind(&component.root_path)
            .bind(&component.kind)
            .bind(SqlJson(component_manifest))
            .bind(&manifest.manifest_version)
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| {
                auth::error(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "catalog_component_persist_failed",
                    "Could not persist a component definition.",
                )
            })?;

            component_ids.insert(component.key.clone(), component_id);
        }
    }

    for repository in &manifest.repositories {
        for component in &repository.components {
            let component_id = *component_ids
                .get(&component.key)
                .expect("component IDs were inserted above");
            for dependency in &component.depends_on {
                let dependency_id = *component_ids
                    .get(dependency)
                    .expect("manifest validation guarantees every dependency exists");

                sqlx::query(
                    "INSERT INTO ops_component_dependencies (component_id, depends_on_id)
                     VALUES ($1, $2)
                     ON CONFLICT (component_id, depends_on_id) DO NOTHING",
                )
                .bind(component_id)
                .bind(dependency_id)
                .execute(&mut *transaction)
                .await
                .map_err(|_| {
                    auth::error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "catalog_dependency_persist_failed",
                        "Could not persist a component dependency.",
                    )
                })?;
            }
        }
    }

    let repository_count = i32::try_from(manifest.repositories.len()).unwrap_or(i32::MAX);
    let component_count = i32::try_from(component_ids.len()).unwrap_or(i32::MAX);
    sqlx::query(
        "INSERT INTO ops_component_catalog_state (
            id, manifest_version, manifest_sha256, repository_count, component_count, synced_at
         ) VALUES (1, $1, $2, $3, $4, now())
         ON CONFLICT (id) DO UPDATE SET
            manifest_version = EXCLUDED.manifest_version,
            manifest_sha256 = EXCLUDED.manifest_sha256,
            repository_count = EXCLUDED.repository_count,
            component_count = EXCLUDED.component_count,
            synced_at = now()",
    )
    .bind(&manifest.manifest_version)
    .bind(&manifest_digest)
    .bind(repository_count)
    .bind(component_count)
    .execute(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "catalog_state_persist_failed",
            "Could not update component catalog version state.",
        )
    })?;

    sqlx::query(
        "INSERT INTO ops_audit_events
            (actor_type, actor_id, action, target_type, target_id, outcome, metadata)
         VALUES ('user', $1, 'component_catalog.sync', 'component_catalog', $2, 'success',
                 jsonb_build_object(
                    'manifest_version', $3,
                    'repository_count', $4,
                    'component_count', $5
                 ))",
    )
    .bind(actor_id.to_string())
    .bind(&manifest.product_key)
    .bind(&manifest.manifest_version)
    .bind(repository_count)
    .bind(component_count)
    .execute(&mut *transaction)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "audit_write_failed",
            "Could not record component catalog synchronization.",
        )
    })?;

    transaction.commit().await.map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "catalog_commit_failed",
            "Could not commit the component catalog update.",
        )
    })?;

    Ok(Json(json!({
        "status": "synchronized",
        "manifest_version": manifest.manifest_version,
        "manifest_sha256": manifest_digest,
        "repository_count": repository_count,
        "component_count": component_count
    })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ImpactRequest {
    repository_full_name: String,
    changed_paths: Vec<String>,
}

async fn analyze_component_impact(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ImpactRequest>,
) -> auth::ApiResult<Json<ImpactPlan>> {
    let _viewer = auth::authenticate(&headers, &state.pool).await?;
    if input.repository_full_name.trim().is_empty()
        || input.repository_full_name.len() > 255
        || input.changed_paths.is_empty()
        || input.changed_paths.len() > 500
        || input.changed_paths.iter().any(|path| path.len() > 1_024)
    {
        return Err(auth::error(
            StatusCode::BAD_REQUEST,
            "invalid_impact_request",
            "A repository name and at most 500 changed paths are required.",
        ));
    }

    let manifest = components::builtin_manifest().map_err(|_| {
        auth::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "component_manifest_invalid",
            "The built-in component manifest failed validation.",
        )
    })?;

    let catalog_state = sqlx::query_as::<_, (String, String)>(
        "SELECT manifest_version, manifest_sha256
         FROM ops_component_catalog_state
         WHERE id = 1",
    )
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| {
        auth::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "component_catalog_unavailable",
            "Could not verify the component catalog version.",
        )
    })?;

    let expected_digest = components::builtin_manifest_digest();
    let catalog_matches = catalog_state
        .as_ref()
        .map(|(version, digest)| {
            version == &manifest.manifest_version && digest == &expected_digest
        })
        .unwrap_or(false);
    if !catalog_matches {
        return Err(auth::error(
            StatusCode::CONFLICT,
            "component_catalog_not_synced",
            "The component catalog must be synchronized to the current manifest before impact analysis.",
        ));
    }

    let plan =
        components::calculate_impact(&manifest, &input.repository_full_name, &input.changed_paths)
            .map_err(|_| {
                auth::error(
                    StatusCode::BAD_REQUEST,
                    "invalid_impact_request",
                    "The repository or changed paths are invalid for component impact analysis.",
                )
            })?;

    Ok(Json(plan))
}
