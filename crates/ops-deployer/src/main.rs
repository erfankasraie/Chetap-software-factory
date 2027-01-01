use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    os::unix::fs::{FileTypeExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
};

const MAX_FRAME: usize = 16 * 1024;
const TIMEOUT: &str = "/usr/bin/timeout";

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    socket_path: PathBuf,
    docker_binary: PathBuf,
    project_directory: PathBuf,
    env_file: PathBuf,
    override_directory: PathBuf,
    production_lock_file: PathBuf,
    #[serde(default = "default_timeout")]
    command_timeout_seconds: u64,
    targets: Vec<Target>,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    release_unit: String,
    service: String,
    compose_files: Vec<PathBuf>,
    #[serde(default)]
    profiles: Vec<String>,
    #[serde(default)]
    required_dependencies: Vec<String>,
    #[serde(default)]
    healthcheck_required: bool,
    #[serde(default = "default_health_timeout")]
    health_timeout_seconds: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    request_id: String,
    operation: String,
    release_unit: Option<String>,
    target_image_id: Option<String>,
    expected_current_image_id: Option<String>,
}
#[derive(Serialize)]
struct Response {
    ok: bool,
    request_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    service: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    current_image_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    health: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rolled_back: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_code: Option<String>,
    message: String,
}
#[derive(Clone)]
struct Container {
    image_id: String,
    state: String,
    health: String,
}
impl Response {
    fn ok(id: &str, msg: &str) -> Self {
        Self {
            ok: true,
            request_id: id.into(),
            release_unit: None,
            service: None,
            current_image_id: None,
            state: None,
            health: None,
            rolled_back: None,
            error_code: None,
            message: msg.into(),
        }
    }
    fn err(id: &str, code: &str, msg: &str) -> Self {
        Self {
            ok: false,
            request_id: id.into(),
            release_unit: None,
            service: None,
            current_image_id: None,
            state: None,
            health: None,
            rolled_back: None,
            error_code: Some(code.into()),
            message: msg.into(),
        }
    }
    fn target(mut self, t: &Target) -> Self {
        self.release_unit = Some(t.release_unit.clone());
        self.service = Some(t.service.clone());
        self
    }
    fn state(mut self, c: &Container) -> Self {
        self.current_image_id = Some(c.image_id.clone());
        self.state = Some(c.state.clone());
        self.health = Some(c.health.clone());
        self
    }
}
fn default_timeout() -> u64 {
    120
}
fn default_health_timeout() -> u64 {
    120
}
fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn service_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}
fn image_id(s: &str) -> bool {
    s.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}
fn request_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}
fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && !path.is_absolute()
        && path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}
