use std::{
    env, fs,
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use reqwest::{Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const GITHUB_API: &str = "https://api.github.com";
const PAGE_SIZE: usize = 100;
const MAX_REPOSITORIES: usize = 5_000;
const MAX_PAGES: usize = MAX_REPOSITORIES / PAGE_SIZE + 1;

fn nonempty(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn inventory_within_limit(current: usize, incoming: usize) -> bool {
    current.saturating_add(incoming) <= MAX_REPOSITORIES
}

#[derive(Clone)]
pub struct GitHubAppConfig {
    app_id: u64,
    installation_id: u64,
    private_key_pem: Arc<Zeroizing<String>>,
}

impl GitHubAppConfig {
    pub fn from_env() -> Result<Option<Self>, std::io::Error> {
        let app_id = nonempty(env::var("OPS_GITHUB_APP_ID").ok());
        let installation_id = nonempty(env::var("OPS_GITHUB_INSTALLATION_ID").ok());
        let key_path = nonempty(env::var("OPS_GITHUB_PRIVATE_KEY_PATH").ok());

        if app_id.is_none() && installation_id.is_none() && key_path.is_none() {
            return Ok(None);
        }

        let app_id = app_id
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "OPS_GITHUB_APP_ID is required when GitHub integration is configured",
                )
            })?
            .parse::<u64>()
            .map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "OPS_GITHUB_APP_ID must be a positive integer",
                )
            })?;
        let installation_id = installation_id
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "OPS_GITHUB_INSTALLATION_ID is required when GitHub integration is configured",
                )
            })?
            .parse::<u64>()
            .map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "OPS_GITHUB_INSTALLATION_ID must be a positive integer",
                )
            })?;
        let key_path = key_path.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "OPS_GITHUB_PRIVATE_KEY_PATH is required when GitHub integration is configured",
            )
        })?;

        if app_id == 0 || installation_id == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "GitHub App and installation identifiers must be positive",
            ));
        }

        let path = Path::new(&key_path);
        let metadata = fs::symlink_metadata(path).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "GitHub App private-key file is unavailable",
            )
        })?;
        if !metadata.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "GitHub App private-key path must be a regular file, not a symlink",
            ));
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let mode = metadata.permissions().mode() & 0o777;
            if mode != 0o400 && mode != 0o600 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "GitHub App private-key file must be owner-readable and inaccessible to group/other users (0400 or 0600)",
                ));
            }
        }

        let private_key_pem = Zeroizing::new(fs::read_to_string(path).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "GitHub App private-key file could not be read",
            )
        })?);
        if private_key_pem.len() > 16 * 1024
            || EncodingKey::from_rsa_pem(private_key_pem.as_bytes()).is_err()
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "GitHub App private-key file is not a valid RSA PEM key",
            ));
        }

        Ok(Some(Self {
            app_id,
            installation_id,
            private_key_pem: Arc::new(private_key_pem),
        }))
    }
}

#[derive(Serialize)]
struct AppJwtClaims {
    iat: u64,
    exp: u64,
    iss: String,
}

#[derive(Deserialize)]
struct InstallationTokenResponse {
    token: String,
}

#[derive(Debug, Deserialize)]
pub struct InstallationRepository {
    pub id: u64,
    pub full_name: String,
    pub private: bool,
    pub archived: bool,
    pub fork: bool,
    pub visibility: Option<String>,
    pub default_branch: Option<String>,
    pub html_url: Option<String>,
    pub clone_url: Option<String>,
    pub pushed_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Deserialize)]
struct InstallationRepositoriesPage {
    repositories: Vec<InstallationRepository>,
}

fn app_jwt(config: &GitHubAppConfig) -> Result<Zeroizing<String>, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "System clock is before the Unix epoch".to_owned())?
        .as_secs();
    let claims = AppJwtClaims {
        iat: now.saturating_sub(60),
        exp: now.saturating_add(9 * 60),
        iss: config.app_id.to_string(),
    };
    let key = EncodingKey::from_rsa_pem(config.private_key_pem.as_bytes())
        .map_err(|_| "GitHub App private key could not be initialized".to_owned())?;
    let token = encode(&Header::new(Algorithm::RS256), &claims, &key)
        .map_err(|_| "GitHub App authentication token could not be created".to_owned())?;
    Ok(Zeroizing::new(token))
}

