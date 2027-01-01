use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chetap_factory_core::{
    CredentialStore, ProviderConnectionDraft, ProviderKind, ProviderTokenSet,
};
use chetap_factory_provider_github::{
    DevicePollOutcome, GitHubAppClient, GitHubProviderError, GitHubRepositoryPage,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroize;

use crate::{
    AppState, PendingGitHubDeviceFlow,
    integrations::{
        ApiError, ConnectionSummary, api_error, get_connection, unix_now,
    },
};

#[derive(Debug, Serialize)]
pub(crate) struct DeviceStartResponse {
    flow_id: String,
    user_code: String,
    verification_uri: String,
    interval_seconds: u64,
    expires_at_unix: i64,
}

pub(crate) async fn github_device_start(
    State(state): State<AppState>,
) -> Result<Json<DeviceStartResponse>, (StatusCode, Json<ApiError>)> {
    let client = state.github.as_ref().ok_or_else(|| {
        api_error(StatusCode::SERVICE_UNAVAILABLE, "github_app_not_configured")
    })?;
    let authorization = client
        .begin_device_authorization()
        .await
        .map_err(github_error)?;

    let flow_id = Uuid::new_v4().to_string();
    let response = DeviceStartResponse {
        flow_id: flow_id.clone(),
        user_code: authorization.user_code.clone(),
        verification_uri: authorization.verification_uri.clone(),
        interval_seconds: authorization.interval_seconds,
        expires_at_unix: authorization.expires_at_unix,
    };

    let mut pending = state.pending_github.lock().await;
    let now = unix_now()?;
    pending.retain(|_, flow| flow.authorization.expires_at_unix > now);
    let interval_seconds = authorization.interval_seconds;
    pending.insert(
        flow_id,
        PendingGitHubDeviceFlow {
            authorization,
            next_poll_at_unix: now.saturating_add(i64::try_from(interval_seconds).unwrap_or(i64::MAX)),
        },
    );
    Ok(Json(response))
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum DevicePollResponse {
    Pending { interval_seconds: u64 },
    Expired,
    Denied,
    Connected {
        connection: ConnectionSummary,
        login: String,
        avatar_url: Option<String>,
        installations: Vec<InstallationSummary>,
    },
}

#[derive(Debug, Serialize)]
pub(crate) struct InstallationSummary {
    id: String,
    account_login: String,
    account_name: String,
    account_type: String,
    repository_selection: String,
    permissions: Vec<(String, String)>,
}

impl From<&chetap_factory_provider_github::GitHubInstallation> for InstallationSummary {
    fn from(installation: &chetap_factory_provider_github::GitHubInstallation) -> Self {
        let mut permissions = installation
            .permissions
            .iter()
            .map(|(name, access)| (name.clone(), access.clone()))
            .collect::<Vec<_>>();
        permissions.sort_by(|left, right| left.0.cmp(&right.0));
        Self {
            id: installation.id.to_string(),
            account_login: installation.account.login.clone(),
            account_name: installation.account.login.clone(),
            account_type: installation.account.account_type.clone(),
            repository_selection: installation.repository_selection.clone(),
            permissions,
        }
    }
}

pub(crate) async fn github_device_poll(
    State(state): State<AppState>,
    Path(flow_id): Path<String>,
) -> Result<Json<DevicePollResponse>, (StatusCode, Json<ApiError>)> {
    let client = state.github.as_ref().ok_or_else(|| {
        api_error(StatusCode::SERVICE_UNAVAILABLE, "github_app_not_configured")
    })?;

    let mut flow = state
        .pending_github
        .lock()
        .await
        .remove(&flow_id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "device_flow_not_found"))?;

    let now = unix_now()?;
    if now < flow.next_poll_at_unix {
        let remaining = u64::try_from(flow.next_poll_at_unix - now).unwrap_or(1);
        let interval_seconds = remaining.max(1);
        state.pending_github.lock().await.insert(flow_id, flow);
        return Ok(Json(DevicePollResponse::Pending { interval_seconds }));
    }

    let poll = match client
        .poll_device_authorization(&mut flow.authorization, now)
        .await
    {
        Ok(poll) => poll,
        Err(error) => {
            state.pending_github.lock().await.insert(flow_id, flow);
            return Err(github_error(error));
        }
    };

    match poll {
        DevicePollOutcome::Pending { interval_seconds } => {
            flow.next_poll_at_unix = now.saturating_add(i64::try_from(interval_seconds).unwrap_or(i64::MAX));
            state
                .pending_github
                .lock()
                .await
                .insert(flow_id, flow);
            Ok(Json(DevicePollResponse::Pending { interval_seconds }))
        }
        DevicePollOutcome::Expired => Ok(Json(DevicePollResponse::Expired)),
        DevicePollOutcome::Denied => Ok(Json(DevicePollResponse::Denied)),
        DevicePollOutcome::Authorized(token_response) => {
            let (expires_at_unix, refresh_token_expires_at_unix) =
                token_response.expiry_timestamps(now);
            let mut token_set = token_response
                .into_core_token_set(now)
                .map_err(github_error)?;

            let user = match client.authenticated_user(&token_set.access_token).await {
                Ok(user) => user,
                Err(error) => {
                    return Err(github_error(error));
                }
            };
            let installations = client
                .installations(&token_set.access_token, 1)
                .await
                .map_err(github_error)?;

            let credential_ref = token_set
                .persist(state.credential_store.as_ref())
                .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "credential_store_error"))?;

            let draft = ProviderConnectionDraft {
                provider: ProviderKind::GitHub,
                external_account_id: user.id.to_string(),
                display_name: user
                    .name
                    .clone()
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| user.login.clone()),
                granted_scopes: Vec::new(),
                capabilities: Vec::new(),
                resources: Vec::new(),
                credential_ref: credential_ref.clone(),
                expires_at_unix,
                has_refresh_token: token_set.refresh_token.is_some(),
                refresh_token_expires_at_unix,
            };

            let saved = {
                let mut store = state.store.lock().await;
                match store.save_provider_connection(draft) {
                    Ok(saved) => {
                        let _ = store.mark_provider_connection_verified(
                            &saved.connection.id,
                            now,
                            expires_at_unix,
                        );
                        saved
                    }
                    Err(_) => {
                        let _ = state
                            .credential_store
                            .delete_secret(&credential_ref);
                        return Err(api_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "store_error",
                        ));
                    }
                }
            };

            if saved.cleanup_replaced_credential(state.credential_store.as_ref()).is_err() {
                // The newly committed credential is valid. A stale old keychain
                // item is harmless but is surfaced in diagnostics in later versions.
            }

            token_set.access_token.zeroize();
            if let Some(refresh_token) = token_set.refresh_token.as_mut() {
                refresh_token.zeroize();
            }

            Ok(Json(DevicePollResponse::Connected {
                connection: ConnectionSummary::from(&saved.connection),
                login: user.login,
                avatar_url: user.avatar_url,
                installations: installations
                    .installations
                    .iter()
                    .map(InstallationSummary::from)
                    .collect(),
            }))
        }
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct PageQuery {
    page: Option<u32>,
}

