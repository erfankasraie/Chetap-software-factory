#![forbid(unsafe_code)]

use std::{
    collections::HashMap,
    env,
    error::Error,
    fmt,
    fs::{self, File, OpenOptions},
    io::{Error as IoError, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer, SigningKey};
use fs2::FileExt;
use rand_core::OsRng;
use reqwest::{Client, StatusCode, Url, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::sleep;
use uuid::Uuid;
use zeroize::Zeroizing;

const KEY_FILE: &str = "agent-key.bin";
const STATE_FILE: &str = "agent-state.json";
const HEARTBEAT_DOMAIN: &[u8] = b"chetap-ops-agent-heartbeat-v1\n";
const DEFAULT_INTERVAL_SECONDS: u64 = 30;
const MAX_INTERVAL_SECONDS: u64 = 3600;

type AgentResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

#[derive(Debug, Serialize, Deserialize)]
struct AgentState {
    schema_version: u32,
    agent_id: Uuid,
    server_base_url: String,
    host_name: String,
    hostname: String,
    platform: String,
    architecture: String,
    agent_version: String,
    sequence: i64,
}

#[derive(Serialize)]
struct EnrollRequest<'a> {
    enrollment_token: &'a str,
    host_name: &'a str,
    hostname: &'a str,
    platform: &'a str,
    architecture: &'a str,
    agent_version: &'a str,
    public_key_base64: String,
}

#[derive(Deserialize)]
struct EnrollResponse {
    status: String,
    agent_id: Uuid,
}

#[derive(Serialize)]
struct HeartbeatPayload {
    sequence: i64,
    agent_version: String,
    metrics: Value,
}

#[derive(Debug)]
enum HeartbeatError {
    Retryable(String),
    Fatal(String),
}

impl fmt::Display for HeartbeatError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Retryable(message) | Self::Fatal(message) => formatter.write_str(message),
        }
    }
}

impl Error for HeartbeatError {}

fn io_error(kind: ErrorKind, message: impl Into<String>) -> IoError {
    IoError::new(kind, message.into())
}

fn other_io_error(message: impl Into<String>) -> IoError {
    let message = message.into();
    IoError::other(message)
}

fn ensure_only_options(options: &HashMap<String, String>, allowed: &[&str]) -> AgentResult<()> {
    if let Some(option) = options
        .keys()
        .find(|option| !allowed.contains(&option.as_str()))
    {
        return Err(io_error(
            ErrorKind::InvalidInput,
            format!("Unsupported option: {option}"),
        )
        .into());
    }
    Ok(())
}

fn parse_options(args: &[String]) -> AgentResult<HashMap<String, String>> {
    if !args.chunks_exact(2).remainder().is_empty() {
        return Err(io_error(ErrorKind::InvalidInput, "Every option must have a value.").into());
    }

    let mut options = HashMap::new();
    for pair in args.chunks_exact(2) {
        if !pair[0].starts_with("--") || pair[0].len() <= 2 {
            return Err(io_error(
                ErrorKind::InvalidInput,
                format!("Invalid option: {}", pair[0]),
            )
            .into());
        }
        if options.insert(pair[0].clone(), pair[1].clone()).is_some() {
            return Err(io_error(
                ErrorKind::InvalidInput,
                format!("Duplicate option: {}", pair[0]),
            )
            .into());
        }
    }

    Ok(options)
}

fn required_option(options: &HashMap<String, String>, key: &str) -> AgentResult<String> {
    options
        .get(key)
        .filter(|value| !value.trim().is_empty())
        .cloned()
        .ok_or_else(|| {
            io_error(
                ErrorKind::InvalidInput,
                format!("Missing required option {key}."),
            )
            .into()
        })
}

fn default_state_dir() -> PathBuf {
    if let Some(path) = env::var_os("OPS_AGENT_STATE_DIR").filter(|value| !value.is_empty()) {
        return PathBuf::from(path);
    }
    if let Some(home) = env::var_os("HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("chetap-ops-agent");
    }
    PathBuf::from(".chetap-ops-agent")
}

