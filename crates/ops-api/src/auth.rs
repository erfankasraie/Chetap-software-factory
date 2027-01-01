use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    extract::State,
    http::{header::AUTHORIZATION, HeaderMap, StatusCode},
    routing::post,
    Json, Router,
};
use rand_core::OsRng;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::AppState;

pub(crate) type ApiError = (StatusCode, Json<Value>);
pub(crate) type ApiResult<T> = Result<T, ApiError>;

#[derive(Clone)]
pub(crate) struct AuthContext {
    pub user_id: Uuid,
    pub session_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub roles: Vec<String>,
}

#[derive(Deserialize)]
struct BootstrapRequest {
    bootstrap_token: String,
    email: String,
    display_name: String,
    password: String,
}

#[derive(Deserialize)]
struct LoginRequest {
    email: String,
    password: String,
}

const LOGIN_FAILURE_LIMIT: i32 = 5;

async fn login_is_rate_limited(pool: &PgPool, identifier_hash: &[u8]) -> ApiResult<bool> {
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(
            SELECT 1
            FROM ops_login_rate_limits
            WHERE identifier_hash = $1
              AND window_started_at > now() - interval '15 minutes'
              AND attempt_count >= $2
        )",
    )
    .bind(identifier_hash)
    .bind(LOGIN_FAILURE_LIMIT)
    .fetch_one(pool)
    .await
    .map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "rate_limit_unavailable", "Login protection is temporarily unavailable."))
}

async fn record_login_failure(pool: &PgPool, identifier_hash: &[u8]) -> ApiResult<()> {
    sqlx::query(
        "INSERT INTO ops_login_rate_limits (identifier_hash, attempt_count, window_started_at)
         VALUES ($1, 1, now())
         ON CONFLICT (identifier_hash) DO UPDATE SET
            attempt_count = CASE
                WHEN ops_login_rate_limits.window_started_at <= now() - interval '15 minutes' THEN 1
                ELSE ops_login_rate_limits.attempt_count + 1
            END,
            window_started_at = CASE
                WHEN ops_login_rate_limits.window_started_at <= now() - interval '15 minutes' THEN now()
                ELSE ops_login_rate_limits.window_started_at
            END,
            updated_at = now()",
    )
    .bind(identifier_hash)
    .execute(pool)
    .await
    .map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "rate_limit_unavailable", "Login protection is temporarily unavailable."))?;

    // Opportunistically remove old identifiers so random, failed login names
    // cannot grow this table forever.
    sqlx::query(
        "DELETE FROM ops_login_rate_limits
         WHERE updated_at < now() - interval '24 hours'",
    )
    .execute(pool)
    .await
    .map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "rate_limit_cleanup_failed", "Login protection cleanup is temporarily unavailable."))?;

    Ok(())
}

fn burn_password_hash_work(password: &str) -> ApiResult<()> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|_| ())
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "password_hash_failed", "Could not verify the supplied credentials."))
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/bootstrap", post(bootstrap))
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/auth/me", axum::routing::get(me))
        .route("/api/v1/auth/logout", post(logout))
}

pub(crate) fn error(status: StatusCode, code: &'static str, message: &'static str) -> ApiError {
    (
        status,
        Json(json!({
            "error": { "code": code, "message": message }
        })),
    )
}

pub(crate) fn digest(value: &str) -> Vec<u8> {
    Sha256::digest(value.as_bytes()).to_vec()
}

pub(crate) fn new_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

pub(crate) async fn authenticate(headers: &HeaderMap, pool: &PgPool) -> ApiResult<AuthContext> {
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| !value.is_empty())
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "authentication_required", "A valid Bearer session is required."))?;

    let token_hash = digest(token);
    let session = sqlx::query_as::<_, (Uuid, Uuid, String, String)>(
        "SELECT s.id, u.id, u.email, u.display_name
         FROM ops_sessions s
         JOIN ops_users u ON u.id = s.user_id
         WHERE s.token_hash = $1
           AND s.revoked_at IS NULL
           AND s.expires_at > now()
           AND u.status = 'active'",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database_error", "Could not validate the session."))?
    .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "invalid_session", "The session is invalid or expired."))?;

    let roles = sqlx::query_scalar::<_, String>(
        "SELECT r.key
         FROM ops_user_roles ur
         JOIN ops_roles r ON r.id = ur.role_id
         WHERE ur.user_id = $1
         ORDER BY r.key",
    )
    .bind(session.1)
    .fetch_all(pool)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database_error", "Could not load user permissions."))?;

    Ok(AuthContext {
        session_id: session.0,
        user_id: session.1,
        email: session.2,
        display_name: session.3,
        roles,
    })
}