fn load(path: &Path) -> Result<Config, String> {
    let raw = fs::read_to_string(path).map_err(|_| "config_read_failed")?;
    let c: Config = toml::from_str(&raw).map_err(|_| "config_parse_failed")?;
    if !c.socket_path.is_absolute()
        || !c.project_directory.is_absolute()
        || !c.docker_binary.is_absolute()
        || !c.override_directory.is_absolute()
        || !c.production_lock_file.is_absolute()
        || !c.docker_binary.is_file()
        || !Path::new(TIMEOUT).is_file()
        || !c.env_file.is_file()
        || c.command_timeout_seconds == 0
        || c.command_timeout_seconds > 600
        || c.targets.is_empty()
    {
        return Err("config_invalid".into());
    }
    let (mut units, mut services) = (HashSet::new(), HashSet::new());
    for t in &c.targets {
        if !ident(&t.release_unit)
            || !service_name(&t.service)
            || !units.insert(t.release_unit.clone())
            || !services.insert(t.service.clone())
            || t.compose_files.is_empty()
            || t.health_timeout_seconds == 0
            || t.health_timeout_seconds > 300
            || t.compose_files
                .iter()
                .any(|p| !relative(p) || !c.project_directory.join(p).is_file())
            || t.profiles.iter().any(|p| !ident(p))
            || t.required_dependencies
                .iter()
                .any(|p| !service_name(p) || p == &t.service)
        {
            return Err("target_config_invalid".into());
        }
    }
    Ok(c)
}
fn run(c: &Config, args: &[String], seconds: u64) -> Result<Output, String> {
    Command::new(TIMEOUT)
        .arg("--signal=TERM")
        .arg("--kill-after=10s")
        .arg(seconds.to_string())
        .arg(&c.docker_binary)
        .args(args)
        .current_dir(&c.project_directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "docker_command_unavailable".into())
}
fn compose_args(c: &Config, t: &Target) -> Vec<String> {
    let mut a = vec![
        "compose".into(),
        "--project-directory".into(),
        c.project_directory.to_string_lossy().into_owned(),
        "--env-file".into(),
        c.env_file.to_string_lossy().into_owned(),
    ];
    for f in &t.compose_files {
        a.push("-f".into());
        a.push(c.project_directory.join(f).to_string_lossy().into_owned());
    }
    for p in &t.profiles {
        a.push("--profile".into());
        a.push(p.clone());
    }
    // Include every persisted unit override so every Compose invocation sees
    // the same effective image assignments as the production deploy script.
    for release in &c.targets {
        let override_path = c
            .override_directory
            .join(format!("{}.yaml", release.release_unit));
        if override_path.is_file() {
            a.push("-f".into());
            a.push(override_path.to_string_lossy().into_owned());
        }
    }
    a
}
fn compose(c: &Config, t: &Target, suffix: &[String]) -> Result<String, String> {
    let mut a = compose_args(c, t);
    a.extend(suffix.iter().cloned());
    let o = run(c, &a, c.command_timeout_seconds)?;
    if !o.status.success() {
        return Err("compose_failed".into());
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().into())
}
fn docker(c: &Config, args: &[String]) -> Result<String, String> {
    let o = run(c, args, c.command_timeout_seconds)?;
    if !o.status.success() {
        return Err("docker_failed".into());
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().into())
}
fn container(c: &Config, t: &Target, name: &str) -> Result<Option<Container>, String> {
    let ids = compose(c, t, &["ps".into(), "-q".into(), name.into()])?;
    let ids: Vec<_> = ids
        .lines()
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .collect();
    if ids.is_empty() {
        return Ok(None);
    }
    if ids.len() != 1 || ids[0].len() > 128 || !ids[0].bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("container_cardinality_invalid".into());
    }
    let fmt = "{{.Image}}|{{.State.Status}}|{{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}}";
    let info = docker(
        c,
        &[
            "inspect".into(),
            "--format".into(),
            fmt.into(),
            ids[0].into(),
        ],
    )?;
    let mut p = info.split('|');
    let result = Container {
        image_id: p.next().unwrap_or("").trim().into(),
        state: p.next().unwrap_or("").trim().into(),
        health: p.next().unwrap_or("").trim().into(),
    };
    if p.next().is_some()
        || !image_id(&result.image_id)
        || result.state.is_empty()
        || result.health.is_empty()
    {
        return Err("container_inspection_invalid".into());
    }
    Ok(Some(result))
}
fn inspect(c: &Config, t: &Target) -> Result<Container, String> {
    let services = compose(c, t, &["config".into(), "--services".into()])?;
    let services: HashSet<_> = services.lines().map(str::trim).map(str::to_owned).collect();
    if !services.contains(&t.service)
        || t.required_dependencies
            .iter()
            .any(|x| !services.contains(x))
    {
        return Err("compose_target_mismatch".into());
    }
    for dep in &t.required_dependencies {
        let state = container(c, t, dep)?.ok_or("dependency_not_running")?;
        if state.state != "running" || !matches!(state.health.as_str(), "healthy" | "none") {
            return Err("dependency_not_healthy".into());
        }
    }
    let state = container(c, t, &t.service)?.ok_or("service_not_running")?;
    if state.state != "running"
        || (t.healthcheck_required && state.health != "healthy")
        || (!t.healthcheck_required && !matches!(state.health.as_str(), "healthy" | "none"))
    {
        return Err("service_not_healthy".into());
    }
    Ok(state)
}
fn tag(c: &Config, t: &Target, id: &str) -> Result<String, String> {
    if !image_id(id) {
        return Err("invalid_image_id".into());
    }
    docker(c, &["image".into(), "inspect".into(), id.into()])?;
    let name = format!("chetap-ops-release/{}:{}", t.release_unit, &id[7..]);
    docker(c, &["image".into(), "tag".into(), id.into(), name.clone()])?;
    Ok(name)
}
fn compose_override_yaml(service: &str, image: &str) -> Result<String, String> {
    let encoded_image =
        serde_json::to_string(image).map_err(|_| "yaml_encode_failed".to_owned())?;
    Ok(format!(
        "services:\n  {service}:\n    image: {encoded_image}\n    pull_policy: never\n"
    ))
}