fn configured_state_dir(options: &HashMap<String, String>) -> AgentResult<PathBuf> {
    match options.get("--state-dir") {
        Some(path) if path.trim().is_empty() => Err(io_error(
            ErrorKind::InvalidInput,
            "State directory must not be empty.",
        )
        .into()),
        Some(path) => Ok(PathBuf::from(path)),
        None => Ok(default_state_dir()),
    }
}

fn ensure_state_dir(path: &Path) -> AgentResult<()> {
    if path.as_os_str().is_empty() {
        return Err(io_error(
            ErrorKind::InvalidInput,
            "Agent state path must not be empty.",
        )
        .into());
    }

    let existing = match fs::symlink_metadata(path) {
        Ok(metadata) => Some(metadata),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };

    if let Some(metadata) = existing {
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(io_error(
                ErrorKind::PermissionDenied,
                "Agent state path must be a real directory, not a symlink.",
            )
            .into());
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o7777 != 0o700 {
                return Err(io_error(
                    ErrorKind::PermissionDenied,
                    "Existing Agent state directory must have exactly owner-only permissions (0700).",
                )
                .into());
            }
        }
    } else {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(path)?;

        let metadata = fs::symlink_metadata(path)?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(io_error(
                ErrorKind::PermissionDenied,
                "Agent state path must be a real directory, not a symlink.",
            )
            .into());
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o7777 != 0o700 {
                return Err(io_error(
                    ErrorKind::PermissionDenied,
                    "New Agent state directory was not created with owner-only permissions (0700).",
                )
                .into());
            }
        }
    }

    Ok(())
}

fn validate_private_file(path: &Path) -> AgentResult<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(io_error(
            ErrorKind::PermissionDenied,
            "Agent secret/state file must be a regular file, not a symlink.",
        )
        .into());
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o7777 != 0o600 {
            return Err(io_error(
                ErrorKind::PermissionDenied,
                format!(
                    "{} must have exactly owner-only permissions (0600).",
                    path.display()
                ),
            )
            .into());
        }
    }

    Ok(())
}

fn acquire_agent_lock(state_dir: &Path) -> AgentResult<File> {
    let path = state_dir.join("agent.lock");
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(io_error(
                    ErrorKind::PermissionDenied,
                    "Agent lock path must be a regular file, not a symlink.",
                )
                .into());
            }
            validate_private_file(&path)?;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }

    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let file = options.open(&path)?;
    validate_private_file(&path)?;
    file.try_lock_exclusive().map_err(|_| {
        io_error(
            ErrorKind::AlreadyExists,
            "Another Chetap Ops Agent process already holds this state directory.",
        )
    })?;
    Ok(file)
}

fn create_private_file(path: &Path, bytes: &[u8]) -> AgentResult<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let mut file = options.open(path)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = fs::remove_file(path);
        return Err(error.into());
    }
    Ok(())
}

fn read_or_create_signing_key(state_dir: &Path) -> AgentResult<SigningKey> {
    let key_path = state_dir.join(KEY_FILE);
    if key_path.exists() {
        validate_private_file(&key_path)?;
        let mut bytes = Zeroizing::new(Vec::new());
        File::open(&key_path)?.read_to_end(&mut bytes)?;
        let mut seed: [u8; 32] = bytes.as_slice().try_into().map_err(|_| {
            io_error(
                ErrorKind::InvalidData,
                "Ed25519 private key file must contain exactly 32 bytes.",
            )
        })?;
        let signing_key = SigningKey::from_bytes(&seed);
        seed.fill(0);
        bytes.fill(0);
        return Ok(signing_key);
    }

    let key = SigningKey::generate(&mut OsRng);
    let mut seed = key.to_bytes();
    let creation = create_private_file(&key_path, &seed);
    seed.fill(0);
    match creation {
        Ok(()) => Ok(key),
        Err(_error) if key_path.exists() => {
            // Another agent process may have created the key concurrently.
            read_or_create_signing_key(state_dir)
        }
        Err(error) => Err(error),
    }
}

