mod cloudflare;
mod github;
mod resources;

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::IntoResponse,
};
use chetap_factory_core::{
    FactoryCoreError, LocalStore, ProviderCapability, ProviderConnection,
    ProviderConnectionStatus, ProviderKind, ProviderResource, ProviderTokenSet,
};
use serde::Serialize;

use crate::AppState;

pub(crate) use cloudflare::{
    cloudflare_accounts, cloudflare_authorize, cloudflare_callback, cloudflare_zones,
};
pub(crate) use github::{
    github_device_poll, github_device_start, github_installations, github_repositories,
};
pub(crate) use resources::{integration_disconnect, resources_update};

#[derive(Debug, Serialize)]
pub(crate) struct ApiError {
    pub(crate) error: &'static str,
}

pub(crate) fn api_error(
    status: StatusCode,
    error: &'static str,
) -> (StatusCode, Json<ApiError>) {
    (status, Json(ApiError { error }))
}

#[derive(Debug, Serialize)]
pub(crate) struct ConnectionSummary {
    pub(crate) id: String,
    pub(crate) provider: ProviderKind,
    pub(crate) external_account_id: String,
    pub(crate) display_name: String,
    pub(crate) granted_scopes: Vec<String>,
    pub(crate) capabilities: Vec<ProviderCapability>,
    pub(crate) resources: Vec<ProviderResource>,
    pub(crate) status: ProviderConnectionStatus,
    pub(crate) connected_at_unix: i64,
    pub(crate) last_verified_at_unix: Option<i64>,
    pub(crate) expires_at_unix: Option<i64>,
    pub(crate) has_refresh_token: bool,
    pub(crate) refresh_token_expires_at_unix: Option<i64>,
}

impl From<&ProviderConnection> for ConnectionSummary {
    fn from(connection: &ProviderConnection) -> Self {
        Self {
            id: connection.id.clone(),
            provider: connection.provider,
            external_account_id: connection.external_account_id.clone(),
            display_name: connection.display_name.clone(),
            granted_scopes: connection.granted_scopes.clone(),
            capabilities: connection.capabilities.clone(),
            resources: connection.resources.clone(),
            status: connection.status,
            connected_at_unix: connection.connected_at_unix,
            last_verified_at_unix: connection.last_verified_at_unix,
            expires_at_unix: connection.expires_at_unix,
            has_refresh_token: connection.has_refresh_token,
            refresh_token_expires_at_unix: connection.refresh_token_expires_at_unix,
        }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct IntegrationsResponse {
    pub(crate) providers: ProviderAvailability,
    pub(crate) connections: Vec<ConnectionSummary>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ProviderAvailability {
    pub(crate) github_configured: bool,
    pub(crate) github_app_install_url: Option<String>,
    pub(crate) cloudflare_configured: bool,
}

pub(crate) async fn health() -> impl IntoResponse {
    (StatusCode::OK, Json(serde_json::json!({"status": "ok"})))
}

pub(crate) async fn integrations_list(
    State(state): State<AppState>,
) -> Result<Json<IntegrationsResponse>, (StatusCode, Json<ApiError>)> {
    let connections = {
        let store = state.store.lock().await;
        store
            .list_provider_connections()
            .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error"))?
    };

    Ok(Json(IntegrationsResponse {
        providers: ProviderAvailability {
            github_configured: state.github.is_some(),
            github_app_install_url: state.github_app_install_url.clone(),
            cloudflare_configured: state.cloudflare.is_some(),
        },
        connections: connections.iter().map(ConnectionSummary::from).collect(),
    }))
}

pub(crate) async fn get_connection(
    store: &tokio::sync::Mutex<LocalStore>,
    connection_id: &str,
    expected_provider: ProviderKind,
) -> Result<ProviderConnection, (StatusCode, Json<ApiError>)> {
    let connection = store
        .lock()
        .await
        .get_provider_connection(connection_id)
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error"))?
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "connection_not_found"))?;
    if connection.provider != expected_provider {
        return Err(api_error(StatusCode::NOT_FOUND, "connection_not_found"));
    }
    if connection.status == ProviderConnectionStatus::NeedsAttention {
        return Err(api_error(StatusCode::UNAUTHORIZED, "reconnect_required"));
    }
    if connection.status == ProviderConnectionStatus::PendingVerification {
        return Err(api_error(StatusCode::CONFLICT, "connection_pending_verification"));
    }
    Ok(connection)
}

pub(crate) fn unix_now() -> Result<i64, (StatusCode, Json<ApiError>)> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "system_clock_error"))
}