pub(crate) fn require_any_role(context: &AuthContext, allowed: &[&str]) -> ApiResult<()> {
    if context.roles.iter().any(|role| allowed.contains(&role.as_str())) {
        Ok(())
    } else {
        Err(error(StatusCode::FORBIDDEN, "insufficient_role", "Your role cannot perform this operation."))
    }
}

async fn bootstrap(
    State(state): State<AppState>,
    Json(input): Json<BootstrapRequest>,
) -> ApiResult<Json<Value>> {
    let configured_token = state
        .bootstrap_token
        .as_deref()
        .filter(|token| token.len() >= 32)
        .ok_or_else(|| error(StatusCode::SERVICE_UNAVAILABLE, "bootstrap_disabled", "Owner bootstrap requires a configured secret of at least 32 characters."))?;

    let expected = digest(configured_token);
    let supplied = digest(&input.bootstrap_token);
    if !bool::from(expected.as_slice().ct_eq(supplied.as_slice())) {
        return Err(error(StatusCode::UNAUTHORIZED, "invalid_bootstrap_token", "The bootstrap credential is invalid."));
    }

    let email = input.email.trim().to_lowercase();
    let display_name = input.display_name.trim();
    if email.len() > 254 || !email.contains('@') || display_name.is_empty() || display_name.len() > 120 {
        return Err(error(StatusCode::BAD_REQUEST, "invalid_identity", "A valid email and display name are required."));
    }
    if input.password.len() < 12 || input.password.len() > 256 {
        return Err(error(StatusCode::BAD_REQUEST, "weak_password", "The owner password must contain at least 12 characters."));
    }

    let salt = SaltString::generate(&mut OsRng);
    let password_hash = Argon2::default()
        .hash_password(input.password.as_bytes(), &salt)
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "password_hash_failed", "Could not securely initialize the owner password."))?
        .to_string();

    let mut tx = state.pool.begin().await
        .map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "database_unavailable", "The database is unavailable."))?;

    sqlx::query("SELECT pg_advisory_xact_lock(724219001)")
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database_error", "Could not lock owner bootstrap."))?;

    let user_count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM ops_users")
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database_error", "Could not inspect existing operators."))?;

    if user_count != 0 {
        return Err(error(StatusCode::CONFLICT, "already_bootstrapped", "An owner has already been initialized."));
    }

    let user_id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO ops_users (email, display_name, password_hash)
         VALUES ($1, $2, $3)
         RETURNING id",
    )
    .bind(&email)
    .bind(display_name)
    .bind(password_hash)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::CONFLICT, "identity_conflict", "The owner identity could not be created."))?;

    sqlx::query(
        "INSERT INTO ops_user_roles (user_id, role_id)
         SELECT $1, id FROM ops_roles WHERE key = 'owner'",
    )
    .bind(user_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "role_assignment_failed", "Could not grant the initial owner role."))?;

    let access_token = new_secret();
    sqlx::query(
        "INSERT INTO ops_sessions (user_id, token_hash, expires_at)
         VALUES ($1, $2, now() + interval '12 hours')",
    )
    .bind(user_id)
    .bind(digest(&access_token))
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "session_creation_failed", "Could not create the owner session."))?;

    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type, actor_id, action, target_type, target_id, outcome)
         VALUES ('user', $1, 'auth.bootstrap', 'user', $1, 'success')",
    )
    .bind(user_id.to_string())
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "audit_write_failed", "Could not record the bootstrap event."))?;

    tx.commit().await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "transaction_failed", "Could not commit owner bootstrap."))?;

    Ok(Json(json!({
        "access_token": access_token,
        "token_type": "Bearer",
        "expires_in": 43200,
        "user": {
            "id": user_id,
            "email": email,
            "display_name": display_name,
            "roles": ["owner"]
        }
    })))
}

