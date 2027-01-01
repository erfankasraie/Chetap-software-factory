use std::{
    collections::HashMap,
    fmt,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use reqwest::{Client, Url, header};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroize;
use chetap_factory_core::{ProviderCapability, ProviderTokenSet};

const DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
const ACCESS_TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const API_BASE_URL: &str = "https://api.github.com";
const API_VERSION: &str = "2026-03-10";

#[derive(Debug, Error)]
pub enum GitHubProviderError {
    #[error("GitHub App client ID is missing or invalid")]
    InvalidClientId,
    #[error("the local system clock is before the Unix epoch")]
    InvalidSystemTime,
    #[error("GitHub returned an invalid device authorization response")]
    InvalidDeviceResponse,
    #[error("GitHub authorization was denied by the user")]
    AccessDenied,
    #[error("GitHub Device Flow is not enabled for the registered App")]
    DeviceFlowDisabled,
    #[error("GitHub device authorization code has expired")]
    DeviceCodeExpired,
    #[error("GitHub rejected the authorization request")]
    AuthorizationRejected,
    #[error("GitHub API returned HTTP status {0}")]
    HttpStatus(u16),
    #[error("GitHub returned an unexpected response")]
    InvalidResponse,
    #[error("could not communicate with GitHub")]
    Transport,
}

#[derive(Clone)]
pub struct GitHubAppClient {
    client_id: String,
    http: Client,
}

impl GitHubAppClient {
    pub fn new(client_id: impl Into<String>) -> Result<Self, GitHubProviderError> {
        let client_id = client_id.into();
        if client_id.trim().is_empty()
            || client_id.len() > 256
            || client_id.chars().any(char::is_control)
        {
            return Err(GitHubProviderError::InvalidClientId);
        }

        let http = Client::builder()
            .user_agent("Chetap-Software-Factory")
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| GitHubProviderError::Transport)?;
        Ok(Self { client_id, http })
    }

    /// Start GitHub App Device Flow. offline_access requests expiring access
    /// and refresh tokens; it does not grant repository permissions.
    pub async fn begin_device_authorization(
        &self,
    ) -> Result<DeviceAuthorization, GitHubProviderError> {
        let response = self
            .http
            .post(DEVICE_CODE_URL)
            .header(header::ACCEPT, "application/json")
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("scope", "offline_access"),
            ])
            .send()
            .await
            .map_err(|_| GitHubProviderError::Transport)?;

        if !response.status().is_success() {
            return Err(GitHubProviderError::HttpStatus(
                response.status().as_u16(),
            ));
        }
        let payload: DeviceAuthorizationPayload = response
            .json()
            .await
            .map_err(|_| GitHubProviderError::InvalidResponse)?;

        if payload.device_code.is_empty()
            || payload.user_code.is_empty()
            || payload.expires_in == 0
            || payload.interval == 0
        {
            return Err(GitHubProviderError::InvalidDeviceResponse);
        }

        let verification_uri = Url::parse(&payload.verification_uri)
            .map_err(|_| GitHubProviderError::InvalidDeviceResponse)?;
        if verification_uri.scheme() != "https"
            || verification_uri.host_str() != Some("github.com")
            || verification_uri.path() != "/login/device"
        {
            return Err(GitHubProviderError::InvalidDeviceResponse);
        }

        let requested_at_unix = unix_now()?;
        let expires_at_unix = requested_at_unix
            .checked_add(i64::try_from(payload.expires_in).unwrap_or(i64::MAX))
            .ok_or(GitHubProviderError::InvalidDeviceResponse)?;

        Ok(DeviceAuthorization {
            device_code: payload.device_code,
            user_code: payload.user_code,
            verification_uri: verification_uri.to_string(),
            interval_seconds: payload.interval.max(1),
            expires_at_unix,
        })
    }

    /// Poll exactly once. The caller must wait for interval_seconds between
    /// polls; a slow_down response adds GitHub's required five-second increment.
    pub async fn poll_device_authorization(
        &self,
        authorization: &mut DeviceAuthorization,
        now_unix: i64,
    ) -> Result<DevicePollOutcome, GitHubProviderError> {
        if now_unix >= authorization.expires_at_unix {
            return Ok(DevicePollOutcome::Expired);
        }

        let response = self
            .http
            .post(ACCESS_TOKEN_URL)
            .header(header::ACCEPT, "application/json")
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("device_code", authorization.device_code.as_str()),
                (
                    "grant_type",
                    "urn:ietf:params:oauth:grant-type:device_code",
                ),
            ])
            .send()
            .await
            .map_err(|_| GitHubProviderError::Transport)?;

        if !response.status().is_success() {
            return Err(GitHubProviderError::HttpStatus(
                response.status().as_u16(),
            ));
        }
        let payload: DeviceTokenPayload = response
            .json()
            .await
            .map_err(|_| GitHubProviderError::InvalidResponse)?;

        if let Some(error) = payload.error.as_deref() {
            return match error {
                "authorization_pending" => Ok(DevicePollOutcome::Pending {
                    interval_seconds: authorization.interval_seconds,
                }),
                "slow_down" => {
                    authorization.interval_seconds =
                        authorization.interval_seconds.saturating_add(5);
                    Ok(DevicePollOutcome::Pending {
                        interval_seconds: authorization.interval_seconds,
                    })
                }
                "expired_token" => Ok(DevicePollOutcome::Expired),
                "access_denied" => Ok(DevicePollOutcome::Denied),
                "device_flow_disabled" => Err(GitHubProviderError::DeviceFlowDisabled),
                _ => Err(GitHubProviderError::AuthorizationRejected),
            };
        }

        let token = payload
            .into_token_response()
            .ok_or(GitHubProviderError::InvalidResponse)?;
        Ok(DevicePollOutcome::Authorized(token))
    }

    /// Refresh an expiring GitHub App user access token. Device Flow user
    /// refresh uses the public client ID and does not require an embedded secret.
    pub async fn refresh_user_token(
        &self,
        refresh_token: &str,
    ) -> Result<GitHubTokenResponse, GitHubProviderError> {
        if refresh_token.is_empty() {
            return Err(GitHubProviderError::InvalidResponse);
        }
        let response = self
            .http
            .post(ACCESS_TOKEN_URL)
            .header(header::ACCEPT, "application/json")
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
            ])
            .send()
            .await
            .map_err(|_| GitHubProviderError::Transport)?;

        if !response.status().is_success() {
            return Err(GitHubProviderError::HttpStatus(
                response.status().as_u16(),
            ));
        }
        let payload: DeviceTokenPayload = response
            .json()
            .await
            .map_err(|_| GitHubProviderError::InvalidResponse)?;
        if payload.error.is_some() {
            return Err(GitHubProviderError::AuthorizationRejected);
        }
        payload
            .into_token_response()
            .ok_or(GitHubProviderError::InvalidResponse)
    }

    pub async fn authenticated_user(
        &self,
        access_token: &str,
    ) -> Result<GitHubUser, GitHubProviderError> {
        self.api_get("/user", access_token).await
    }

    pub async fn installations(
        &self,
        access_token: &str,
        page: u32,
    ) -> Result<GitHubInstallationPage, GitHubProviderError> {
        let path = format!("/user/installations?per_page=100&page={}", page.max(1));
        self.api_get(&path, access_token).await
    }

    pub async fn installation_repositories(
        &self,
        access_token: &str,
        installation_id: u64,
        page: u32,
    ) -> Result<GitHubRepositoryPage, GitHubProviderError> {
        if installation_id == 0 {
            return Err(GitHubProviderError::InvalidResponse);
        }
        let path = format!(
            "/user/installations/{installation_id}/repositories?per_page=100&page={}",
            page.max(1)
        );
        self.api_get(&path, access_token).await
    }

    async fn api_get<T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        access_token: &str,
    ) -> Result<T, GitHubProviderError> {
        if access_token.is_empty() {
            return Err(GitHubProviderError::InvalidResponse);
        }

        let url = Url::parse(API_BASE_URL)
            .map_err(|_| GitHubProviderError::InvalidResponse)?
            .join(path)
            .map_err(|_| GitHubProviderError::InvalidResponse)?;

        let response = self
            .http
            .get(url)
            .bearer_auth(access_token)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION)
            .send()
            .await
            .map_err(|_| GitHubProviderError::Transport)?;

        if !response.status().is_success() {
            return Err(GitHubProviderError::HttpStatus(
                response.status().as_u16(),
            ));
        }

        response
            .json()
            .await
            .map_err(|_| GitHubProviderError::InvalidResponse)
    }
}