fn write_state_atomic(state_dir: &Path, state: &AgentState) -> AgentResult<()> {
    let destination = state_dir.join(STATE_FILE);
    let temporary = state_dir.join(format!(".state-{}.tmp", Uuid::new_v4()));
    let bytes = serde_json::to_vec_pretty(state)?;

    create_private_file(&temporary, &bytes)?;
    if let Err(error) = fs::rename(&temporary, &destination) {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }

    #[cfg(unix)]
    File::open(state_dir)?.sync_all()?;

    Ok(())
}

fn read_state(state_dir: &Path) -> AgentResult<AgentState> {
    let path = state_dir.join(STATE_FILE);
    validate_private_file(&path)?;
    let bytes = fs::read(path)?;
    let state: AgentState = serde_json::from_slice(&bytes)?;
    if state.schema_version != 1 || state.sequence < 0 {
        return Err(io_error(
            ErrorKind::InvalidData,
            "Unsupported Agent state version or invalid heartbeat sequence.",
        )
        .into());
    }
    validate_server_base_url(&state.server_base_url)?;
    Ok(state)
}

fn validate_server_base_url(input: &str) -> AgentResult<String> {
    let mut url = Url::parse(input)?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(io_error(
            ErrorKind::InvalidInput,
            "Server URL must not contain credentials, query parameters, or fragments.",
        )
        .into());
    }

    let host = url.host_str().ok_or_else(|| {
        io_error(
            ErrorKind::InvalidInput,
            "Server URL must include a hostname.",
        )
    })?;
    let is_loopback = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .or_else(|_| {
                host.trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse::<std::net::IpAddr>()
            })
            .map(|address| address.is_loopback())
            .unwrap_or(false);

    match url.scheme() {
        "https" => {}
        "http" if is_loopback => {}
        _ => {
            return Err(io_error(
                ErrorKind::PermissionDenied,
                "Host Agent requires HTTPS; plain HTTP is allowed only for localhost/loopback development.",
            )
            .into());
        }
    }

    let base_path = url.path().trim_end_matches('/');
    let normalized_path = if base_path.is_empty() {
        "/".to_owned()
    } else {
        format!("{base_path}/")
    };
    url.set_path(&normalized_path);
    Ok(url.to_string())
}

fn endpoint(base_url: &str, path: &str) -> AgentResult<Url> {
    Ok(Url::parse(base_url)?.join(path)?)
}

fn http_client() -> AgentResult<Client> {
    Ok(Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("chetap-ops-agent/", env!("CARGO_PKG_VERSION")))
        .build()?)
}

