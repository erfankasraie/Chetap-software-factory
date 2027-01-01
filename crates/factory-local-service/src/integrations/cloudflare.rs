use axum::{
    Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use chetap_factory_core::{
    CredentialStore, OAuthTransaction, ProviderConnectionDraft, ProviderKind,
    ProviderTokenSet,
};
use chetap_factory_provider_cloudflare::{
    CloudflareOAuthClient, CloudflareProviderError,
};
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    PendingCloudflareAuthorization,
    integrations::{
        ApiError, api_error, get_connection, unix_now,
    },
};

#[derive(Debug, Deserialize)]
pub(crate) struct CloudflareAuthorizeRequest {
    scopes: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct CloudflareAuthorizeResponse {
    authorization_url: String,
    expires_at_unix: i64,
}

pub(crate) async fn cloudflare_authorize(
    State(state): State<AppState>,
    Json(request): Json<CloudflareAuthorizeRequest>,
) -> Result<Json<CloudflareAuthorizeResponse>, (StatusCode, Json<ApiError>)> {
    let client = state.cloudflare.as_ref().ok_or_else(|| {
        api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "cloudflare_oauth_not_configured",
        )
    })?;
    if request.scopes.is_empty()
        || request.scopes.len() > 32
        || !request.scopes.iter().any(|scope| scope == "user-details.read")
        || !request.scopes.iter().any(|scope| scope == "account-settings.read")
    {
        return Err(api_error(StatusCode::BAD_REQUEST, "required_cloudflare_profile_scopes_missing"));
    }
    let now = unix_now()?;
    let transaction = OAuthTransaction::new_pkce(now, 300)
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "oauth_transaction_error"))?;
    let authorization_url = client
        .authorization_url(&transaction, &request.scopes)
        .map_err(cloudflare_error)?;
    let expires_at_unix = transaction.expires_at_unix();
    let state_value = transaction.state().to_owned();

    let mut pending = state.pending_cloudflare.lock().await;
    pending.retain(|_, authorization| authorization.transaction.expires_at_unix() > now);
    pending.insert(
        state_value,
        PendingCloudflareAuthorization {
            transaction,
            requested_scopes: request.scopes,
        },
    );

    Ok(Json(CloudflareAuthorizeResponse {
        authorization_url: authorization_url.to_string(),
        expires_at_unix,
    }))
}

#[derive(Debug, Deserialize)]
pub(crate) struct CloudflareCallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

pub(crate) async fn cloudflare_callback(
    State(state): State<AppState>,
    Query(query): Query<CloudflareCallbackQuery>,
) -> Response {
    let Some(received_state) = query.state.as_deref() else {
        return callback_response(false);
    };
    let Some(pending) = state.pending_cloudflare.lock().await.remove(received_state) else {
        return callback_response(false);
    };

    if query.error.is_some() || query.error_description.is_some() {
        return callback_response(false);
    }
    let Some(code) = query.code.as_deref() else {
        return callback_response(false);
    };
    let Some(client) = state.cloudflare.as_ref() else {
        return callback_response(false);
    };

    match complete_cloudflare_authorization(
        &state,
        client,
        pending,
        code,
        received_state,
    )
    .await
    {
        Ok(()) => callback_response(true),
        Err(_) => callback_response(false),
    }
}