fn github_client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(25))
        .connect_timeout(Duration::from_secs(8))
        .redirect(Policy::none())
        .user_agent("Chetap-Ops/0.1")
        .build()
        .map_err(|_| "GitHub HTTP client could not be initialized".to_owned())
}

async fn installation_token(
    client: &Client,
    config: &GitHubAppConfig,
) -> Result<Zeroizing<String>, String> {
    let jwt = app_jwt(config)?;
    let response = client
        .post(format!(
            "{GITHUB_API}/app/installations/{}/access_tokens",
            config.installation_id
        ))
        .bearer_auth(jwt.as_str())
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .json(&serde_json::json!({}))
        .send()
        .await
        .map_err(|_| "GitHub App installation-token request failed".to_owned())?;

    if !response.status().is_success() {
        return Err("GitHub rejected the App or installation credentials".to_owned());
    }

    let payload = response
        .json::<InstallationTokenResponse>()
        .await
        .map_err(|_| "GitHub returned an invalid installation-token response".to_owned())?;
    if payload.token.is_empty() {
        return Err("GitHub returned an empty installation token".to_owned());
    }
    Ok(Zeroizing::new(payload.token))
}

pub async fn fetch_installation_repositories(
    config: &GitHubAppConfig,
) -> Result<Vec<InstallationRepository>, String> {
    let client = github_client()?;
    let token = installation_token(&client, config).await?;
    let mut repositories = Vec::new();

    for page in 1..=MAX_PAGES {
        let response = client
            .get(format!("{GITHUB_API}/installation/repositories"))
            .bearer_auth(token.as_str())
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .query(&[("per_page", PAGE_SIZE), ("page", page)])
            .send()
            .await
            .map_err(|_| "GitHub repository-inventory request failed".to_owned())?;

        if !response.status().is_success() {
            return Err(
                "GitHub did not allow the installation repository inventory request".to_owned(),
            );
        }

        let payload = response
            .json::<InstallationRepositoriesPage>()
            .await
            .map_err(|_| "GitHub returned an invalid repository-inventory response".to_owned())?;
        let count = payload.repositories.len();
        if !inventory_within_limit(repositories.len(), count) {
            return Err(
                "GitHub installation exceeds the 5,000-repository inventory safety limit"
                    .to_owned(),
            );
        }

        for repository in &payload.repositories {
            if repository.id == 0
                || repository.full_name.trim().is_empty()
                || repository.full_name.len() > 255
                || repository.full_name.chars().any(char::is_control)
            {
                return Err(
                    "GitHub returned repository metadata outside the accepted format".to_owned(),
                );
            }
        }

        repositories.extend(payload.repositories);
        if count < PAGE_SIZE {
            return Ok(repositories);
        }
    }

    Err("GitHub repository inventory exceeded the pagination safety limit".to_owned())
}

#[cfg(test)]
mod tests {
    use super::{MAX_PAGES, MAX_REPOSITORIES, PAGE_SIZE, inventory_within_limit, nonempty};

    #[test]
    fn blank_optional_configuration_is_treated_as_unconfigured() {
        assert_eq!(nonempty(None), None);
        assert_eq!(nonempty(Some(String::new())), None);
        assert_eq!(nonempty(Some("   ".to_owned())), None);
        assert_eq!(
            nonempty(Some("  12345  ".to_owned())),
            Some("12345".to_owned())
        );
    }

    #[test]
    fn repository_inventory_limit_is_inclusive_and_bounded() {
        assert!(inventory_within_limit(4_900, 100));
        assert!(!inventory_within_limit(5_000, 1));
        assert_eq!(MAX_REPOSITORIES, 5_000);
        assert_eq!(MAX_PAGES, MAX_REPOSITORIES / PAGE_SIZE + 1);
    }
}