async fn enroll(options: &HashMap<String, String>) -> AgentResult<()> {
    ensure_only_options(
        options,
        &[
            "--server",
            "--host-name",
            "--hostname",
            "--platform",
            "--architecture",
            "--version",
            "--state-dir",
        ],
    )?;
    let server_base_url = validate_server_base_url(&required_option(options, "--server")?)?;
    let host_name = required_option(options, "--host-name")?.trim().to_owned();
    let hostname = required_option(options, "--hostname")?.trim().to_owned();
    let platform = required_option(options, "--platform")?.trim().to_owned();
    let architecture = required_option(options, "--architecture")?
        .trim()
        .to_owned();
    let agent_version = required_option(options, "--version")?.trim().to_owned();
    let state_dir = configured_state_dir(options)?;

    for (field, value, maximum) in [
        ("host name", &host_name, 120),
        ("hostname", &hostname, 255),
        ("platform", &platform, 80),
        ("architecture", &architecture, 80),
        ("version", &agent_version, 80),
    ] {
        if value.is_empty() || value.len() > maximum || value.chars().any(char::is_control) {
            return Err(io_error(
                ErrorKind::InvalidInput,
                format!(
                    "Invalid {field}: must contain 1 to {maximum} bytes and no control characters."
                ),
            )
            .into());
        }
    }

    let enrollment_token = Zeroizing::new(
        env::var("OPS_AGENT_ENROLLMENT_TOKEN")
            .map_err(|_| io_error(
                ErrorKind::InvalidInput,
                "Set OPS_AGENT_ENROLLMENT_TOKEN in the environment; do not pass the enrollment token as a command-line argument.",
            ))?,
    );
    if enrollment_token.trim().len() < 32 {
        return Err(io_error(
            ErrorKind::InvalidInput,
            "Enrollment token is unexpectedly short.",
        )
        .into());
    }

    ensure_state_dir(&state_dir)?;
    let _agent_lock = acquire_agent_lock(&state_dir)?;
    let state_path = state_dir.join(STATE_FILE);
    if state_path.exists() {
        return Err(io_error(ErrorKind::AlreadyExists, "This state directory already contains an enrolled Agent. Use a new directory for another host.").into());
    }

    let signing_key = read_or_create_signing_key(&state_dir)?;
    let public_key_base64 = STANDARD.encode(signing_key.verifying_key().as_bytes());

    let request = EnrollRequest {
        enrollment_token: enrollment_token.trim(),
        host_name: &host_name,
        hostname: &hostname,
        platform: &platform,
        architecture: &architecture,
        agent_version: &agent_version,
        public_key_base64,
    };

    let response = http_client()?
        .post(endpoint(&server_base_url, "api/v1/agents/enroll")?)
        .json(&request)
        .send()
        .await?;

    let status = response.status();
    let response_body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(other_io_error(format!(
            "Enrollment failed with HTTP {status}: {response_body}"
        ))
        .into());
    }

    let enrolled: EnrollResponse = serde_json::from_str(&response_body)?;
    if enrolled.status != "enrolled" {
        return Err(io_error(
            ErrorKind::InvalidData,
            "API returned an unexpected enrollment status.",
        )
        .into());
    }

    let state = AgentState {
        schema_version: 1,
        agent_id: enrolled.agent_id,
        server_base_url,
        host_name,
        hostname,
        platform,
        architecture,
        agent_version,
        sequence: 0,
    };
    write_state_atomic(&state_dir, &state)?;

    println!("Host Agent enrolled successfully.");
    println!("Agent ID: {}", state.agent_id);
    println!("State directory: {}", state_dir.display());
    println!("Private key remains on this host in {KEY_FILE}.");
    Ok(())
}

fn proc_number(path: &str, index: usize) -> Option<f64> {
    fs::read_to_string(path)
        .ok()?
        .split_whitespace()
        .nth(index)?
        .parse::<f64>()
        .ok()
}

fn meminfo_value(key: &str) -> Option<u64> {
    let contents = fs::read_to_string("/proc/meminfo").ok()?;
    let line = contents.lines().find(|line| line.starts_with(key))?;
    let kilobytes = line.split_whitespace().nth(1)?.parse::<u64>().ok()?;
    Some(kilobytes.saturating_mul(1024))
}

fn collect_metrics() -> Value {
    let mut metrics = serde_json::Map::new();

    if let Some(uptime) = proc_number("/proc/uptime", 0) {
        metrics.insert("uptime_seconds".into(), json!(uptime));
    }

    if let Ok(load_contents) = fs::read_to_string("/proc/loadavg") {
        let load: Vec<f64> = load_contents
            .split_whitespace()
            .take(3)
            .filter_map(|value| value.parse::<f64>().ok())
            .collect();
        if load.len() == 3 {
            metrics.insert("load_average".into(), json!(load));
        }
    }

    let mut memory = serde_json::Map::new();
    if let Some(total) = meminfo_value("MemTotal:") {
        memory.insert("total_bytes".into(), json!(total));
    }
    if let Some(available) = meminfo_value("MemAvailable:") {
        memory.insert("available_bytes".into(), json!(available));
    }
    if !memory.is_empty() {
        metrics.insert("memory".into(), Value::Object(memory));
    }

    metrics.insert(
        "agent".into(),
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "platform": env::consts::OS,
            "architecture": env::consts::ARCH
        }),
    );

    Value::Object(metrics)
}

