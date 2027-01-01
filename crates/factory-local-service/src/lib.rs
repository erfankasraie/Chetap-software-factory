mod integrations;

use std::{
    collections::HashSet,
    env,
    error::Error,
    fs,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::Arc,
};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use axum::{
    Router,
    body::Body,
    http::{HeaderValue, Method, Request, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use chetap_factory_core::LocalStore;
use chetap_factory_provider_cloudflare::CloudflareOAuthClient;
use chetap_factory_provider_github::GitHubAppClient;
use directories::ProjectDirs;
use tokio::{
    net::TcpListener,
    sync::{Mutex, oneshot},
    task::JoinHandle,
};
use tower_http::cors::{AllowOrigin, CorsLayer};

use integrations::{
    PendingExecutionPlan, cloudflare_accounts, cloudflare_authorize, cloudflare_callback,
    cloudflare_zones, execution_plan_create, execution_plan_run, github_device_poll,
    github_device_start, github_installations, github_repositories, integration_disconnect,
    integrations_list, projects_list, resources_update,
};

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) store: Arc<Mutex<LocalStore>>,
    pub(crate) local_session_token: Arc<String>,
    pub(crate) credential_store: Arc<chetap_factory_core::SystemCredentialStore>,
    pub(crate) provider_refresh_lock: Arc<Mutex<()>>,
    pub(crate) github: Option<GitHubAppClient>,
    pub(crate) github_app_install_url: Option<String>,
    pub(crate) cloudflare: Option<CloudflareOAuthClient>,
    pub(crate) pending_github:
        Arc<Mutex<std::collections::HashMap<String, PendingGitHubDeviceFlow>>>,
    pub(crate) pending_cloudflare:
        Arc<Mutex<std::collections::HashMap<String, PendingCloudflareAuthorization>>>,
    pub(crate) pending_execution_plans:
        Arc<Mutex<std::collections::HashMap<String, PendingExecutionPlan>>>,
    pub(crate) execution_lock: Arc<Mutex<()>>,
}

pub(crate) struct PendingCloudflareAuthorization {
    pub(crate) transaction: chetap_factory_core::OAuthTransaction,
    pub(crate) requested_scopes: Vec<String>,
}

pub(crate) struct PendingGitHubDeviceFlow {
    pub(crate) authorization: chetap_factory_provider_github::DeviceAuthorization,
    pub(crate) next_poll_at_unix: i64,
}

#[derive(Clone)]
struct GuardConfig {
    allowed_origins: Arc<HashSet<String>>,
    expected_port: u16,
    session_token: Arc<String>,
}

pub async fn run_from_env() -> Result<(), Box<dyn Error>> {
    start_from_env().await?.wait().await?;
    Ok(())
}

pub struct LocalServiceHandle {
    address: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
    task: JoinHandle<std::io::Result<()>>,
}

impl LocalServiceHandle {
    pub fn local_addr(&self) -> SocketAddr {
        self.address
    }

    pub async fn shutdown(mut self) -> Result<(), Box<dyn Error>> {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        self.task.await??;
        Ok(())
    }

    pub async fn wait(self) -> Result<(), Box<dyn Error>> {
        let LocalServiceHandle {
            shutdown,
            task,
            address: _,
        } = self;
        let _shutdown_guard = shutdown;
        task.await??;
        Ok(())
    }
}