pub(crate) fn is_capability_for_provider(
    provider: ProviderKind,
    capability: ProviderCapability,
) -> bool {
    match provider {
        ProviderKind::GitHub => matches!(
            capability,
            ProviderCapability::GitHubReadRepositories
                | ProviderCapability::GitHubReadPullRequests
                | ProviderCapability::GitHubPushBranches
                | ProviderCapability::GitHubCreatePullRequests
                | ProviderCapability::GitHubPublishChecks
        ),
        ProviderKind::Cloudflare => matches!(
            capability,
            ProviderCapability::CloudflareReadAccounts
                | ProviderCapability::CloudflareReadZones
                | ProviderCapability::CloudflareDeployWorkers
                | ProviderCapability::CloudflareDeployPages
                | ProviderCapability::CloudflareManageDns
                | ProviderCapability::CloudflareManageTunnels
        ),
    }
}

/// Carry forward a refresh credential when a provider omits the optional
/// replacement fields in a successful refresh response.
pub(crate) fn preserve_refresh_token(
    previous: &mut ProviderTokenSet,
    refreshed: &mut ProviderTokenSet,
) {
    if refreshed.refresh_token.is_none() {
        refreshed.refresh_token = previous.refresh_token.take();
    }
    if refreshed.refresh_token_expires_at_unix.is_none() {
        refreshed.refresh_token_expires_at_unix =
            previous.refresh_token_expires_at_unix;
    }
}

pub(crate) fn core_error_response(
    _error: FactoryCoreError,
) -> (StatusCode, Json<ApiError>) {
    api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error")
}

#[cfg(test)]
mod tests {
    use super::preserve_refresh_token;
    use chetap_factory_core::ProviderTokenSet;

    fn token_set(
        access_token: &str,
        refresh_token: Option<&str>,
        expires_at_unix: Option<i64>,
        refresh_token_expires_at_unix: Option<i64>,
    ) -> ProviderTokenSet {
        ProviderTokenSet {
            access_token: access_token.to_owned(),
            refresh_token: refresh_token.map(str::to_owned),
            token_type: "Bearer".to_owned(),
            expires_at_unix,
            refresh_token_expires_at_unix,
        }
    }

    #[test]
    fn keeps_existing_refresh_token_when_provider_omits_replacement() {
        let mut previous = token_set("old-access", Some("old-refresh"), Some(100), Some(900));
        let mut refreshed = token_set("new-access", None, Some(200), None);

        preserve_refresh_token(&mut previous, &mut refreshed);

        assert_eq!(refreshed.access_token, "new-access");
        assert_eq!(refreshed.refresh_token.as_deref(), Some("old-refresh"));
        assert_eq!(refreshed.refresh_token_expires_at_unix, Some(900));
        assert!(previous.refresh_token.is_none());
    }

    #[test]
    fn prefers_rotated_refresh_token_and_its_expiry() {
        let mut previous = token_set("old-access", Some("old-refresh"), Some(100), Some(900));
        let mut refreshed = token_set("new-access", Some("rotated-refresh"), Some(200), Some(1200));

        preserve_refresh_token(&mut previous, &mut refreshed);

        assert_eq!(refreshed.refresh_token.as_deref(), Some("rotated-refresh"));
        assert_eq!(refreshed.refresh_token_expires_at_unix, Some(1200));
        assert_eq!(previous.refresh_token.as_deref(), Some("old-refresh"));
    }
}