async fn complete_cloudflare_authorization(
    state: &AppState,
    client: &CloudflareOAuthClient,
    pending: PendingCloudflareAuthorization,
    code: &str,
    received_state: &str,
) -> Result<(), (StatusCode, Json<ApiError>)> {
    let now = unix_now()?;
    let token_response = client
        .exchange_authorization_code(&pending.transaction, code, received_state, now)
        .await
        .map_err(cloudflare_error)?;

    let granted_scopes = token_response
        .scope
        .as_deref()
        .unwrap_or("")
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let granted_scopes = if granted_scopes.is_empty() {
        pending.requested_scopes.clone()
    } else {
        granted_scopes
    };

    let mut token_set = token_response
        .into_core_token_set(now)
        .map_err(cloudflare_error)?;
    let user = client
        .authenticated_user(&token_set.access_token)
        .await
        .map_err(cloudflare_error)?;

    let capabilities = CloudflareOAuthClient::capabilities_for_scopes(&granted_scopes);
    if capabilities.contains(&chetap_factory_core::ProviderCapability::CloudflareReadAccounts) {
        client
            .accounts(&token_set.access_token, 1)
            .await
            .map_err(cloudflare_error)?;
    }

    let credential_ref = token_set
        .persist(state.credential_store.as_ref())
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "credential_store_error"))?;

    let draft = ProviderConnectionDraft {
        provider: ProviderKind::Cloudflare,
        external_account_id: user.id.clone(),
        display_name: user
            .display_name()
            .or_else(|| user.email.clone())
            .unwrap_or_else(|| "Cloudflare account".to_owned()),
        granted_scopes,
        capabilities,
        resources: Vec::new(),
        credential_ref: credential_ref.clone(),
        expires_at_unix: token_set.expires_at_unix,
        has_refresh_token: token_set.refresh_token.is_some(),
        refresh_token_expires_at_unix: token_set.refresh_token_expires_at_unix,
    };

    let saved = {
        let mut store = state.store.lock().await;
        match store.save_provider_connection(draft) {
            Ok(saved) => {
                let _ = store.mark_provider_connection_verified(
                    &saved.connection.id,
                    now,
                    token_set.expires_at_unix,
                );
                saved
            }
            Err(_) => {
                let _ = state
                    .credential_store
                    .delete_secret(&credential_ref);
                return Err(api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error"));
            }
        }
    };
    let _ = saved.cleanup_replaced_credential(state.credential_store.as_ref());
    token_set.access_token.zeroize();
    if let Some(refresh_token) = token_set.refresh_token.as_mut() {
        refresh_token.zeroize();
    }
    Ok(())
}

fn callback_response(success: bool) -> Response {
    let mut response = Html(callback_html(success)).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        "no-store, max-age=0".parse().expect("static header"),
    );
    response.headers_mut().insert(
        header::PRAGMA,
        "no-cache".parse().expect("static header"),
    );
    response.headers_mut().insert(
        axum::http::header::HeaderName::from_static("referrer-policy"),
        axum::http::HeaderValue::from_static("no-referrer"),
    );
    response
}

fn callback_html(success: bool) -> &'static str {
    if success {
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="referrer" content="no-referrer"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Cloudflare connected</title><body style="font-family:system-ui;max-width:34rem;margin:4rem auto;padding:1rem"><h1>Cloudflare connected</h1><p>You can close this window and return to Chetap Software Factory.</p><script>window.close()</script></body></html>"#
    } else {
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="referrer" content="no-referrer"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Connection not completed</title><body style="font-family:system-ui;max-width:34rem;margin:4rem auto;padding:1rem"><h1>Connection not completed</h1><p>Return to Chetap Software Factory and try connecting again. No access token was shown in this page.</p></body></html>"#
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct PageQuery {
    page: Option<u32>,
}

#[derive(Debug, Serialize)]
pub(crate) struct AccountsResponse {
    items: Vec<chetap_factory_provider_cloudflare::CloudflareAccount>,
    page: u32,
    total_count: u32,
    total_pages: u32,
}

pub(crate) async fn cloudflare_accounts(
    State(state): State<AppState>,
    Path(connection_id): Path<String>,
    Query(query): Query<PageQuery>,
) -> Result<Json<AccountsResponse>, (StatusCode, Json<ApiError>)> {
    let client = state.cloudflare.as_ref().ok_or_else(|| {
        api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "cloudflare_oauth_not_configured",
        )
    })?;
    let connection = get_connection(&state.store, &connection_id, ProviderKind::Cloudflare).await?;
    if !connection
        .capabilities
        .contains(&chetap_factory_core::ProviderCapability::CloudflareReadAccounts)
    {
        return Err(api_error(StatusCode::FORBIDDEN, "cloudflare_scope_missing"));
    }
    let tokens = load_cloudflare_tokens(&state, client, &connection).await?;
    let page_number = query.page.unwrap_or(1).clamp(1, 10_000);
    let page = client
        .accounts(&tokens.access_token, page_number)
        .await
        .map_err(cloudflare_error)?;
    Ok(Json(AccountsResponse {
        items: page.items,
        page: page.page,
        total_count: page.total_count,
        total_pages: page.total_pages,
    }))
}

#[derive(Debug, Serialize)]
pub(crate) struct ZonesResponse {
    items: Vec<chetap_factory_provider_cloudflare::CloudflareZone>,
    page: u32,
    total_count: u32,
    total_pages: u32,
}