fn write_persistent_override(
    c: &Config,
    t: &Target,
    request: &str,
    image: &str,
) -> Result<(), String> {
    if !request_id(request) {
        return Err("invalid_request_id".into());
    }
    fs::create_dir_all(&c.override_directory).map_err(|_| "override_directory_unavailable")?;
    let path = c
        .override_directory
        .join(format!("{}.yaml", t.release_unit));
    let temp = c
        .override_directory
        .join(format!(".{}.{}.tmp", t.release_unit, request));
    let yaml = compose_override_yaml(&t.service, image)?;
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|_| "override_create_failed")?;
        file.set_permissions(fs::Permissions::from_mode(0o640))
            .map_err(|_| "override_permissions_failed")?;
        file.write_all(yaml.as_bytes())
            .map_err(|_| "override_write_failed")?;
        file.sync_all().map_err(|_| "override_sync_failed")?;
        fs::rename(&temp, &path).map_err(|_| "override_replace_failed")?;
        fs::File::open(&c.override_directory)
            .and_then(|directory| directory.sync_all())
            .map_err(|_| "override_directory_sync_failed")?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn apply(c: &Config, t: &Target, req: &str, id: &str) -> Result<(), String> {
    let image = tag(c, t, id)?;
    write_persistent_override(c, t, req, &image)?;
    let mut args = compose_args(c, t);
    args.extend([
        "up".into(),
        "-d".into(),
        "--no-deps".into(),
        "--no-build".into(),
        "--pull".into(),
        "never".into(),
        t.service.clone(),
    ]);
    let o = run(
        c,
        &args,
        c.command_timeout_seconds.max(t.health_timeout_seconds + 60),
    )?;
    if !o.status.success() {
        return Err("compose_start_failed".into());
    }
    Ok(())
}

fn wait_health(c: &Config, t: &Target, expected: &str) -> Result<Container, String> {
    let until = Instant::now() + Duration::from_secs(t.health_timeout_seconds);
    loop {
        if let Some(s) = container(c, t, &t.service)? {
            let healthy = if t.healthcheck_required {
                s.health == "healthy"
            } else {
                matches!(s.health.as_str(), "healthy" | "none")
            };
            if s.state == "running" && s.image_id == expected && healthy {
                return Ok(s);
            }
            if s.state == "exited" || s.health == "unhealthy" {
                return Err("health_failed".into());
            }
        }
        if Instant::now() >= until {
            return Err("health_timeout".into());
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}
fn acquire_production_lock(c: &Config) -> Result<fs::File, String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&c.production_lock_file)
        .map_err(|_| "production_lock_unavailable".to_owned())?;
    file.try_lock_exclusive()
        .map_err(|_| "production_operation_busy".to_owned())?;
    Ok(file)
}

