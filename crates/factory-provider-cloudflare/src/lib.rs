use std::{collections::HashSet, fmt};

use chetap_factory_core::{
    OAuthTransaction, OAuthTransactionError, ProviderCapability, ProviderTokenSet,
};
use reqwest::{Client, Url, header};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Host;
use zeroize::Zeroize;

const AUTHORIZATION_ENDPOINT: &str = "https://dash.cloudflare.com/oauth2/auth";
const TOKEN_ENDPOINT: &str = "https://dash.cloudflare.com/oauth2/token";
const REVOCATION_ENDPOINT: &str = "https://dash.cloudflare.com/oauth2/revoke";
const API_BASE_URL: &str = "https://api.cloudflare.com/client/v4/";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CloudflareProviderError {
    #[error("Cloudflare OAuth client configuration is invalid")]
    InvalidConfiguration,
    #[error("the callback URI must be an explicitly registered HTTP loopback URI")]
    InvalidRedirectUri,
    #[error("requested OAuth scope is not configured for this Chetap client")]
    UnsupportedScope,
    #[error("OAuth authorization code is invalid")]
    InvalidAuthorizationCode,
    #[error("OAuth callback state validation failed: {0}")]
    InvalidTransaction(#[from] OAuthTransactionError),
    #[error("Cloudflare OAuth authorization was rejected")]
    AuthorizationRejected,
    #[error("Cloudflare API returned HTTP status {0}")]
    HttpStatus(u16),
    #[error("Cloudflare API rejected the request")]
    ApiRejected,
    #[error("Cloudflare returned an unexpected response")]
    InvalidResponse,
    #[error("could not communicate with Cloudflare")]
    Transport,
}

#[derive(Clone)]
pub struct CloudflareOAuthClient {
    client_id: String,
    redirect_uri: String,
    available_scopes: Vec<String>,
    http: Client,
}

impl CloudflareOAuthClient {
    /// redirect_uri must be the exact loopback URI pre-registered by Chetap
    /// with the Cloudflare OAuth client. The application never invents a port.
    pub fn new(
        client_id: impl Into<String>,
        redirect_uri: impl Into<String>,
        available_scopes: Vec<String>,
    ) -> Result<Self, CloudflareProviderError> {
        let client_id = client_id.into();
        let redirect_uri = redirect_uri.into();
        if client_id.trim().is_empty()
            || client_id.len() > 256
            || client_id.chars().any(char::is_control)
        {
            return Err(CloudflareProviderError::InvalidConfiguration);
        }
        validate_loopback_redirect_uri(&redirect_uri)?;
        if available_scopes.is_empty() || available_scopes.len() > 128 {
            return Err(CloudflareProviderError::InvalidConfiguration);
        }
        let mut unique_scopes = HashSet::new();
        for scope in &available_scopes {
            if scope.trim().is_empty()
                || scope.len() > 256
                || scope.chars().any(char::is_control)
                || scope.contains(':')
                || !unique_scopes.insert(scope)
            {
                return Err(CloudflareProviderError::InvalidConfiguration);
            }
        }

        let http = Client::builder()
            .user_agent("Chetap-Software-Factory")
            .build()
            .map_err(|_| CloudflareProviderError::Transport)?;

        Ok(Self {
            client_id,
            redirect_uri,
            available_scopes,
            http,
        })
    }

    /// Map the exact scope identifiers returned by Cloudflare consent to
    /// Factory capabilities. Unknown scopes never enable a capability.
    pub fn capabilities_for_scopes(
        scopes: &[String],
    ) -> Vec<ProviderCapability> {
        let mut capabilities = Vec::new();
        for scope in scopes {
            let capability = match scope.as_str() {
                "account-settings.read" => Some(ProviderCapability::CloudflareReadAccounts),
                "zone.read" => Some(ProviderCapability::CloudflareReadZones),
                "workers-scripts.write" => {
                    Some(ProviderCapability::CloudflareDeployWorkers)
                }
                "dns.write" => Some(ProviderCapability::CloudflareManageDns),
                _ => None,
            };
            if let Some(capability) = capability {
                if !capabilities.contains(&capability) {
                    capabilities.push(capability);
                }
            }
        }
        capabilities
    }

    /// Construct the browser authorization URL. The transaction is generated
    /// by the local service and stays in memory until the callback is handled.
    pub fn authorization_url(
        &self,
        transaction: &OAuthTransaction,
        requested_scopes: &[String],
    ) -> Result<Url, CloudflareProviderError> {
        if requested_scopes.is_empty() {
            return Err(CloudflareProviderError::UnsupportedScope);
        }
        let mut unique = HashSet::new();
        for scope in requested_scopes {
            let protocol_scope = scope == "openid";
            if (!protocol_scope && !self.available_scopes.contains(scope))
                || !unique.insert(scope)
            {
                return Err(CloudflareProviderError::UnsupportedScope);
            }
        }

        let mut url = Url::parse(AUTHORIZATION_ENDPOINT)
            .map_err(|_| CloudflareProviderError::InvalidConfiguration)?;
        url.query_pairs_mut()
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", &self.redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("state", transaction.state())
            .append_pair("code_challenge", transaction.code_challenge())
            .append_pair("code_challenge_method", "S256")
            .append_pair("scope", &requested_scopes.join(" "));
        Ok(url)
    }

    /// Validate OAuth state and PKCE transaction before exchanging the code.
    /// The local callback listener must independently validate the exact path,
    /// host, port, and one-time transaction before calling this method.
    pub async fn exchange_authorization_code(
        &self,
        transaction: &OAuthTransaction,
        authorization_code: &str,
        received_state: &str,
        now_unix: i64,
    ) -> Result<CloudflareTokenResponse, CloudflareProviderError> {
        validate_authorization_code(authorization_code)?;
        transaction.validate_callback(received_state, now_unix)?;

        let response = self
            .http
            .post(TOKEN_ENDPOINT)
            .header(header::ACCEPT, "application/json")
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "authorization_code"),
                ("code", authorization_code),
                ("redirect_uri", self.redirect_uri.as_str()),
                ("code_verifier", transaction.code_verifier()),
            ])
            .send()
            .await
            .map_err(|_| CloudflareProviderError::Transport)?;

        if !response.status().is_success() {
            return Err(CloudflareProviderError::HttpStatus(
                response.status().as_u16(),
            ));
        }

        let token: CloudflareTokenPayload = response
            .json()
            .await
            .map_err(|_| CloudflareProviderError::InvalidResponse)?;
        token.into_response()
    }

    pub async fn refresh_token(
        &self,
        refresh_token: &str,
    ) -> Result<CloudflareTokenResponse, CloudflareProviderError> {
        if refresh_token.is_empty() {
            return Err(CloudflareProviderError::InvalidResponse);
        }
        let response = self
            .http
            .post(TOKEN_ENDPOINT)
            .header(header::ACCEPT, "application/json")
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
            ])
            .send()
            .await
            .map_err(|_| CloudflareProviderError::Transport)?;

        if !response.status().is_success() {
            return Err(CloudflareProviderError::HttpStatus(
                response.status().as_u16(),
            ));
        }
        let token: CloudflareTokenPayload = response
            .json()
            .await
            .map_err(|_| CloudflareProviderError::InvalidResponse)?;
        token.into_response()
    }

    /// Remote revocation is best-effort; always remove the local keychain entry
    /// even when this operation fails.
    pub async fn revoke_token(
        &self,
        token: &str,
    ) -> Result<(), CloudflareProviderError> {
        if token.is_empty() {
            return Err(CloudflareProviderError::InvalidResponse);
        }
        let response = self
            .http
            .post(REVOCATION_ENDPOINT)
            .header(header::ACCEPT, "application/json")
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("token", token),
            ])
            .send()
            .await
            .map_err(|_| CloudflareProviderError::Transport)?;

        if !response.status().is_success() {
            return Err(CloudflareProviderError::HttpStatus(
                response.status().as_u16(),
            ));
        }
        Ok(())
    }

    pub async fn authenticated_user(
        &self,
        access_token: &str,
    ) -> Result<CloudflareUserInfo, CloudflareProviderError> {
        if access_token.is_empty() {
            return Err(CloudflareProviderError::InvalidResponse);
        }
        let url = api_url("/user", &[])?;
        let response = self
            .http
            .get(url)
            .bearer_auth(access_token)
            .header(header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|_| CloudflareProviderError::Transport)?;
        if !response.status().is_success() {
            return Err(CloudflareProviderError::HttpStatus(
                response.status().as_u16(),
            ));
        }
        let payload: CloudflareApiEnvelope<CloudflareUserInfo> = response
            .json()
            .await
            .map_err(|_| CloudflareProviderError::InvalidResponse)?;
        if !payload.success {
            return Err(CloudflareProviderError::ApiRejected);
        }
        payload
            .result
            .ok_or(CloudflareProviderError::InvalidResponse)
    }

    pub async fn accounts(
        &self,
        access_token: &str,
        page: u32,
    ) -> Result<CloudflarePage<CloudflareAccount>, CloudflareProviderError> {
        let url = api_url("/accounts", &[("page", page.max(1).to_string())])?;
        self.api_get(url, access_token).await
    }

    pub async fn zones(
        &self,
        access_token: &str,
        account_id: &str,
        page: u32,
    ) -> Result<CloudflarePage<CloudflareZone>, CloudflareProviderError> {
        if account_id.trim().is_empty()
            || account_id.len() > 128
            || account_id.chars().any(char::is_control)
        {
            return Err(CloudflareProviderError::InvalidResponse);
        }
        let url = api_url(
            "/zones",
            &[
                ("account.id", account_id.to_owned()),
                ("page", page.max(1).to_string()),
            ],
        )?;
        self.api_get(url, access_token).await
    }

    async fn api_get<T: for<'de> Deserialize<'de>>(
        &self,
        url: Url,
        access_token: &str,
    ) -> Result<CloudflarePage<T>, CloudflareProviderError> {
        if access_token.is_empty() {
            return Err(CloudflareProviderError::InvalidResponse);
        }
        let response = self
            .http
            .get(url)
            .bearer_auth(access_token)
            .header(header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|_| CloudflareProviderError::Transport)?;
        if !response.status().is_success() {
            return Err(CloudflareProviderError::HttpStatus(
                response.status().as_u16(),
            ));
        }
        let payload: CloudflareApiEnvelope<Vec<T>> = response
            .json()
            .await
            .map_err(|_| CloudflareProviderError::InvalidResponse)?;
        if !payload.success {
            return Err(CloudflareProviderError::ApiRejected);
        }
        let items = payload.result.ok_or(CloudflareProviderError::ApiRejected)?;
        let info = payload.result_info;
        Ok(CloudflarePage {
            items,
            page: info.as_ref().map(|value| value.page).unwrap_or(1),
            per_page: info.as_ref().map(|value| value.per_page).unwrap_or(0),
            total_count: info.as_ref().map(|value| value.total_count).unwrap_or(0),
            total_pages: info.as_ref().map(|value| value.total_pages).unwrap_or(1),
        })
    }
}