#[derive(Debug, Serialize)]
pub(crate) struct InstallationsResponse {
    items: Vec<InstallationSummary>,
    page: u32,
    total_count: u64,
}

pub(crate) async fn github_installations(
    State(state): State<AppState>,
    Path(connection_id): Path<String>,
    Query(query): Query<PageQuery>,
) -> Result<Json<InstallationsResponse>, (StatusCode, Json<ApiError>)> {
    let client = state.github.as_ref().ok_or_else(|| {
        api_error(StatusCode::SERVICE_UNAVAILABLE, "github_app_not_configured")
    })?;
    let connection = get_connection(&state.store, &connection_id, ProviderKind::GitHub).await?;
    let tokens = load_github_tokens(&state, client, &connection).await?;
    let page = query.page.unwrap_or(1).clamp(1, 10_000);
    let installations = client
        .installations(&tokens.access_token, page)
        .await
        .map_err(github_error)?;
    Ok(Json(InstallationsResponse {
        items: installations
            .installations
            .iter()
            .map(InstallationSummary::from)
            .collect(),
        page,
        total_count: installations.total_count,
    }))
}

#[derive(Debug, Serialize)]
pub(crate) struct RepositoriesResponse {
    items: Vec<chetap_factory_provider_github::GitHubRepository>,
    page: u32,
    total_count: u64,
}

pub(crate) async fn github_repositories(
    State(state): State<AppState>,
    Path((connection_id, installation_id)): Path<(String, u64)>,
    Query(query): Query<PageQuery>,
) -> Result<Json<RepositoriesResponse>, (StatusCode, Json<ApiError>)> {
    let client = state.github.as_ref().ok_or_else(|| {
        api_error(StatusCode::SERVICE_UNAVAILABLE, "github_app_not_configured")
    })?;
    let connection = get_connection(&state.store, &connection_id, ProviderKind::GitHub).await?;
    let tokens = load_github_tokens(&state, client, &connection).await?;

    let page = query.page.unwrap_or(1).clamp(1, 10_000);
    let selected_installation = client
        .installations(&tokens.access_token, 1)
        .await
        .map_err(github_error)?
        .installations
        .into_iter()
        .any(|installation| installation.id == installation_id);
    if !selected_installation {
        return Err(api_error(StatusCode::NOT_FOUND, "installation_not_found"));
    }

    let repositories: GitHubRepositoryPage = client
        .installation_repositories(&tokens.access_token, installation_id, page)
        .await
        .map_err(github_error)?;
    Ok(Json(RepositoriesResponse {
        items: repositories.repositories,
        page,
        total_count: repositories.total_count,
    }))
}