impl fmt::Debug for GitHubAppClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GitHubAppClient")
            .field("client_id", &"[configured]")
            .finish()
    }
}

fn unix_now() -> Result<i64, GitHubProviderError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .map_err(|_| GitHubProviderError::InvalidSystemTime)
}

pub struct DeviceAuthorization {
    device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub interval_seconds: u64,
    pub expires_at_unix: i64,
}

impl fmt::Debug for DeviceAuthorization {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeviceAuthorization")
            .field("device_code", &"[redacted]")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("interval_seconds", &self.interval_seconds)
            .field("expires_at_unix", &self.expires_at_unix)
            .finish()
    }
}

impl Drop for DeviceAuthorization {
    fn drop(&mut self) {
        self.device_code.zeroize();
        self.user_code.zeroize();
    }
}

pub enum DevicePollOutcome {
    Pending { interval_seconds: u64 },
    Expired,
    Denied,
    Authorized(GitHubTokenResponse),
}

impl fmt::Debug for DevicePollOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pending { interval_seconds } => formatter
                .debug_struct("Pending")
                .field("interval_seconds", interval_seconds)
                .finish(),
            Self::Expired => formatter.write_str("Expired"),
            Self::Denied => formatter.write_str("Denied"),
            Self::Authorized(_) => formatter.write_str("Authorized([redacted token])"),
        }
    }
}