impl fmt::Debug for CloudflareOAuthClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CloudflareOAuthClient")
            .field("client_id", &"[configured]")
            .field("redirect_uri", &self.redirect_uri)
            .field("available_scopes", &self.available_scopes)
            .finish()
    }
}

fn validate_loopback_redirect_uri(value: &str) -> Result<(), CloudflareProviderError> {
    let url = Url::parse(value).map_err(|_| CloudflareProviderError::InvalidRedirectUri)?;
    let is_loopback = match url.host() {
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        Some(Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        None => false,
    };

    if url.scheme() != "http"
        || !is_loopback
        || url.port().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.path().starts_with('/')
    {
        return Err(CloudflareProviderError::InvalidRedirectUri);
    }
    Ok(())
}

fn validate_authorization_code(code: &str) -> Result<(), CloudflareProviderError> {
    if code.trim().is_empty() || code.len() > 4096 || code.chars().any(char::is_control) {
        return Err(CloudflareProviderError::InvalidAuthorizationCode);
    }
    Ok(())
}

fn api_url(path: &str, query: &[(&str, String)]) -> Result<Url, CloudflareProviderError> {
    let mut url = Url::parse(API_BASE_URL)
        .map_err(|_| CloudflareProviderError::InvalidConfiguration)?
        .join(path.trim_start_matches('/'))
        .map_err(|_| CloudflareProviderError::InvalidConfiguration)?;
    url.query_pairs_mut()
        .extend_pairs(query.iter().map(|(key, value)| (*key, value.as_str())));
    Ok(url)
}

pub struct CloudflareTokenResponse {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub token_type: String,
    pub expires_in: Option<u64>,
    pub refresh_token_expires_in: Option<u64>,
    pub scope: Option<String>,
}

impl fmt::Debug for CloudflareTokenResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CloudflareTokenResponse")
            .field("access_token", &"[redacted]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[redacted]"),
            )
            .field("token_type", &self.token_type)
            .field("expires_in", &self.expires_in)
            .field("refresh_token_expires_in", &self.refresh_token_expires_in)
            .field("scope", &self.scope)
            .finish()
    }
}

