use std::collections::HashSet;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chetap_factory_core::{
    CredentialStore, ProviderCapability, ProviderKind, ProviderResource, ProviderResourceKind,
};
use chetap_factory_provider_github::GitHubInstallation;
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    integrations::{
        ApiError, api_error, cloudflare::load_cloudflare_tokens, github::load_github_tokens,
    },
};

#[derive(Debug, Deserialize)]
pub(crate) struct ResourceSelectionRequest {
    resources: Vec<ProviderResource>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ResourceSelectionResponse {
    updated: bool,
    capabilities: Vec<ProviderCapability>,
    resources: Vec<ProviderResource>,
}

pub(crate) async fn resources_update(
    State(state): State<AppState>,
    Path(connection_id): Path<String>,
    Json(request): Json<ResourceSelectionRequest>,
) -> Result<Json<ResourceSelectionResponse>, (StatusCode, Json<ApiError>)> {
    if request.resources.len() > 500 {
        return Err(api_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_many_resources",
        ));
    }
    let connection = {
        let store = state.store.lock().await;
        store
            .get_provider_connection(&connection_id)
            .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error"))?
            .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "connection_not_found"))?
    };
    if connection.status != chetap_factory_core::ProviderConnectionStatus::Connected {
        return Err(api_error(StatusCode::CONFLICT, "connection_not_ready"));
    }

    let capabilities = match connection.provider {
        ProviderKind::GitHub => {
            verify_github_resources(&state, &connection, &request.resources).await?
        }
        ProviderKind::Cloudflare => {
            verify_cloudflare_resources(&state, &connection, &request.resources).await?
        }
    };

    let updated = state
        .store
        .lock()
        .await
        .update_verified_provider_selection(
            &connection_id,
            capabilities.clone(),
            request.resources.clone(),
        )
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error"))?;

    Ok(Json(ResourceSelectionResponse {
        updated,
        capabilities,
        resources: request.resources,
    }))
}

async fn verify_github_resources(
    state: &AppState,
    connection: &chetap_factory_core::ProviderConnection,
    resources: &[ProviderResource],
) -> Result<Vec<ProviderCapability>, (StatusCode, Json<ApiError>)> {
    let client = state
        .github
        .as_ref()
        .ok_or_else(|| api_error(StatusCode::SERVICE_UNAVAILABLE, "github_app_not_configured"))?;
    let tokens = load_github_tokens(state, client, connection).await?;

    let installations = all_github_installations(client, &tokens.access_token).await?;
    let installation_map = installations
        .iter()
        .map(|installation| (installation.id, installation))
        .collect::<std::collections::HashMap<_, _>>();

    let mut capabilities = Vec::new();
    let mut selected_pairs = HashSet::new();
    for resource in resources {
        match resource.kind {
            ProviderResourceKind::GitHubInstallation => {
                let id = resource
                    .external_id
                    .parse::<u64>()
                    .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid_installation_id"))?;
                let installation = installation_map
                    .get(&id)
                    .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "installation_not_found"))?;
                if resource.parent_id.is_some() {
                    return Err(api_error(
                        StatusCode::BAD_REQUEST,
                        "invalid_resource_parent",
                    ));
                }
                append_capabilities(&mut capabilities, installation.granted_capabilities());
            }
            ProviderResourceKind::GitHubRepository => {
                let installation_id = resource
                    .parent_id
                    .as_deref()
                    .ok_or_else(|| {
                        api_error(StatusCode::BAD_REQUEST, "repository_parent_required")
                    })?
                    .parse::<u64>()
                    .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid_installation_id"))?;
                let installation = installation_map
                    .get(&installation_id)
                    .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "installation_not_found"))?;

                let repository_id = resource
                    .external_id
                    .parse::<u64>()
                    .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid_repository_id"))?;
                if !all_installation_repositories(client, &tokens.access_token, installation_id)
                    .await?
                    .iter()
                    .any(|repository| repository.id == repository_id)
                {
                    return Err(api_error(
                        StatusCode::NOT_FOUND,
                        "repository_not_in_installation",
                    ));
                }
                if !selected_pairs.insert((installation_id, repository_id)) {
                    return Err(api_error(StatusCode::BAD_REQUEST, "duplicate_resource"));
                }
                append_capabilities(&mut capabilities, installation.granted_capabilities());
            }
            _ => {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "resource_provider_mismatch",
                ));
            }
        }
    }

    Ok(capabilities)
}