fn heartbeat_signing_message(agent_id: Uuid, body: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(HEARTBEAT_DOMAIN.len() + 36 + body.len());
    message.extend_from_slice(HEARTBEAT_DOMAIN);
    message.extend_from_slice(agent_id.to_string().as_bytes());
    message.push(b'\n');
    message.extend_from_slice(body);
    message
}

async fn send_heartbeat(
    client: &Client,
    state_dir: &Path,
    state: &mut AgentState,
    signing_key: &SigningKey,
) -> Result<(), HeartbeatError> {
    let next_sequence = state.sequence.checked_add(1).ok_or_else(|| {
        HeartbeatError::Fatal(
            "Heartbeat sequence is exhausted; operator intervention is required.".into(),
        )
    })?;

    // Persist the sequence before sending. A crash can create a harmless gap,
    // but it cannot cause the Agent to reuse an already-sent sequence number.
    state.sequence = next_sequence;
    write_state_atomic(state_dir, state).map_err(|error| {
        HeartbeatError::Fatal(format!("Could not persist heartbeat sequence: {error}"))
    })?;

    let payload = HeartbeatPayload {
        sequence: next_sequence,
        agent_version: state.agent_version.clone(),
        metrics: collect_metrics(),
    };
    let body = serde_json::to_vec(&payload).map_err(|error| {
        HeartbeatError::Fatal(format!("Could not serialize heartbeat: {error}"))
    })?;
    let signature = signing_key.sign(&heartbeat_signing_message(state.agent_id, &body));
    let signature_base64 = STANDARD.encode(signature.to_bytes());

    let response = client
        .post(
            endpoint(&state.server_base_url, "api/v1/agents/heartbeat").map_err(|error| {
                HeartbeatError::Fatal(format!("Invalid heartbeat endpoint: {error}"))
            })?,
        )
        .header("x-ops-agent-id", state.agent_id.to_string())
        .header("x-ops-signature", signature_base64)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body)
        .send()
        .await
        .map_err(|error| HeartbeatError::Retryable(format!("Heartbeat network error: {error}")))?;

    let status = response.status();
    if status.is_success() {
        println!(
            "Heartbeat accepted: agent={} sequence={}",
            state.agent_id, next_sequence
        );
        return Ok(());
    }

    let response_body = response.text().await.unwrap_or_default();
    let message = format!("Heartbeat rejected with HTTP {status}: {response_body}");
    if status.is_client_error() && status != StatusCode::TOO_MANY_REQUESTS {
        Err(HeartbeatError::Fatal(message))
    } else {
        Err(HeartbeatError::Retryable(message))
    }
}

async fn run_agent(state_dir: &Path, interval_seconds: u64) -> AgentResult<()> {
    if !(5..=MAX_INTERVAL_SECONDS).contains(&interval_seconds) {
        return Err(io_error(
            ErrorKind::InvalidInput,
            format!("Heartbeat interval must be between 5 and {MAX_INTERVAL_SECONDS} seconds."),
        )
        .into());
    }

    ensure_state_dir(state_dir)?;
    let _agent_lock = acquire_agent_lock(state_dir)?;
    let mut state = read_state(state_dir)?;
    let key_path = state_dir.join(KEY_FILE);
    validate_private_file(&key_path)?;
    let mut seed = Zeroizing::new([0_u8; 32]);
    File::open(&key_path)?.read_exact(&mut seed[..])?;
    let signing_key = SigningKey::from_bytes(&seed);

    let client = http_client()?;
    let interval = Duration::from_secs(interval_seconds);

    #[cfg(unix)]
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;

    println!(
        "Host Agent running: agent={} interval={}s; no command-execution capability is enabled.",
        state.agent_id, interval_seconds
    );

    loop {
        match send_heartbeat(&client, state_dir, &mut state, &signing_key).await {
            Ok(()) => {}
            Err(HeartbeatError::Retryable(message)) => {
                eprintln!("{message}; retrying after the configured interval.");
            }
            Err(HeartbeatError::Fatal(message)) => {
                return Err(io_error(ErrorKind::PermissionDenied, message).into());
            }
        }

        #[cfg(unix)]
        tokio::select! {
            _ = sleep(interval) => {}
            signal = tokio::signal::ctrl_c() => {
                signal?;
                println!("Host Agent stopped.");
                return Ok(());
            }
            _ = terminate.recv() => {
                println!("Host Agent received SIGTERM and stopped.");
                return Ok(());
            }
        }

        #[cfg(not(unix))]
        tokio::select! {
            _ = sleep(interval) => {}
            signal = tokio::signal::ctrl_c() => {
                signal?;
                println!("Host Agent stopped.");
                return Ok(());
            }
        }
    }
}