pub struct GitHubTokenResponse {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub token_type: String,
    pub expires_in: Option<u64>,
    pub refresh_token_expires_in: Option<u64>,
}

impl fmt::Debug for GitHubTokenResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GitHubTokenResponse")
            .field("access_token", &"[redacted]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[redacted]"),
            )
            .field("token_type", &self.token_type)
            .field("expires_in", &self.expires_in)
            .field("refresh_token_expires_in", &self.refresh_token_expires_in)
            .finish()
    }
}

impl GitHubTokenResponse {
    pub fn into_core_token_set(
        mut self,
        now_unix: i64,
    ) -> Result<ProviderTokenSet, GitHubProviderError> {
        if self.access_token.is_empty() || self.token_type.is_empty() {
            return Err(GitHubProviderError::InvalidResponse);
        }
        let expires_at_unix = self.expires_in.and_then(|seconds| {
            now_unix.checked_add(seconds.min(i64::MAX as u64) as i64)
        });
        let refresh_token_expires_at_unix = self.refresh_token_expires_in.and_then(|seconds| {
            now_unix.checked_add(seconds.min(i64::MAX as u64) as i64)
        });
        Ok(ProviderTokenSet {
            access_token: std::mem::take(&mut self.access_token),
            refresh_token: self.refresh_token.take(),
            token_type: std::mem::take(&mut self.token_type),
            expires_at_unix,
            refresh_token_expires_at_unix,
        })
    }

    pub fn expiry_timestamps(&self, now_unix: i64) -> (Option<i64>, Option<i64>) {
        let access = self
            .expires_in
            .and_then(|seconds| now_unix.checked_add(seconds.min(i64::MAX as u64) as i64));
        let refresh = self.refresh_token_expires_in.and_then(|seconds| {
            now_unix.checked_add(seconds.min(i64::MAX as u64) as i64)
        });
        (access, refresh)
    }
}

impl Drop for GitHubTokenResponse {
    fn drop(&mut self) {
        self.access_token.zeroize();
        if let Some(token) = self.refresh_token.as_mut() {
            token.zeroize();
        }
        self.token_type.zeroize();
    }
}