async fn all_github_installations(
    client: &chetap_factory_provider_github::GitHubAppClient,
    access_token: &str,
) -> Result<Vec<GitHubInstallation>, (StatusCode, Json<ApiError>)> {
    let mut result = Vec::new();
    for page in 1..=1000 {
        let response = client
            .installations(access_token, page)
            .await
            .map_err(github_error)?;
        let count = response.installations.len();
        result.extend(response.installations);
        if count == 0 || result.len() as u64 >= response.total_count {
            return Ok(result);
        }
    }
    Err(api_error(
        StatusCode::BAD_GATEWAY,
        "github_pagination_limit",
    ))
}

async fn all_installation_repositories(
    client: &chetap_factory_provider_github::GitHubAppClient,
    access_token: &str,
    installation_id: u64,
) -> Result<Vec<chetap_factory_provider_github::GitHubRepository>, (StatusCode, Json<ApiError>)> {
    let mut result = Vec::new();
    for page in 1..=1000 {
        let response = client
            .installation_repositories(access_token, installation_id, page)
            .await
            .map_err(github_error)?;
        let count = response.repositories.len();
        result.extend(response.repositories);
        if count == 0 || result.len() as u64 >= response.total_count {
            return Ok(result);
        }
    }
    Err(api_error(
        StatusCode::BAD_GATEWAY,
        "github_pagination_limit",
    ))
}

async fn verify_cloudflare_resources(
    state: &AppState,
    connection: &chetap_factory_core::ProviderConnection,
    resources: &[ProviderResource],
) -> Result<Vec<ProviderCapability>, (StatusCode, Json<ApiError>)> {
    let client = state.cloudflare.as_ref().ok_or_else(|| {
        api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "cloudflare_oauth_not_configured",
        )
    })?;
    let tokens = load_cloudflare_tokens(state, client, connection).await?;
    let allowed =
        chetap_factory_provider_cloudflare::CloudflareOAuthClient::capabilities_for_scopes(
            &connection.granted_scopes,
        );
    // Capabilities reflect provider grants, while the selected resource list
    // independently limits which accounts/zones a future operation may target.
    // Keep read capabilities stable when a user saves a partial selection so
    // they can return later and discover additional child resources.
    let mut capabilities = allowed.clone();
    let mut unique = HashSet::new();

    for resource in resources {
        if !unique.insert((resource.kind, resource.external_id.as_str())) {
            return Err(api_error(StatusCode::BAD_REQUEST, "duplicate_resource"));
        }
        match resource.kind {
            ProviderResourceKind::CloudflareAccount => {
                if resource.parent_id.is_some()
                    || !allowed.contains(&ProviderCapability::CloudflareReadAccounts)
                {
                    return Err(api_error(StatusCode::FORBIDDEN, "cloudflare_scope_missing"));
                }
                let page = client
                    .accounts(&tokens.access_token, 1)
                    .await
                    .map_err(cloudflare_error)?;
                if !page
                    .items
                    .iter()
                    .any(|item| item.id == resource.external_id)
                {
                    return Err(api_error(
                        StatusCode::NOT_FOUND,
                        "cloudflare_account_not_found",
                    ));
                }
                append_capabilities(
                    &mut capabilities,
                    vec![ProviderCapability::CloudflareReadAccounts],
                );
            }
            ProviderResourceKind::CloudflareZone => {
                let account_id = resource
                    .parent_id
                    .as_deref()
                    .ok_or_else(|| api_error(StatusCode::BAD_REQUEST, "zone_parent_required"))?;
                if !allowed.contains(&ProviderCapability::CloudflareReadZones) {
                    return Err(api_error(StatusCode::FORBIDDEN, "cloudflare_scope_missing"));
                }
                let page = client
                    .zones(&tokens.access_token, account_id, 1)
                    .await
                    .map_err(cloudflare_error)?;
                if !page
                    .items
                    .iter()
                    .any(|item| item.id == resource.external_id)
                {
                    return Err(api_error(
                        StatusCode::NOT_FOUND,
                        "cloudflare_zone_not_in_account",
                    ));
                }
                append_capabilities(
                    &mut capabilities,
                    vec![ProviderCapability::CloudflareReadZones],
                );
            }
            ProviderResourceKind::CloudflarePagesProject
            | ProviderResourceKind::CloudflareWorker => {
                return Err(api_error(
                    StatusCode::NOT_IMPLEMENTED,
                    "resource_discovery_not_implemented",
                ));
            }
            _ => {
                return Err(api_error(
                    StatusCode::BAD_REQUEST,
                    "resource_provider_mismatch",
                ));
            }
        }
    }

    Ok(capabilities)
}