fn print_usage() {
    eprintln!(
        "Chetap Ops Host Agent

Commands:
  chetap-ops-agent enroll --server URL --host-name NAME --hostname HOST --platform PLATFORM --architecture ARCH --version VERSION [--state-dir PATH]
  chetap-ops-agent run [--state-dir PATH] [--interval-seconds N]

Enrollment:
  Set OPS_AGENT_ENROLLMENT_TOKEN in the environment for the one-time token.
  Use HTTPS for remote APIs; HTTP is accepted only for localhost/loopback.

Security:
  The private Ed25519 key is stored locally with owner-only permissions.
  The Agent sends signed heartbeats only. It has no shell or job execution mode."
    );
}

#[tokio::main]
async fn main() -> AgentResult<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(command) = args.first() else {
        print_usage();
        return Err(io_error(ErrorKind::InvalidInput, "A command is required.").into());
    };

    if command == "--help" || command == "help" {
        print_usage();
        return Ok(());
    }

    let options = parse_options(&args[1..])?;
    match command.as_str() {
        "enroll" => enroll(&options).await,
        "run" => {
            ensure_only_options(&options, &["--state-dir", "--interval-seconds"])?;
            let state_dir = configured_state_dir(&options)?;
            let interval_seconds = options
                .get("--interval-seconds")
                .map(|value| value.parse::<u64>())
                .transpose()?
                .unwrap_or(DEFAULT_INTERVAL_SECONDS);
            run_agent(&state_dir, interval_seconds).await
        }
        _ => {
            print_usage();
            Err(io_error(
                ErrorKind::InvalidInput,
                format!("Unknown command: {command}"),
            )
            .into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{heartbeat_signing_message, validate_server_base_url};
    use ed25519_dalek::{Signer, SigningKey};
    use uuid::Uuid;

    #[test]
    fn heartbeat_wire_format_matches_api_contract() {
        let key = SigningKey::from_bytes(&[7_u8; 32]);
        let agent_id = Uuid::from_u128(1);
        let body = br#"{"sequence":1,"agent_version":"0.1.0","metrics":{}}"#;

        let mut expected = b"chetap-ops-agent-heartbeat-v1\n".to_vec();
        expected.extend_from_slice(agent_id.to_string().as_bytes());
        expected.push(b'\n');
        expected.extend_from_slice(body);

        let message = heartbeat_signing_message(agent_id, body);
        assert_eq!(message, expected);
        let signature = key.sign(&message);
        assert!(
            key.verifying_key()
                .verify_strict(&expected, &signature)
                .is_ok()
        );
    }

    #[test]
    fn heartbeat_signature_is_bound_to_agent_and_exact_body() {
        let key = SigningKey::from_bytes(&[9_u8; 32]);
        let agent_id = Uuid::from_u128(10);
        let body = br#"{"sequence":8}"#;
        let signature = key.sign(&heartbeat_signing_message(agent_id, body));

        assert!(
            key.verifying_key()
                .verify_strict(
                    &heartbeat_signing_message(Uuid::from_u128(11), body),
                    &signature
                )
                .is_err()
        );
        assert!(
            key.verifying_key()
                .verify_strict(
                    &heartbeat_signing_message(agent_id, br#"{"sequence":9}"#),
                    &signature
                )
                .is_err()
        );
    }

    #[test]
    fn remote_server_requires_https() {
        assert!(validate_server_base_url("http://ops.example.com").is_err());
        assert!(validate_server_base_url("http://127.0.0.1:18080").is_ok());
        assert!(validate_server_base_url("http://localhost:18080").is_ok());
        assert!(validate_server_base_url("http://[::1]:18080").is_ok());
        assert!(validate_server_base_url("https://ops.example.com").is_ok());
    }

    #[test]
    fn server_url_rejects_embedded_credentials_and_query_strings() {
        assert!(validate_server_base_url("https://user:pass@ops.example.com").is_err());
        assert!(validate_server_base_url("https://ops.example.com?token=secret").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn private_key_is_persisted_with_owner_only_permissions_and_reused() {
        use super::{ensure_state_dir, read_or_create_signing_key};
        use std::{fs, os::unix::fs::PermissionsExt};

        let directory = std::env::temp_dir().join(format!("chetap-agent-test-{}", Uuid::new_v4()));
        ensure_state_dir(&directory).expect("create private state directory");

        let first = read_or_create_signing_key(&directory).expect("create signing key");
        let second = read_or_create_signing_key(&directory).expect("reload signing key");
        assert_eq!(
            first.verifying_key().to_bytes(),
            second.verifying_key().to_bytes()
        );

        let directory_mode = fs::metadata(&directory)
            .expect("read directory metadata")
            .permissions()
            .mode()
            & 0o777;
        let key_mode = fs::metadata(directory.join("agent-key.bin"))
            .expect("read key metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(directory_mode, 0o700);
        assert_eq!(key_mode, 0o600);

        fs::remove_dir_all(directory).expect("remove test state directory");
    }

    #[cfg(unix)]
    #[test]
    fn unsafe_existing_state_directory_is_rejected_without_chmod() {
        use super::ensure_state_dir;
        use std::{fs, os::unix::fs::PermissionsExt};

        let directory =
            std::env::temp_dir().join(format!("chetap-agent-unsafe-{}", Uuid::new_v4()));
        fs::create_dir(&directory).expect("create test directory");
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o755))
            .expect("set broad test permissions");

        assert!(ensure_state_dir(&directory).is_err());
        let mode = fs::metadata(&directory)
            .expect("read directory metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o755);

        fs::remove_dir_all(directory).expect("remove test directory");
    }

    #[cfg(unix)]
    #[test]
    fn dangling_lock_symlink_is_rejected_without_creating_its_target() {
        use super::{acquire_agent_lock, ensure_state_dir};
        use std::{fs, os::unix::fs::symlink};

        let directory =
            std::env::temp_dir().join(format!("chetap-agent-dangling-{}", Uuid::new_v4()));
        ensure_state_dir(&directory).expect("create private state directory");
        let external_target = directory.with_extension("outside-lock-target");
        symlink(&external_target, directory.join("agent.lock"))
            .expect("create dangling lock symlink");

        assert!(acquire_agent_lock(&directory).is_err());
        assert!(!external_target.exists());

        fs::remove_dir_all(&directory).expect("remove test state directory");
    }

    #[cfg(unix)]
    #[test]
    fn agent_state_lock_prevents_a_second_process_from_starting() {
        use super::{acquire_agent_lock, ensure_state_dir};
        use std::fs;

        let directory = std::env::temp_dir().join(format!("chetap-agent-lock-{}", Uuid::new_v4()));
        ensure_state_dir(&directory).expect("create private state directory");

        let first = acquire_agent_lock(&directory).expect("acquire first lock");
        assert!(acquire_agent_lock(&directory).is_err());
        drop(first);
        assert!(acquire_agent_lock(&directory).is_ok());

        fs::remove_dir_all(directory).expect("remove test state directory");
    }
}