pub async fn start_from_env() -> Result<LocalServiceHandle, Box<dyn Error + Send + Sync>> {
    let port = env::var("CHETAP_FACTORY_LOCAL_PORT")
        .ok()
        .map(|value| value.parse::<u16>())
        .transpose()?
        .unwrap_or(43_821);
    if port == 0 {
        return Err("CHETAP_FACTORY_LOCAL_PORT must be between 1 and 65535".into());
    }
    let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);

    let data_dir = match env::var_os("CHETAP_FACTORY_DATA_DIR") {
        Some(path) => PathBuf::from(path),
        None => ProjectDirs::from("ir", "Chetap", "SoftwareFactory")
            .ok_or("could not resolve the operating-system data directory")?
            .data_local_dir()
            .to_path_buf(),
    };
    fs::create_dir_all(&data_dir)?;
    let store = LocalStore::open(data_dir.join("factory.sqlite3"))?;

    let github = env::var("CHETAP_GITHUB_APP_CLIENT_ID")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(GitHubAppClient::new)
        .transpose()?;

    let github_app_install_url = env::var("CHETAP_GITHUB_APP_SLUG")
        .ok()
        .filter(|slug| {
            !slug.is_empty()
                && slug.len() <= 100
                && slug
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '-')
        })
        .map(|slug| format!("https://github.com/apps/{slug}/installations/new"));
    let cloudflare = build_cloudflare_client(port)?;
    let allowed_origins = parse_allowed_origins(port);
    let cors_origins = allowed_origins
        .iter()
        .map(|origin| HeaderValue::from_str(origin))
        .collect::<Result<Vec<_>, _>>()?;

    // A fresh, high-entropy session secret is created on every service start.
    // It is kept only in memory and is never persisted to SQLite or the filesystem.
    let local_session_token = Uuid::new_v4().to_string();
    let state = AppState {
        store: Arc::new(Mutex::new(store)),
        local_session_token: Arc::new(local_session_token),
        credential_store: Arc::new(chetap_factory_core::SystemCredentialStore),
        provider_refresh_lock: Arc::new(Mutex::new(())),
        github,
        github_app_install_url,
        cloudflare,
        pending_github: Arc::new(Mutex::new(std::collections::HashMap::new())),
        pending_cloudflare: Arc::new(Mutex::new(std::collections::HashMap::new())),
        pending_execution_plans: Arc::new(Mutex::new(std::collections::HashMap::new())),
        execution_lock: Arc::new(Mutex::new(())),
    };

    let guard_config = GuardConfig {
        allowed_origins: Arc::new(allowed_origins),
        expected_port: port,
        session_token: state.local_session_token.clone(),
    };
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(cors_origins))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::ACCEPT,
            header::CONTENT_TYPE,
            axum::http::HeaderName::from_static("x-chetap-session"),
        ])
        .max_age(std::time::Duration::from_secs(600));

    let app = Router::new()
        .route("/healthz", get(integrations::health))
        .route(
            "/api/v1/session/bootstrap",
            get(integrations::session_bootstrap),
        )
        .route("/api/v1/integrations", get(integrations_list))
        .route("/api/v1/projects", get(projects_list))
        .route("/api/v1/execution/plans", post(execution_plan_create))
        .route(
            "/api/v1/execution/plans/{plan_id}/execute",
            post(execution_plan_run),
        )
        .route(
            "/api/v1/integrations/github/device/start",
            post(github_device_start),
        )
        .route(
            "/api/v1/integrations/github/device/{flow_id}/poll",
            post(github_device_poll),
        )
        .route(
            "/api/v1/integrations/github/{connection_id}/installations",
            get(github_installations),
        )
        .route(
            "/api/v1/integrations/github/{connection_id}/installations/{installation_id}/repositories",
            get(github_repositories),
        )
        .route(
            "/api/v1/integrations/cloudflare/authorize",
            post(cloudflare_authorize),
        )
        .route(
            "/oauth/cloudflare/callback",
            get(cloudflare_callback),
        )
        .route(
            "/api/v1/integrations/cloudflare/{connection_id}/accounts",
            get(cloudflare_accounts),
        )
        .route(
            "/api/v1/integrations/cloudflare/{connection_id}/accounts/{account_id}/zones",
            get(cloudflare_zones),
        )
        .route(
            "/api/v1/integrations/{connection_id}/resources",
            put(resources_update),
        )
        .route(
            "/api/v1/integrations/{connection_id}",
            delete(integration_disconnect),
        )
        .with_state(state)
        .layer(middleware::from_fn_with_state(
            guard_config,
            local_origin_guard,
        ))
        .layer(cors);

    let listener = TcpListener::bind(bind_addr).await?;
    let address = listener.local_addr()?;
    eprintln!(
        "Chetap Software Factory local service listening on http://{}",
        address
    );
    let (shutdown, shutdown_rx) = oneshot::channel();
    let task = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = shutdown_rx.await;
            })
            .await
    });
    Ok(LocalServiceHandle {
        address,
        shutdown: Some(shutdown),
        task,
    })
}

fn parse_allowed_origins(port: u16) -> HashSet<String> {
    let configured = env::var("CHETAP_FACTORY_ALLOWED_ORIGINS").unwrap_or_default();
    let mut origins = configured
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect::<HashSet<_>>();
    origins.insert(format!("http://127.0.0.1:{port}"));
    origins.insert(format!("http://localhost:{port}"));
    origins.insert("http://127.0.0.1:43820".to_owned());
    origins.insert("http://localhost:43820".to_owned());
    origins.insert("tauri://localhost".to_owned());
    // Tauri v2 uses this exact production origin for Windows WebView2.
    origins.insert("http://tauri.localhost".to_owned());
    origins
}