impl CloudflareTokenResponse {
    pub fn into_core_token_set(
        mut self,
        now_unix: i64,
    ) -> Result<ProviderTokenSet, CloudflareProviderError> {
        if self.access_token.is_empty() || self.token_type.is_empty() {
            return Err(CloudflareProviderError::InvalidResponse);
        }
        let expires_at_unix = self
            .expires_in
            .and_then(|seconds| now_unix.checked_add(seconds.min(i64::MAX as u64) as i64));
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
}

impl Drop for CloudflareTokenResponse {
    fn drop(&mut self) {
        self.access_token.zeroize();
        if let Some(token) = self.refresh_token.as_mut() {
            token.zeroize();
        }
        self.token_type.zeroize();
    }
}

#[derive(Deserialize)]
struct CloudflareTokenPayload {
    access_token: Option<String>,
    refresh_token: Option<String>,
    token_type: Option<String>,
    expires_in: Option<u64>,
    refresh_token_expires_in: Option<u64>,
    scope: Option<String>,
    error: Option<String>,
}

impl CloudflareTokenPayload {
    fn into_response(self) -> Result<CloudflareTokenResponse, CloudflareProviderError> {
        if self.error.is_some() {
            return Err(CloudflareProviderError::AuthorizationRejected);
        }
        let access_token = self
            .access_token
            .filter(|value| !value.is_empty())
            .ok_or(CloudflareProviderError::InvalidResponse)?;
        let token_type = self
            .token_type
            .filter(|value| !value.is_empty())
            .ok_or(CloudflareProviderError::InvalidResponse)?;
        Ok(CloudflareTokenResponse {
            access_token,
            refresh_token: self.refresh_token.filter(|value| !value.is_empty()),
            token_type,
            expires_in: self.expires_in,
            refresh_token_expires_in: self.refresh_token_expires_in,
            scope: self.scope,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CloudflareUserInfo {
    pub id: String,
    pub email: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
}

impl CloudflareUserInfo {
    pub fn display_name(&self) -> Option<String> {
        let name = [self.first_name.as_deref(), self.last_name.as_deref()]
            .into_iter()
            .flatten()
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        (!name.is_empty()).then_some(name)
    }
}

#[derive(Debug)]
pub struct CloudflarePage<T> {
    pub items: Vec<T>,
    pub page: u32,
    pub per_page: u32,
    pub total_count: u32,
    pub total_pages: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CloudflareAccount {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub account_type: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CloudflareZone {
    pub id: String,
    pub name: String,
    pub status: String,
    pub account: Option<CloudflareAccountSummary>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CloudflareAccountSummary {
    pub id: String,
    pub name: String,
}

#[derive(Deserialize)]
struct CloudflareApiEnvelope<T> {
    success: bool,
    result: Option<T>,
    result_info: Option<CloudflareResultInfo>,
}

#[derive(Deserialize)]
struct CloudflareResultInfo {
    page: u32,
    per_page: u32,
    total_count: u32,
    total_pages: u32,
}

#[cfg(test)]
mod tests {
    use super::{
        CloudflareOAuthClient, CloudflareProviderError, validate_loopback_redirect_uri,
    };
    use chetap_factory_core::OAuthTransaction;
    use std::collections::HashMap;

    #[test]
    fn accepts_registered_loopback_redirect_uri_only() {
        assert!(validate_loopback_redirect_uri(
            "http://127.0.0.1:43821/oauth/cloudflare/callback"
        )
        .is_ok());
        assert!(validate_loopback_redirect_uri(
            "http://localhost:43821/oauth/cloudflare/callback"
        )
        .is_ok());
        assert_eq!(
            validate_loopback_redirect_uri("https://example.com/callback").err(),
            Some(CloudflareProviderError::InvalidRedirectUri)
        );
        assert_eq!(
            validate_loopback_redirect_uri("http://192.168.1.10:43821/callback").err(),
            Some(CloudflareProviderError::InvalidRedirectUri)
        );
        assert_eq!(
            validate_loopback_redirect_uri("http://127.0.0.1/callback").err(),
            Some(CloudflareProviderError::InvalidRedirectUri)
        );
    }

    #[test]
    fn maps_current_profile_account_zone_and_write_scopes_to_capabilities() {
        use chetap_factory_core::ProviderCapability;

        let scopes = vec![
            "user-details.read".to_owned(),
            "account-settings.read".to_owned(),
            "zone.read".to_owned(),
            "workers-scripts.write".to_owned(),
            "dns.write".to_owned(),
        ];
        assert_eq!(
            CloudflareOAuthClient::capabilities_for_scopes(&scopes),
            vec![
                ProviderCapability::CloudflareReadAccounts,
                ProviderCapability::CloudflareReadZones,
                ProviderCapability::CloudflareDeployWorkers,
                ProviderCapability::CloudflareManageDns,
            ]
        );
    }

    #[test]
    fn authorization_url_uses_pkce_and_rejects_unknown_scopes() {
        let client = CloudflareOAuthClient::new(
            "public-client-id",
            "http://127.0.0.1:43821/oauth/cloudflare/callback",
            vec!["user-details.read".to_owned(), "account-settings.read".to_owned(), "zone.read".to_owned()],
        )
        .expect("client configuration");
        let transaction =
            OAuthTransaction::new_pkce(1_800_000_000, 300).expect("OAuth transaction");

        let url = client
            .authorization_url(
                &transaction,
                &["user-details.read".to_owned(), "account-settings.read".to_owned(), "zone.read".to_owned()],
            )
            .expect("authorization URL");
        let query = url.query_pairs().into_owned().collect::<HashMap<_, _>>();
        assert_eq!(query.get("client_id").map(String::as_str), Some("public-client-id"));
        assert_eq!(query.get("code_challenge_method").map(String::as_str), Some("S256"));
        assert_eq!(query.get("code_challenge").map(String::len), Some(43));
        assert_eq!(query.get("state").map(String::len), Some(43));
        assert_eq!(
            query.get("redirect_uri").map(String::as_str),
            Some("http://127.0.0.1:43821/oauth/cloudflare/callback")
        );
        assert_eq!(
            client.authorization_url(&transaction, &["zone:edit".to_owned()]).err(),
            Some(CloudflareProviderError::UnsupportedScope)
        );
    }
}