fn find_target<'a>(c: &'a Config, unit: &str) -> Option<&'a Target> {
    c.targets.iter().find(|t| t.release_unit == unit)
}
fn handle(c: &Config, req: Request, lock: &Mutex<()>) -> Response {
    let id = &req.request_id;
    if !request_id(id) {
        return Response::err(
            "invalid",
            "invalid_request_id",
            "Invalid request identifier.",
        );
    }
    if req.operation == "ping" {
        return Response::ok(id, "Docker broker available.");
    }
    let Some(unit) = req.release_unit.as_deref() else {
        return Response::err(id, "release_unit_required", "A release unit is required.");
    };
    let Some(t) = find_target(c, unit) else {
        return Response::err(
            id,
            "release_unit_not_allowlisted",
            "This release unit is not allowlisted on this host.",
        );
    };
    let _guard = match lock.lock() {
        Ok(g) => g,
        Err(_) => {
            return Response::err(
                id,
                "executor_lock_failed",
                "Deployment lock is unavailable.",
            )
            .target(t);
        }
    };
    // Coordinate with deploy/production.sh, which locks this same file
    // before a full-stack deployment, migration, backup or status operation.
    let _host_lock = match acquire_production_lock(c) {
        Ok(file) => file,
        Err(_) => {
            return Response::err(
                id,
                "production_operation_busy",
                "Another Chetap production operation is using Docker Compose.",
            )
            .target(t);
        }
    };
    if req.operation == "verify" {
        let Some(image) = req.target_image_id.as_deref() else {
            return Response::err(id, "target_image_required", "An image ID is required.")
                .target(t);
        };
        if !image_id(image) {
            return Response::err(
                id,
                "invalid_image_id",
                "A full sha256 image ID is required.",
            )
            .target(t);
        }
        return match docker(c, &["image".into(), "inspect".into(), image.into()]) {
            Ok(_) => Response::ok(id, "Image exists on the production Docker host.").target(t),
            Err(_) => Response::err(
                id,
                "image_not_found",
                "Image is not available on the production Docker host.",
            )
            .target(t),
        };
    }
    let current = match inspect(c, t) {
        Ok(x) => x,
        Err(_) => {
            return Response::err(
                id,
                "preflight_failed",
                "Compose target or required dependencies are not ready.",
            )
            .target(t);
        }
    };
    if req.operation == "inspect" {
        return Response::ok(id, "Compose target passed its readiness preflight.")
            .target(t)
            .state(&current);
    }
    if req.operation != "apply" {
        return Response::err(
            id,
            "operation_not_supported",
            "Unsupported broker operation.",
        )
        .target(t);
    }
    let (Some(target), Some(expected)) = (
        req.target_image_id.as_deref(),
        req.expected_current_image_id.as_deref(),
    ) else {
        return Response::err(
            id,
            "image_ids_required",
            "Target and expected current image IDs are required.",
        )
        .target(t)
        .state(&current);
    };
    if !image_id(target) || !image_id(expected) {
        return Response::err(
            id,
            "invalid_image_id",
            "Image IDs must be full sha256 identifiers.",
        )
        .target(t)
        .state(&current);
    }
    if current.image_id != expected {
        return Response::err(
            id,
            "deployment_drift_detected",
            "The running image changed after the operation was requested.",
        )
        .target(t)
        .state(&current);
    }
    if current.image_id == target {
        return Response::ok(id, "The requested image is already running.")
            .target(t)
            .state(&current);
    }
    if apply(c, t, id, target).is_err() {
        let restore = apply(c, t, &format!("{id}-rb"), &current.image_id)
            .and_then(|_| wait_health(c, t, &current.image_id));
        return match restore {
            Ok(state) => Response::err(
                id,
                "compose_start_failed",
                "Compose start failed; the previous image was restored.",
            )
            .target(t)
            .state(&state)
            .rolled(true),
            Err(_) => Response::err(
                id,
                "rollback_failed",
                "Compose start failed and restoration could not be verified; manual recovery is required.",
            )
            .target(t)
            .rolled(false),
        };
    }
    match wait_health(c, t, target) {
        Ok(s) => Response::ok(id, "Selected service is running and healthy.")
            .target(t)
            .state(&s)
            .rolled(false),
        Err(_) => {
            let restore = apply(c, t, &format!("{id}-rb"), &current.image_id)
                .and_then(|_| wait_health(c, t, &current.image_id));
            match restore {
                Ok(s) => Response::err(id, "health_check_failed", "New image failed health checks; previous image was restored.")
                    .target(t).state(&s).rolled(true),
                Err(_) => Response::err(id, "rollback_failed", "Health check and automatic restoration both failed; manual recovery is required.")
                    .target(t).rolled(false),
            }
        }
    }
}
impl Response {
    fn rolled(mut self, value: bool) -> Self {
        self.rolled_back = Some(value);
        self
    }
}