fn build_cloudflare_client(port: u16) -> Result<Option<CloudflareOAuthClient>, Box<dyn Error>> {
    let Some(client_id) = env::var("CHETAP_CLOUDFLARE_OAUTH_CLIENT_ID")
        .ok()
        .filter(|value| !value.trim().is_empty())
    else {
        return Ok(None);
    };
    let redirect_uri = env::var("CHETAP_CLOUDFLARE_REDIRECT_URI")
        .unwrap_or_else(|_| format!("http://127.0.0.1:{port}/oauth/cloudflare/callback"));
    let parsed = url::Url::parse(&redirect_uri)?;
    if parsed.scheme() != "http"
        || parsed.host_str() != Some("127.0.0.1")
        || parsed.port() != Some(port)
        || parsed.path() != "/oauth/cloudflare/callback"
    {
        return Err(
            "Cloudflare redirect URI must exactly match the local callback listener".into(),
        );
    }

    let scopes = env::var("CHETAP_CLOUDFLARE_OAUTH_SCOPES")
        .unwrap_or_default()
        .split(|character: char| character.is_whitespace() || character == ',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if scopes.is_empty() {
        return Err("CHETAP_CLOUDFLARE_OAUTH_SCOPES must list the registered OAuth scopes".into());
    }
    Ok(Some(CloudflareOAuthClient::new(
        client_id,
        redirect_uri,
        scopes,
    )?))
}

async fn local_origin_guard(
    axum::extract::State(config): axum::extract::State<GuardConfig>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if !is_expected_loopback_host(host, config.expected_port) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let path = request.uri().path();
    let is_health = path == "/healthz";
    let is_bootstrap = path == "/api/v1/session/bootstrap";
    let is_oauth_callback = path == "/oauth/cloudflare/callback";
    let is_preflight = request.method() == Method::OPTIONS;
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());

    // The top-level OAuth redirect originates from Cloudflare, not the local
    // console. It is protected by one-time state + PKCE validation in handler.
    if !is_oauth_callback && !is_health {
        match origin {
            Some(origin) if config.allowed_origins.contains(origin) => {}
            Some(_) => return StatusCode::FORBIDDEN.into_response(),
            None if is_bootstrap => return StatusCode::FORBIDDEN.into_response(),
            None if request.method() != Method::GET
                && request.method() != Method::HEAD
                && !is_preflight =>
            {
                return StatusCode::FORBIDDEN.into_response();
            }
            None => {}
        }
    }

    // Health and OAuth callback are narrow unauthenticated exceptions.
    // Bootstrap is allowed only from an exact trusted browser origin. All
    // remaining API routes require the current process-local session secret.
    if !is_health && !is_oauth_callback && !is_bootstrap && !is_preflight {
        let provided = request
            .headers()
            .get("x-chetap-session")
            .and_then(|value| value.to_str().ok());
        if !session_token_matches(&config.session_token, provided) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
    }

    next.run(request).await
}

fn session_token_matches(expected: &str, provided: Option<&str>) -> bool {
    let Some(provided) = provided else {
        return false;
    };
    if provided.len() != expected.len() {
        return false;
    }
    expected.as_bytes().ct_eq(provided.as_bytes()).unwrap_u8() == 1
}

fn is_expected_loopback_host(host_header: &str, expected_port: u16) -> bool {
    let expected_ipv4 = format!("127.0.0.1:{expected_port}");
    let expected_localhost = format!("localhost:{expected_port}");
    host_header == expected_ipv4 || host_header.eq_ignore_ascii_case(&expected_localhost)
}

#[cfg(test)]
mod tests {
    use super::{is_expected_loopback_host, session_token_matches};

    #[test]
    fn host_guard_requires_loopback_hostname_and_exact_listener_port() {
        assert!(is_expected_loopback_host("127.0.0.1:43821", 43821));
        assert!(is_expected_loopback_host("localhost:43821", 43821));
        assert!(is_expected_loopback_host("LOCALHOST:43821", 43821));

        assert!(!is_expected_loopback_host("127.0.0.1:43820", 43821));
        assert!(!is_expected_loopback_host("localhost", 43821));
        assert!(!is_expected_loopback_host("127.0.0.1", 43821));
        assert!(!is_expected_loopback_host("attacker.example:43821", 43821));
        assert!(!is_expected_loopback_host(
            "127.0.0.1:43821.attacker.example",
            43821
        ));
        assert!(!is_expected_loopback_host(
            "attacker@127.0.0.1:43821",
            43821
        ));
        assert!(!is_expected_loopback_host("", 43821));
    }

    #[test]
    fn session_token_comparison_requires_the_exact_current_secret() {
        let expected = "4a2f8bd5-ef22-41d0-92f7-f14e76c6bb44";
        assert!(session_token_matches(expected, Some(expected)));
        assert!(!session_token_matches(expected, None));
        assert!(!session_token_matches(expected, Some("")));
        assert!(!session_token_matches(
            expected,
            Some("4a2f8bd5-ef22-41d0-92f7-f14e76c6bb45")
        ));
        assert!(!session_token_matches(
            expected,
            Some("4a2f8bd5-ef22-41d0-92f7-f14e76c6bb44-extra")
        ));
    }
}