async fn login(
    State(state): State<AppState>,
    Json(input): Json<LoginRequest>,
) -> ApiResult<Json<Value>> {
    let email = input.email.trim().to_lowercase();
    if email.is_empty() || email.len() > 254 || input.password.is_empty() || input.password.len() > 256 {
        return Err(error(StatusCode::UNAUTHORIZED, "invalid_credentials", "Email or password is incorrect."));
    }

    let identifier_hash = digest(&email);
    if login_is_rate_limited(&state.pool, &identifier_hash).await? {
        return Err(error(StatusCode::TOO_MANY_REQUESTS, "login_rate_limited", "Too many failed login attempts. Try again in 15 minutes."));
    }

    let user = sqlx::query_as::<_, (Uuid, String, String)>(
        "SELECT id, display_name, password_hash
         FROM ops_users
         WHERE lower(email) = $1 AND status = 'active'",
    )
    .bind(&email)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database_error", "Could not query operator credentials."))?;

    let Some((user_id, display_name, encoded_hash)) = user else {
        // Make unknown accounts take password-hashing work comparable to a
        // real password verification, reducing account-enumeration signals.
        burn_password_hash_work(&input.password)?;
        record_login_failure(&state.pool, &identifier_hash).await?;
        return Err(error(StatusCode::UNAUTHORIZED, "invalid_credentials", "Email or password is incorrect."));
    };

    let parsed_hash = PasswordHash::new(&encoded_hash)
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "password_hash_invalid", "The stored credential cannot be verified."))?;
    if Argon2::default().verify_password(input.password.as_bytes(), &parsed_hash).is_err() {
        record_login_failure(&state.pool, &identifier_hash).await?;
        return Err(error(StatusCode::UNAUTHORIZED, "invalid_credentials", "Email or password is incorrect."));
    }

    let access_token = new_secret();
    let mut tx = state.pool.begin().await
        .map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "database_unavailable", "The database is unavailable."))?;

    sqlx::query(
        "INSERT INTO ops_sessions (user_id, token_hash, expires_at)
         VALUES ($1, $2, now() + interval '12 hours')",
    )
    .bind(user_id)
    .bind(digest(&access_token))
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "session_creation_failed", "Could not create the session."))?;

    sqlx::query("DELETE FROM ops_login_rate_limits WHERE identifier_hash = $1")
        .bind(&identifier_hash)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "rate_limit_reset_failed", "Could not reset login protection state."))?;

    sqlx::query("UPDATE ops_users SET last_login_at = now(), updated_at = now() WHERE id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database_error", "Could not update last login."))?;

    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type, actor_id, action, target_type, target_id, outcome)
         VALUES ('user', $1, 'auth.login', 'user', $1, 'success')",
    )
    .bind(user_id.to_string())
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "audit_write_failed", "Could not record the login event."))?;

    tx.commit().await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "transaction_failed", "Could not commit the session."))?;

    let roles = sqlx::query_scalar::<_, String>(
        "SELECT r.key FROM ops_user_roles ur JOIN ops_roles r ON r.id = ur.role_id
         WHERE ur.user_id = $1 ORDER BY r.key",
    )
    .bind(user_id)
    .fetch_all(&state.pool)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database_error", "Could not load user permissions."))?;

    Ok(Json(json!({
        "access_token": access_token,
        "token_type": "Bearer",
        "expires_in": 43200,
        "user": {
            "id": user_id,
            "email": email,
            "display_name": display_name,
            "roles": roles
        }
    })))
}

async fn me(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let context = authenticate(&headers, &state.pool).await?;
    Ok(Json(json!({
        "id": context.user_id,
        "email": context.email,
        "display_name": context.display_name,
        "roles": context.roles
    })))
}

async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let context = authenticate(&headers, &state.pool).await?;
    let mut tx = state.pool.begin().await
        .map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "database_unavailable", "The database is unavailable."))?;

    sqlx::query("UPDATE ops_sessions SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL")
        .bind(context.session_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "logout_failed", "Could not revoke the session."))?;

    sqlx::query(
        "INSERT INTO ops_audit_events (actor_type, actor_id, action, target_type, target_id, outcome)
         VALUES ('user', $1, 'auth.logout', 'session', $2, 'success')",
    )
    .bind(context.user_id.to_string())
    .bind(context.session_id.to_string())
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "audit_write_failed", "Could not record the logout event."))?;

    tx.commit().await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "transaction_failed", "Could not commit logout."))?;

    Ok(Json(json!({ "status": "signed_out" })))
}