async fn connection(mut stream: UnixStream, c: Arc<Config>, lock: Arc<Mutex<()>>) {
    let mut header = [0; 4];
    if !matches!(
        tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut header)).await,
        Ok(Ok(_))
    ) {
        return;
    }
    let n = u32::from_be_bytes(header) as usize;
    if n == 0 || n > MAX_FRAME {
        return;
    }
    let mut body = vec![0; n];
    if !matches!(
        tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut body)).await,
        Ok(Ok(_))
    ) {
        return;
    }
    let response = match serde_json::from_slice::<Request>(&body) {
        Ok(request) => tokio::task::spawn_blocking(move || handle(&c, request, &lock))
            .await
            .unwrap_or_else(|_| {
                Response::err("unknown", "executor_panicked", "Broker operation failed.")
            }),
        Err(_) => Response::err("unknown", "invalid_request", "Invalid broker request."),
    };
    if let Ok(payload) = serde_json::to_vec(&response) {
        if payload.len() <= MAX_FRAME {
            let _ = tokio::time::timeout(Duration::from_secs(5), async {
                stream
                    .write_all(&(payload.len() as u32).to_be_bytes())
                    .await?;
                stream.write_all(&payload).await
            })
            .await;
        }
    }
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config_path = std::env::var_os("OPS_DEPLOYER_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/etc/chetap-ops/deployer.toml"));
    let c = Arc::new(load(&config_path).map_err(|e| format!("Broker config rejected: {e}"))?);
    let dir = c.socket_path.parent().ok_or("Invalid socket path")?;
    fs::create_dir_all(dir)?;
    fs::create_dir_all(&c.override_directory)?;
    fs::set_permissions(&c.override_directory, fs::Permissions::from_mode(0o750))?;
    let lock_parent = c
        .production_lock_file
        .parent()
        .ok_or("Invalid production lock path")?;
    fs::create_dir_all(lock_parent)?;
    let _production_lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&c.production_lock_file)?;
    fs::set_permissions(
        &c.production_lock_file,
        fs::Permissions::from_mode(0o660),
    )?;
    if let Ok(m) = fs::symlink_metadata(&c.socket_path) {
        if !m.file_type().is_socket() {
            return Err("Refusing to replace non-socket path".into());
        }
        fs::remove_file(&c.socket_path)?;
    }
    let listener = UnixListener::bind(&c.socket_path)?;
    fs::set_permissions(&c.socket_path, fs::Permissions::from_mode(0o660))?;
    println!("Chetap Ops restricted Docker broker listening.");
    let lock = Arc::new(Mutex::new(()));
    loop {
        let (stream, _) = listener.accept().await?;
        tokio::spawn(connection(stream, c.clone(), lock.clone()));
    }
}
#[cfg(test)]
mod tests {
    use super::{ident, image_id, relative, request_id, service_name};
    use std::path::Path;
    #[test]
    fn identifiers_and_immutable_image_ids_are_strict() {
        assert!(ident("server-api-runtime"));
        assert!(!ident("../api"));
        assert!(service_name("customer-portal"));
        assert!(!service_name("api;rm"));
        assert!(image_id(&format!("sha256:{}", "a".repeat(64))));
        assert!(!image_id("sha256:abc"));
        assert!(request_id("2edc5b52-3cef-47d4-bc63-f46abf12dd22"));
    }
    #[test]
    fn persistent_compose_override_contains_real_yaml_newlines() {
        let yaml = super::compose_override_yaml(
            "api",
            "chetap-ops-release/server-api-runtime:sha256-example",
        )
        .expect("override YAML should serialize");
        assert!(yaml.starts_with("services:\\n  api:") == false);
        assert!(yaml.lines().count() == 4);
        assert!(yaml.contains("\\n") == false);
        assert!(yaml.contains("    pull_policy: never"));
    }

    #[test]
    fn compose_paths_cannot_escape_the_configured_checkout() {
        assert!(relative(Path::new("deploy/compose.production.yml")));
        assert!(!relative(Path::new("../.env")));
        assert!(!relative(Path::new("/etc/passwd")));
    }
}