#[derive(Deserialize)]
struct DeviceAuthorizationPayload {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

#[derive(Deserialize)]
struct DeviceTokenPayload {
    access_token: Option<String>,
    refresh_token: Option<String>,
    token_type: Option<String>,
    expires_in: Option<u64>,
    refresh_token_expires_in: Option<u64>,
    error: Option<String>,
}

impl DeviceTokenPayload {
    fn into_token_response(self) -> Option<GitHubTokenResponse> {
        let access_token = self.access_token.filter(|value| !value.is_empty())?;
        let token_type = self.token_type.filter(|value| !value.is_empty())?;
        Some(GitHubTokenResponse {
            access_token,
            refresh_token: self.refresh_token.filter(|value| !value.is_empty()),
            token_type,
            expires_in: self.expires_in,
            refresh_token_expires_in: self.refresh_token_expires_in,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GitHubUser {
    pub id: u64,
    pub login: String,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GitHubInstallationPage {
    pub total_count: u64,
    pub installations: Vec<GitHubInstallation>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GitHubInstallation {
    pub id: u64,
    pub account: GitHubAccount,
    pub app_id: u64,
    pub repository_selection: String,
    pub permissions: HashMap<String, String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GitHubAccount {
    pub id: u64,
    pub login: String,
    #[serde(rename = "type")]
    pub account_type: String,
    pub avatar_url: Option<String>,
}

impl GitHubInstallation {
    /// Derive only the capabilities granted by the installation's fine-grained
    /// App permissions. User access is intersected by GitHub on every API call.
    pub fn granted_capabilities(&self) -> Vec<ProviderCapability> {
        let permission = |key: &str| self.permissions.get(key).map(String::as_str);
        let mut result = Vec::new();

        if matches!(permission("metadata"), Some("read" | "write")) {
            result.push(ProviderCapability::GitHubReadRepositories);
        }
        if matches!(permission("pull_requests"), Some("read" | "write")) {
            result.push(ProviderCapability::GitHubReadPullRequests);
        }
        if permission("contents") == Some("write") {
            result.push(ProviderCapability::GitHubPushBranches);
        }
        if permission("pull_requests") == Some("write") {
            result.push(ProviderCapability::GitHubCreatePullRequests);
        }
        if permission("checks") == Some("write") {
            result.push(ProviderCapability::GitHubPublishChecks);
        }
        result
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GitHubRepositoryPage {
    pub total_count: u64,
    pub repositories: Vec<GitHubRepository>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GitHubRepository {
    pub id: u64,
    pub name: String,
    pub full_name: String,
    pub private: bool,
    pub default_branch: Option<String>,
    pub html_url: String,
    pub archived: bool,
}


#[cfg(test)]
mod tests {
    use super::GitHubInstallation;
    use std::collections::HashMap;
    use chetap_factory_core::ProviderCapability;

    fn installation(permissions: &[(&str, &str)]) -> GitHubInstallation {
        GitHubInstallation {
            id: 7,
            account: super::GitHubAccount {
                id: 8,
                login: "example-org".to_owned(),
                account_type: "Organization".to_owned(),
                avatar_url: None,
            },
            app_id: 9,
            repository_selection: "selected".to_owned(),
            permissions: permissions
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect::<HashMap<_, _>>(),
        }
    }

    #[test]
    fn derives_only_fine_grained_installation_capabilities() {
        let value = installation(&[
            ("metadata", "read"),
            ("pull_requests", "write"),
            ("contents", "write"),
            ("checks", "read"),
        ]);
        assert_eq!(
            value.granted_capabilities(),
            vec![
                ProviderCapability::GitHubReadRepositories,
                ProviderCapability::GitHubReadPullRequests,
                ProviderCapability::GitHubPushBranches,
                ProviderCapability::GitHubCreatePullRequests,
            ]
        );
    }

    #[test]
    fn read_only_permissions_never_enable_writes() {
        let value = installation(&[
            ("metadata", "read"),
            ("pull_requests", "read"),
            ("contents", "read"),
            ("checks", "read"),
        ]);
        assert_eq!(
            value.granted_capabilities(),
            vec![
                ProviderCapability::GitHubReadRepositories,
                ProviderCapability::GitHubReadPullRequests,
            ]
        );
    }
}