pub(crate) async fn load_github_tokens(
    state: &AppState,
    client: &GitHubAppClient,
    connection: &chetap_factory_core::ProviderConnection,
) -> Result<ProviderTokenSet, (StatusCode, Json<ApiError>)> {
    // Serialize token refresh and reload the active credential reference. This
    // prevents concurrent requests from rotating the same one-time refresh token.
    let _refresh_guard = state.provider_refresh_lock.lock().await;
    let latest_connection = {
        let store = state.store.lock().await;
        store
            .get_provider_connection(&connection.id)
            .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error"))?
            .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "connection_not_found"))?
    };
    let mut tokens = ProviderTokenSet::restore(
        state.credential_store.as_ref(),
        latest_connection.credential_reference(),
    )
    .map_err(|_| api_error(StatusCode::UNAUTHORIZED, "credential_unavailable"))?;

    let now = unix_now()?;
    if tokens.expires_at_unix.is_none_or(|expiry| expiry > now + 60) {
        return Ok(tokens);
    }

    let Some(refresh_token) = tokens.refresh_token.as_deref() else {
        let _ = state
            .store
            .lock()
            .await
            .mark_provider_connection_needs_attention(&connection.id);
        return Err(api_error(StatusCode::UNAUTHORIZED, "reconnect_required"));
    };

    if tokens
        .refresh_token_expires_at_unix
        .is_some_and(|expiry| expiry <= now)
    {
        let _ = state
            .store
            .lock()
            .await
            .mark_provider_connection_needs_attention(&connection.id);
        return Err(api_error(StatusCode::UNAUTHORIZED, "reconnect_required"));
    }

    let refreshed = match client.refresh_user_token(refresh_token).await {
        Ok(tokens) => tokens,
        Err(GitHubProviderError::AuthorizationRejected | GitHubProviderError::HttpStatus(401)) => {
            let _ = state
                .store
                .lock()
                .await
                .mark_provider_connection_needs_attention(&connection.id);
            return Err(api_error(StatusCode::UNAUTHORIZED, "reconnect_required"));
        }
        Err(error) => return Err(github_error(error)),
    };
    let mut refreshed_tokens = refreshed
        .into_core_token_set(now)
        .map_err(github_error)?;

    // Preserve an existing refresh token when the provider omits an optional
    // replacement field. If a newly rotated token omits its lifetime, retain
    // the previously known expiry as a conservative upper bound.
    if refreshed_tokens.refresh_token.is_none() {
        refreshed_tokens.refresh_token = tokens.refresh_token.take();
    }
    if refreshed_tokens.refresh_token_expires_at_unix.is_none() {
        refreshed_tokens.refresh_token_expires_at_unix =
            tokens.refresh_token_expires_at_unix;
    }
    let access_expiry = refreshed_tokens.expires_at_unix;
    let refresh_expiry = refreshed_tokens.refresh_token_expires_at_unix;

    // Verify the rotated token before changing SQLite's active reference.
    client
        .authenticated_user(&refreshed_tokens.access_token)
        .await
        .map_err(github_error)?;

    let new_reference = refreshed_tokens
        .persist(state.credential_store.as_ref())
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "credential_store_error"))?;
    let old_reference = {
        let mut store = state.store.lock().await;
        match store.rotate_provider_credential(
            &connection.id,
            new_reference.clone(),
            access_expiry,
            refreshed_tokens.refresh_token.is_some(),
            refresh_expiry,
        ) {
            Ok(Some(old)) => {
                let _ = store.mark_provider_connection_verified(
                    &connection.id,
                    now,
                    access_expiry,
                );
                old
            }
            _ => {
                let _ = state
                    .credential_store
                    .delete_secret(&new_reference);
                return Err(api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error"));
            }
        }
    };
    let _ = state
        .credential_store
        .delete_secret(&old_reference);
    tokens = refreshed_tokens;
    Ok(tokens)
}

fn github_error(
    error: GitHubProviderError,
) -> (StatusCode, Json<ApiError>) {
    match error {
        GitHubProviderError::DeviceFlowDisabled => {
            api_error(StatusCode::SERVICE_UNAVAILABLE, "github_device_flow_disabled")
        }
        GitHubProviderError::HttpStatus(401) => {
            api_error(StatusCode::UNAUTHORIZED, "github_authorization_expired")
        }
        GitHubProviderError::HttpStatus(403) => {
            api_error(StatusCode::FORBIDDEN, "github_permission_denied")
        }
        GitHubProviderError::Transport => {
            api_error(StatusCode::BAD_GATEWAY, "github_unreachable")
        }
        GitHubProviderError::InvalidClientId => {
            api_error(StatusCode::SERVICE_UNAVAILABLE, "github_app_not_configured")
        }
        GitHubProviderError::InvalidSystemTime => {
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "system_clock_error")
        }
        _ => api_error(StatusCode::BAD_GATEWAY, "github_request_failed"),
    }
}