pub(crate) async fn cloudflare_zones(
    State(state): State<AppState>,
    Path((connection_id, account_id)): Path<(String, String)>,
    Query(query): Query<PageQuery>,
) -> Result<Json<ZonesResponse>, (StatusCode, Json<ApiError>)> {
    let client = state.cloudflare.as_ref().ok_or_else(|| {
        api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "cloudflare_oauth_not_configured",
        )
    })?;
    let connection = get_connection(&state.store, &connection_id, ProviderKind::Cloudflare).await?;
    if !connection
        .capabilities
        .contains(&chetap_factory_core::ProviderCapability::CloudflareReadZones)
    {
        return Err(api_error(StatusCode::FORBIDDEN, "cloudflare_scope_missing"));
    }
    let tokens = load_cloudflare_tokens(&state, client, &connection).await?;
    let page_number = query.page.unwrap_or(1).clamp(1, 10_000);
    let page = client
        .zones(&tokens.access_token, &account_id, page_number)
        .await
        .map_err(cloudflare_error)?;
    Ok(Json(ZonesResponse {
        items: page.items,
        page: page.page,
        total_count: page.total_count,
        total_pages: page.total_pages,
    }))
}

pub(crate) async fn load_cloudflare_tokens(
    state: &AppState,
    client: &CloudflareOAuthClient,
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

    let refreshed = match client.refresh_token(refresh_token).await {
        Ok(tokens) => tokens,
        Err(CloudflareProviderError::AuthorizationRejected | CloudflareProviderError::HttpStatus(401)) => {
            let _ = state
                .store
                .lock()
                .await
                .mark_provider_connection_needs_attention(&connection.id);
            return Err(api_error(StatusCode::UNAUTHORIZED, "reconnect_required"));
        }
        Err(error) => return Err(cloudflare_error(error)),
    };
    let mut refreshed_tokens = refreshed
        .into_core_token_set(now)
        .map_err(cloudflare_error)?;

    // Some OAuth providers rotate refresh tokens, while others omit the field
    // when the existing refresh token remains valid. Never discard a working
    // credential merely because the response omitted an optional field.
    if refreshed_tokens.refresh_token.is_none() {
        refreshed_tokens.refresh_token = tokens.refresh_token.take();
    }
    if refreshed_tokens.refresh_token_expires_at_unix.is_none() {
        refreshed_tokens.refresh_token_expires_at_unix =
            tokens.refresh_token_expires_at_unix;
    }

    client
        .authenticated_user(&refreshed_tokens.access_token)
        .await
        .map_err(cloudflare_error)?;

    let new_reference = refreshed_tokens
        .persist(state.credential_store.as_ref())
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "credential_store_error"))?;
    let old_reference = {
        let mut store = state.store.lock().await;
        match store.rotate_provider_credential(
            &connection.id,
            new_reference.clone(),
            refreshed_tokens.expires_at_unix,
            refreshed_tokens.refresh_token.is_some(),
            refreshed_tokens.refresh_token_expires_at_unix,
        ) {
            Ok(Some(old)) => {
                let _ = store.mark_provider_connection_verified(
                    &connection.id,
                    now,
                    refreshed_tokens.expires_at_unix,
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
    Ok(refreshed_tokens)
}

fn cloudflare_error(
    error: CloudflareProviderError,
) -> (StatusCode, Json<ApiError>) {
    match error {
        CloudflareProviderError::HttpStatus(401) => {
            api_error(StatusCode::UNAUTHORIZED, "cloudflare_authorization_expired")
        }
        CloudflareProviderError::HttpStatus(403) => {
            api_error(StatusCode::FORBIDDEN, "cloudflare_permission_denied")
        }
        CloudflareProviderError::Transport => {
            api_error(StatusCode::BAD_GATEWAY, "cloudflare_unreachable")
        }
        CloudflareProviderError::UnsupportedScope => {
            api_error(StatusCode::BAD_REQUEST, "cloudflare_scope_not_available")
        }
        CloudflareProviderError::InvalidTransaction(_) => {
            api_error(StatusCode::BAD_REQUEST, "oauth_state_invalid_or_expired")
        }
        CloudflareProviderError::InvalidRedirectUri
        | CloudflareProviderError::InvalidConfiguration => {
            api_error(StatusCode::SERVICE_UNAVAILABLE, "cloudflare_oauth_not_configured")
        }
        _ => api_error(StatusCode::BAD_GATEWAY, "cloudflare_request_failed"),
    }
}

use zeroize::Zeroize;