fn append_capabilities(
    destination: &mut Vec<ProviderCapability>,
    additions: Vec<ProviderCapability>,
) {
    for capability in additions {
        if !destination.contains(&capability) {
            destination.push(capability);
        }
    }
}

pub(crate) async fn integration_disconnect(
    State(state): State<AppState>,
    Path(connection_id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ApiError>)> {
    let connection = {
        let store = state.store.lock().await;
        store
            .get_provider_connection(&connection_id)
            .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error"))?
            .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "connection_not_found"))?
    };

    if connection.provider == ProviderKind::Cloudflare {
        if let (Some(client), Ok(tokens)) = (
            state.cloudflare.as_ref(),
            chetap_factory_core::ProviderTokenSet::restore(
                state.credential_store.as_ref(),
                connection.credential_reference(),
            ),
        ) {
            let token = tokens
                .refresh_token
                .as_deref()
                .unwrap_or(&tokens.access_token);
            let _ = client.revoke_token(token).await;
        }
    }

    // Delete the OS credential before removing its SQLite reference. If the
    // credential manager fails, keep the row and mark it for reauthorization
    // rather than leaving an unreachable orphan secret behind.
    if state
        .credential_store
        .delete_secret(connection.credential_reference())
        .is_err()
    {
        let _ = state
            .store
            .lock()
            .await
            .mark_provider_connection_needs_attention(&connection_id);
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "credential_cleanup_failed",
        ));
    }

    let removal = state
        .store
        .lock()
        .await
        .remove_provider_connection(&connection_id);
    match removal {
        Ok(Some(_)) => {}
        Ok(None) => {
            // Another local request already removed the record. The credential
            // is gone, so this disconnect request is effectively complete.
        }
        Err(_) => {
            let _ = state
                .store
                .lock()
                .await
                .mark_provider_connection_needs_attention(&connection_id);
            return Err(api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error"));
        }
    }

    Ok(Json(serde_json::json!({ "disconnected": true })))
}

fn github_error(
    error: chetap_factory_provider_github::GitHubProviderError,
) -> (StatusCode, Json<ApiError>) {
    match error {
        chetap_factory_provider_github::GitHubProviderError::HttpStatus(401) => {
            api_error(StatusCode::UNAUTHORIZED, "github_authorization_expired")
        }
        chetap_factory_provider_github::GitHubProviderError::HttpStatus(403) => {
            api_error(StatusCode::FORBIDDEN, "github_permission_denied")
        }
        chetap_factory_provider_github::GitHubProviderError::Transport => {
            api_error(StatusCode::BAD_GATEWAY, "github_unreachable")
        }
        _ => api_error(StatusCode::BAD_GATEWAY, "github_request_failed"),
    }
}

fn cloudflare_error(
    error: chetap_factory_provider_cloudflare::CloudflareProviderError,
) -> (StatusCode, Json<ApiError>) {
    match error {
        chetap_factory_provider_cloudflare::CloudflareProviderError::HttpStatus(401) => {
            api_error(StatusCode::UNAUTHORIZED, "cloudflare_authorization_expired")
        }
        chetap_factory_provider_cloudflare::CloudflareProviderError::HttpStatus(403) => {
            api_error(StatusCode::FORBIDDEN, "cloudflare_permission_denied")
        }
        chetap_factory_provider_cloudflare::CloudflareProviderError::Transport => {
            api_error(StatusCode::BAD_GATEWAY, "cloudflare_unreachable")
        }
        _ => api_error(StatusCode::BAD_GATEWAY, "cloudflare_request_failed"),
    }
}
