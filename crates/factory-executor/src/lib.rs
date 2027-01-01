use std::{
    ffi::OsString,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use chetap_factory_manifest::{
    Manifest, Step, ToolKind, resolve_workspace_match, validate_workspace,
};
use command_group::{CommandGroup, GroupChild};
use globset::{Glob, GlobSet, GlobSetBuilder};
use serde_json::Value;
use thiserror::Error;
use walkdir::{DirEntry, WalkDir};

const DEFAULT_TIMEOUT_SECONDS: u32 = 900;
const MAX_TIMEOUT_SECONDS: u32 = 21_600;
const DEFAULT_OUTPUT_LIMIT_BYTES: usize = 512 * 1024;
const DEFAULT_SCAN_ENTRY_LIMIT: usize = 100_000;
const DEFAULT_MATCH_LIMIT: usize = 10_000;
const MAX_WALK_DEPTH: usize = 64;

const SKIPPED_DIRECTORY_NAMES: &[&str] = &[
    ".git",
    ".next",
    ".venv",
    "__pycache__",
    "dist",
    "node_modules",
    "target",
    "venv",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionProfile {
    Build,
    Quick,
    Full,
    Lint,
    Integration,
}

impl ExecutionProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Quick => "quick",
            Self::Full => "full",
            Self::Lint => "lint",
            Self::Integration => "integration",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ExecutionPolicy {
    pub max_timeout_seconds: u32,
    pub default_timeout_seconds: u32,
    pub output_limit_bytes_per_stream: usize,
    pub max_workspace_entries_to_scan: usize,
    pub max_matched_paths: usize,
}

impl Default for ExecutionPolicy {
    fn default() -> Self {
        Self {
            max_timeout_seconds: MAX_TIMEOUT_SECONDS,
            default_timeout_seconds: DEFAULT_TIMEOUT_SECONDS,
            output_limit_bytes_per_stream: DEFAULT_OUTPUT_LIMIT_BYTES,
            max_workspace_entries_to_scan: DEFAULT_SCAN_ENTRY_LIMIT,
            max_matched_paths: DEFAULT_MATCH_LIMIT,
        }
    }
}

#[derive(Debug, Error)]
pub enum ExecutorError {
    #[error("Manifest is invalid: {0}")]
    InvalidManifest(String),
    #[error("workspace validation failed: {0}")]
    InvalidWorkspace(String),
    #[error("component '{0}' does not exist in the Manifest")]
    ComponentNotFound(String),
    #[error("profile '{profile}' is not declared for component '{component}'")]
    ProfileNotFound { component: String, profile: String },
    #[error("tool '{0}' is not supported by the native executor yet")]
    UnsupportedTool(&'static str),
    #[error("tool '{tool}' is unavailable on {platform} in the native executor")]
    UnsupportedPlatform {
        tool: &'static str,
        platform: &'static str,
    },
    #[error("tool inputs are invalid for step '{step}': {message}")]
    InvalidInputs { step: String, message: String },
    #[error("path search for step '{step}' failed: {message}")]
    PathSearch { step: String, message: String },
    #[error("step '{step}' matched no existing workspace paths")]
    NoMatchedPaths { step: String },
    #[error("step '{step}' exceeded the workspace scan limit of {limit} entries")]
    WorkspaceScanLimit { step: String, limit: usize },
    #[error("execution requires explicit user approval")]
    ApprovalRequired,
    #[error("execution plan contains no steps")]
    EmptyPlan,
    #[error("could not start '{program}': {source}")]
    Spawn {
        program: String,
        #[source]
        source: io::Error,
    },
    #[error("process wait failed for step '{step}': {source}")]
    Wait {
        step: String,
        #[source]
        source: io::Error,
    },
    #[error("could not capture {stream} for step '{step}': {source}")]
    Capture {
        step: String,
        stream: &'static str,
        #[source]
        source: io::Error,
    },
    #[error("output reader thread for step '{step}' panicked")]
    CaptureThreadPanicked { step: String },
}

#[derive(Debug, Clone)]
pub struct PlannedStep {
    id: String,
    tool: ToolKind,
    program: String,
    arguments: Vec<OsString>,
    working_directory: PathBuf,
    timeout_seconds: u32,
}

impl PlannedStep {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn tool(&self) -> ToolKind {
        self.tool
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn arguments(&self) -> &[OsString] {
        &self.arguments
    }

    pub fn working_directory(&self) -> &Path {
        &self.working_directory
    }

    pub fn timeout_seconds(&self) -> u32 {
        self.timeout_seconds
    }
}

#[derive(Debug, Clone)]
pub struct ExecutionPlan {
    manifest_digest: String,
    component_key: String,
    component_name: String,
    profile: ExecutionProfile,
    steps: Vec<PlannedStep>,
}

impl ExecutionPlan {
    pub fn manifest_digest(&self) -> &str {
        &self.manifest_digest
    }

    pub fn component_key(&self) -> &str {
        &self.component_key
    }

    pub fn component_name(&self) -> &str {
        &self.component_name
    }

    pub fn profile(&self) -> ExecutionProfile {
        self.profile
    }

    pub fn steps(&self) -> &[PlannedStep] {
        &self.steps
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    Passed,
    Failed,
    TimedOut,
}

impl StepOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::TimedOut => "timed_out",
        }
    }
}

#[derive(Debug, Clone)]
pub struct StepResult {
    pub id: String,
    pub tool: ToolKind,
    pub outcome: StepOutcome,
    pub exit_code: Option<i32>,
    pub elapsed_ms: u64,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

#[derive(Debug, Clone)]
pub struct ExecutionReport {
    pub manifest_digest: String,
    pub component_key: String,
    pub profile: ExecutionProfile,
    pub total_steps: usize,
    pub steps: Vec<StepResult>,
    pub successful: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct LocalExecutor {
    policy: ExecutionPolicy,
}

impl Default for LocalExecutor {
    fn default() -> Self {
        Self::new(ExecutionPolicy::default())
    }
}

impl LocalExecutor {
    pub fn new(policy: ExecutionPolicy) -> Self {
        Self { policy }
    }

    /// Validate the Manifest and workspace, then create a shell-free command plan.
    /// Planning never starts a process.
    pub fn plan(
        &self,
        manifest: &Manifest,
        workspace_root: &Path,
        component_key: &str,
        profile: ExecutionProfile,
    ) -> Result<ExecutionPlan, ExecutorError> {
        manifest
            .validate()
            .map_err(|error| ExecutorError::InvalidManifest(error.to_string()))?;
        validate_workspace(manifest, workspace_root)
            .map_err(|error| ExecutorError::InvalidWorkspace(error.to_string()))?;

        let canonical_root = fs::canonicalize(workspace_root).map_err(|error| {
            ExecutorError::InvalidWorkspace(format!("cannot resolve workspace root: {error}"))
        })?;
        let component = manifest
            .components
            .iter()
            .find(|component| component.key == component_key)
            .ok_or_else(|| ExecutorError::ComponentNotFound(component_key.to_owned()))?;

        let steps = match profile {
            ExecutionProfile::Build => Some(component.build.as_slice()),
            ExecutionProfile::Quick => component.tests.quick.as_deref(),
            ExecutionProfile::Full => component.tests.full.as_deref(),
            ExecutionProfile::Lint => component.tests.lint.as_deref(),
            ExecutionProfile::Integration => component.tests.integration.as_deref(),
        }
        .filter(|steps| !steps.is_empty())
        .ok_or_else(|| ExecutorError::ProfileNotFound {
            component: component.key.clone(),
            profile: profile.as_str().to_owned(),
        })?;

        let manifest_digest = manifest
            .canonical_digest()
            .map_err(|error| ExecutorError::InvalidManifest(error.to_string()))?;

        let mut planned_steps = Vec::with_capacity(steps.len());
        for step in steps {
            planned_steps.push(self.plan_step(
                step,
                &component.root,
                &component.exclude_paths,
                &canonical_root,
            )?);
        }

        Ok(ExecutionPlan {
            manifest_digest,
            component_key: component.key.clone(),
            component_name: component.name.clone(),
            profile,
            steps: planned_steps,
        })
    }

    /// Run a previously reviewed plan. The caller must pass true only after
    /// obtaining explicit approval from the local user.
    pub fn execute(
        &self,
        plan: &ExecutionPlan,
        explicitly_approved: bool,
    ) -> Result<ExecutionReport, ExecutorError> {
        if !explicitly_approved {
            return Err(ExecutorError::ApprovalRequired);
        }
        if plan.steps.is_empty() {
            return Err(ExecutorError::EmptyPlan);
        }

        let mut results = Vec::with_capacity(plan.steps.len());
        for step in &plan.steps {
            let result = run_step(step, self.policy.output_limit_bytes_per_stream)?;
            let passed = result.outcome == StepOutcome::Passed;
            results.push(result);
            if !passed {
                break;
            }
        }

        let successful = results.len() == plan.steps.len()
            && results
                .iter()
                .all(|result| result.outcome == StepOutcome::Passed);
        Ok(ExecutionReport {
            manifest_digest: plan.manifest_digest.clone(),
            component_key: plan.component_key.clone(),
            profile: plan.profile,
            total_steps: plan.steps.len(),
            steps: results,
            successful,
        })
    }

    fn plan_step(
        &self,
        step: &Step,
        component_root: &str,
        exclude_paths: &[String],
        workspace_root: &Path,
    ) -> Result<PlannedStep, ExecutorError> {
        let working_directory = step.working_directory.as_deref().unwrap_or(component_root);
        let working_directory = resolve_workspace_match(workspace_root, working_directory)
            .map_err(ExecutorError::InvalidWorkspace)?;
        if !working_directory.is_dir() {
            return Err(ExecutorError::InvalidWorkspace(format!(
                "working directory for step '{}' is not a directory",
                step.id
            )));
        }

        let timeout_seconds = step
            .timeout_seconds
            .unwrap_or(self.policy.default_timeout_seconds)
            .min(self.policy.max_timeout_seconds)
            .max(1);

        let (program, arguments) = build_command(
            step,
            exclude_paths,
            workspace_root,
            self.policy.max_workspace_entries_to_scan,
            self.policy.max_matched_paths,
        )?;

        Ok(PlannedStep {
            id: step.id.clone(),
            tool: step.tool,
            program,
            arguments,
            working_directory,
            timeout_seconds,
        })
    }
}

fn build_command(
    step: &Step,
    exclude_paths: &[String],
    workspace_root: &Path,
    max_scan_entries: usize,
    max_matched_paths: usize,
) -> Result<(String, Vec<OsString>), ExecutorError> {
    let inputs = &step.inputs;
    match step.tool {
        ToolKind::RustCargo => {
            let subcommand = required_string(inputs, "subcommand", &step.id)?;
            let mut arguments = vec![OsString::from(subcommand)];

            if let Some(package) = inputs.get("package").and_then(Value::as_str) {
                arguments.push("--package".into());
                arguments.push(package.into());
            }
            if boolean_input(inputs, "all_targets") {
                arguments.push("--all-targets".into());
            }
            if boolean_input(inputs, "locked") {
                arguments.push("--locked".into());
            }
            if let Some(features) = inputs.get("features") {
                let values = features
                    .as_array()
                    .ok_or_else(|| invalid_inputs(&step.id, "features must be an array"))?
                    .iter()
                    .map(|value| {
                        value.as_str().ok_or_else(|| {
                            invalid_inputs(&step.id, "feature values must be strings")
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if !values.is_empty() {
                    arguments.push("--features".into());
                    arguments.push(values.join(",").into());
                }
            }
            Ok(("cargo".to_owned(), arguments))
        }
        ToolKind::NodeNpmScript => {
            #[cfg(windows)]
            {
                return Err(ExecutorError::UnsupportedPlatform {
                    tool: "node.npm_script",
                    platform: "Windows",
                });
            }

            #[cfg(not(windows))]
            {
                let script = required_string(inputs, "script", &step.id)?;
                let manager = inputs
                    .get("package_manager")
                    .and_then(Value::as_str)
                    .unwrap_or("npm");
                Ok((
                    manager.to_owned(),
                    vec![OsString::from("run"), OsString::from(script)],
                ))
            }
        }
        ToolKind::PythonPytest | ToolKind::PythonRuff => {
            let patterns = string_array(inputs, "paths", &step.id)?;
            let paths = expand_paths(
                workspace_root,
                &patterns,
                exclude_paths,
                max_scan_entries,
                max_matched_paths,
                &step.id,
            )?;

            let program = if cfg!(windows) { "python" } else { "python3" };
            let mut arguments = vec![OsString::from("-m")];
            if step.tool == ToolKind::PythonPytest {
                arguments.push("pytest".into());
                if boolean_input(inputs, "quiet") {
                    arguments.push("-q".into());
                }
                if boolean_input(inputs, "fail_fast") {
                    arguments.push("-x".into());
                }
            } else {
                arguments.push("ruff".into());
                arguments.push("check".into());
            }
            arguments.extend(paths.into_iter().map(|path| path.into_os_string()));
            Ok((program.to_owned(), arguments))
        }
        ToolKind::ContainerBuild => Err(ExecutorError::UnsupportedTool("container.build")),
    }
}

fn required_string<'a>(
    value: &'a Value,
    key: &str,
    step_id: &str,
) -> Result<&'a str, ExecutorError> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| invalid_inputs(step_id, &format!("'{key}' must be a non-empty string")))
}

fn string_array<'a>(
    value: &'a Value,
    key: &str,
    step_id: &str,
) -> Result<Vec<&'a str>, ExecutorError> {
    let values = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| invalid_inputs(step_id, &format!("'{key}' must be an array")))?;
    values
        .iter()
        .map(|value| {
            value
                .as_str()
                .ok_or_else(|| invalid_inputs(step_id, &format!("'{key}' must contain strings")))
        })
        .collect()
}

fn boolean_input(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn invalid_inputs(step_id: &str, message: &str) -> ExecutorError {
    ExecutorError::InvalidInputs {
        step: step_id.to_owned(),
        message: message.to_owned(),
    }
}

fn expand_paths(
    workspace_root: &Path,
    include_patterns: &[&str],
    exclude_patterns: &[String],
    max_scan_entries: usize,
    max_matched_paths: usize,
    step_id: &str,
) -> Result<Vec<PathBuf>, ExecutorError> {
    let include_set = build_glob_set(include_patterns.iter().copied(), step_id)?;
    let exclude_set = build_glob_set(exclude_patterns.iter().map(String::as_str), step_id)?;

    let walker = WalkDir::new(workspace_root)
        .follow_links(false)
        .max_depth(MAX_WALK_DEPTH)
        .into_iter()
        .filter_entry(|entry| !skip_directory(entry));

    let mut scan_count = 0usize;
    let mut matches = Vec::<(PathBuf, bool)>::new();
    for entry in walker {
        let entry = entry.map_err(|error| ExecutorError::PathSearch {
            step: step_id.to_owned(),
            message: error.to_string(),
        })?;
        if entry.depth() == 0 {
            continue;
        }
        scan_count = scan_count.saturating_add(1);
        if scan_count > max_scan_entries {
            return Err(ExecutorError::WorkspaceScanLimit {
                step: step_id.to_owned(),
                limit: max_scan_entries,
            });
        }

        let relative =
            entry
                .path()
                .strip_prefix(workspace_root)
                .map_err(|_| ExecutorError::PathSearch {
                    step: step_id.to_owned(),
                    message: "matched path is not under the workspace root".to_owned(),
                })?;
        let relative = relative.to_string_lossy().replace('\\', "/");
        if !include_set.is_match(&relative) || exclude_set.is_match(&relative) {
            continue;
        }

        let resolved = resolve_workspace_match(workspace_root, &relative).map_err(|message| {
            ExecutorError::PathSearch {
                step: step_id.to_owned(),
                message,
            }
        })?;
        let metadata = fs::metadata(&resolved).map_err(|error| ExecutorError::PathSearch {
            step: step_id.to_owned(),
            message: error.to_string(),
        })?;
        if metadata.is_file() || metadata.is_dir() {
            matches.push((resolved, metadata.is_dir()));
            if matches.len() > max_matched_paths {
                return Err(ExecutorError::PathSearch {
                    step: step_id.to_owned(),
                    message: format!("more than {max_matched_paths} paths matched"),
                });
            }
        }
    }

    matches.sort_by(|left, right| {
        left.0
            .components()
            .count()
            .cmp(&right.0.components().count())
            .then_with(|| left.0.cmp(&right.0))
    });

    let mut selected = Vec::<(PathBuf, bool)>::new();
    for (candidate, is_directory) in matches {
        if selected.iter().any(|(parent, parent_is_directory)| {
            *parent_is_directory && candidate != *parent && candidate.starts_with(parent)
        }) {
            continue;
        }
        if !selected.iter().any(|(existing, _)| existing == &candidate) {
            selected.push((candidate, is_directory));
        }
    }

    if selected.is_empty() {
        return Err(ExecutorError::NoMatchedPaths {
            step: step_id.to_owned(),
        });
    }

    Ok(selected.into_iter().map(|(path, _)| path).collect())
}

fn build_glob_set<'a>(
    patterns: impl IntoIterator<Item = &'a str>,
    step_id: &str,
) -> Result<GlobSet, ExecutorError> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        let glob = Glob::new(pattern).map_err(|error| ExecutorError::PathSearch {
            step: step_id.to_owned(),
            message: error.to_string(),
        })?;
        builder.add(glob);
    }
    builder.build().map_err(|error| ExecutorError::PathSearch {
        step: step_id.to_owned(),
        message: error.to_string(),
    })
}

fn skip_directory(entry: &DirEntry) -> bool {
    entry.depth() > 0
        && entry.file_type().is_dir()
        && entry
            .file_name()
            .to_str()
            .is_some_and(|name| SKIPPED_DIRECTORY_NAMES.contains(&name))
}

struct CapturedStream {
    bytes: Vec<u8>,
    truncated: bool,
}

fn capture_stream(mut reader: impl Read, limit: usize) -> io::Result<CapturedStream> {
    let mut bytes = Vec::with_capacity(limit.min(16 * 1024));
    let mut buffer = [0u8; 8192];
    let mut truncated = false;

    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                let remaining = limit.saturating_sub(bytes.len());
                let captured = read.min(remaining);
                bytes.extend_from_slice(&buffer[..captured]);
                truncated |= captured < read;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }

    Ok(CapturedStream { bytes, truncated })
}

fn join_capture(
    handle: JoinHandle<io::Result<CapturedStream>>,
    step_id: &str,
    stream: &'static str,
) -> Result<CapturedStream, ExecutorError> {
    handle
        .join()
        .map_err(|_| ExecutorError::CaptureThreadPanicked {
            step: step_id.to_owned(),
        })?
        .map_err(|source| ExecutorError::Capture {
            step: step_id.to_owned(),
            stream,
            source,
        })
}

struct ProcessGroupGuard {
    child: GroupChild,
    armed: bool,
}

impl ProcessGroupGuard {
    fn new(child: GroupChild) -> Self {
        Self { child, armed: true }
    }

    fn terminate(&mut self) {
        if self.armed {
            // GroupChild::kill terminates the entire process group/job object.
            // A second kill after an already-exited group is harmless.
            let _ = self.child.kill();
            self.armed = false;
        }
    }
}

impl std::ops::Deref for ProcessGroupGuard {
    type Target = GroupChild;

    fn deref(&self) -> &Self::Target {
        &self.child
    }
}

impl std::ops::DerefMut for ProcessGroupGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.child
    }
}

impl Drop for ProcessGroupGuard {
    fn drop(&mut self) {
        self.terminate();
    }
}

fn run_step(step: &PlannedStep, output_limit_bytes: usize) -> Result<StepResult, ExecutorError> {
    let start = Instant::now();
    let mut command = Command::new(&step.program);
    command
        .args(&step.arguments)
        .current_dir(&step.working_directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_safe_environment(&mut command);

    let mut child =
        ProcessGroupGuard::new(
            command
                .group()
                .spawn()
                .map_err(|source| ExecutorError::Spawn {
                    program: step.program.clone(),
                    source,
                })?,
        );

    let stdout = child
        .inner()
        .stdout
        .take()
        .ok_or_else(|| invalid_inputs(&step.id, "stdout pipe was unavailable"))?;
    let stderr = child
        .inner()
        .stderr
        .take()
        .ok_or_else(|| invalid_inputs(&step.id, "stderr pipe was unavailable"))?;

    let stdout_reader = thread::spawn(move || capture_stream(stdout, output_limit_bytes));
    let stderr_reader = thread::spawn(move || capture_stream(stderr, output_limit_bytes));

    let timeout = Duration::from_secs(u64::from(step.timeout_seconds));
    let mut timed_out = false;
    let status = loop {
        // Poll only the command leader here. GroupChild::try_wait waits for
        // every descendant, which would let orphaned background work continue.
        match child.inner().try_wait() {
            Ok(Some(status)) => {
                // A tool must not leave background processes running after it exits.
                child.terminate();
                break child.wait().unwrap_or(status);
            }
            Ok(None) if start.elapsed() >= timeout => {
                timed_out = true;
                child.terminate();
                break child.wait().map_err(|source| ExecutorError::Wait {
                    step: step.id.clone(),
                    source,
                })?;
            }
            Ok(None) => thread::sleep(Duration::from_millis(25)),
            Err(source) => {
                child.terminate();
                let _ = child.wait();
                let _ = join_capture(stdout_reader, &step.id, "stdout");
                let _ = join_capture(stderr_reader, &step.id, "stderr");
                return Err(ExecutorError::Wait {
                    step: step.id.clone(),
                    source,
                });
            }
        }
    };

    let stdout = join_capture(stdout_reader, &step.id, "stdout")?;
    let stderr = join_capture(stderr_reader, &step.id, "stderr")?;
    let elapsed_ms = start.elapsed().as_millis().min(u64::MAX as u128) as u64;
    let outcome = if timed_out {
        StepOutcome::TimedOut
    } else if status.success() {
        StepOutcome::Passed
    } else {
        StepOutcome::Failed
    };

    Ok(StepResult {
        id: step.id.clone(),
        tool: step.tool,
        outcome,
        exit_code: status.code(),
        elapsed_ms,
        stdout: String::from_utf8_lossy(&stdout.bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr.bytes).into_owned(),
        stdout_truncated: stdout.truncated,
        stderr_truncated: stderr.truncated,
    })
}

fn apply_safe_environment(command: &mut Command) {
    const ALLOWED_ENVIRONMENT: &[&str] = &[
        "CARGO_HOME",
        "CARGO_TARGET_DIR",
        "COREPACK_HOME",
        "HOME",
        "HOMEDRIVE",
        "HOMEPATH",
        "LANG",
        "LC_ALL",
        "NPM_CONFIG_CACHE",
        "PATH",
        "PATHEXT",
        "PNPM_HOME",
        "RUSTUP_HOME",
        "RUSTUP_TOOLCHAIN",
        "SystemRoot",
        "TEMP",
        "TMP",
        "TMPDIR",
        "USERPROFILE",
        "VIRTUAL_ENV",
        "WINDIR",
        "YARN_CACHE_FOLDER",
        "ComSpec",
    ];

    command.env_clear();
    for name in ALLOWED_ENVIRONMENT {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .env("CI", "1")
        .env("NO_COLOR", "1")
        .env("CARGO_TERM_COLOR", "never");
}

#[cfg(test)]
mod tests {
    use super::{
        ExecutionPlan, ExecutionProfile, ExecutorError, LocalExecutor, PlannedStep,
        ProcessGroupGuard, StepOutcome, expand_paths, run_step,
    };
    use chetap_factory_manifest::Manifest;
    use command_group::CommandGroup;
    use std::{
        ffi::OsString,
        fs,
        path::PathBuf,
        process::{Command, Stdio},
        time::Duration,
    };

    const SIMPLE_MANIFEST: &str = r#"
schema_version: 1
project:
  key: sample-project
  name: Sample Project
components:
  - key: api
    name: API
    type: service
    root: .
    triggers:
      - src/**
    depends_on: []
    tests:
      quick:
        - id: api-quick
          tool: rust.cargo
          inputs:
            subcommand: test
            package: api
            locked: true
"#;

    #[test]
    fn plans_cargo_as_direct_arguments_without_shell_interpolation() {
        let temp = tempfile::tempdir().expect("temporary directory");
        fs::create_dir_all(temp.path().join("src")).expect("source directory");
        let manifest = Manifest::parse_yaml(SIMPLE_MANIFEST).expect("valid Manifest");
        let plan = LocalExecutor::default()
            .plan(&manifest, temp.path(), "api", ExecutionProfile::Quick)
            .expect("execution plan");

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(plan.steps[0].program, "cargo");
        assert_eq!(
            plan.steps[0]
                .arguments
                .iter()
                .map(|argument| argument.to_string_lossy().to_string())
                .collect::<Vec<_>>(),
            vec!["test", "--package", "api", "--locked"]
        );
    }

    #[test]
    fn execute_rejects_plans_without_explicit_approval() {
        let plan = ExecutionPlan {
            manifest_digest: "sha256:test".to_owned(),
            component_key: "api".to_owned(),
            component_name: "API".to_owned(),
            profile: ExecutionProfile::Quick,
            steps: vec![PlannedStep {
                id: "must-not-run".to_owned(),
                tool: chetap_factory_manifest::ToolKind::RustCargo,
                program: "definitely-not-started".to_owned(),
                arguments: Vec::new(),
                working_directory: PathBuf::from("."),
                timeout_seconds: 1,
            }],
        };

        let result = LocalExecutor::default().execute(&plan, false);
        assert!(matches!(result, Err(ExecutorError::ApprovalRequired)));
    }

    #[test]
    fn planning_rejects_container_build_until_an_optional_backend_exists() {
        let temp = tempfile::tempdir().expect("temporary directory");
        fs::create_dir_all(temp.path().join("src")).expect("source directory");
        let manifest = Manifest::parse_yaml(
            r#"
schema_version: 1
project:
  key: sample-project
  name: Sample Project
components:
  - key: api
    name: API
    type: service
    root: .
    triggers: [src/**]
    depends_on: []
    build:
      - id: image
        tool: container.build
        inputs:
          dockerfile: Dockerfile
          context: .
    tests:
      quick:
        - id: api-quick
          tool: rust.cargo
          inputs:
            subcommand: test
"#,
        )
        .expect("valid Manifest");
        fs::write(temp.path().join("Dockerfile"), "FROM scratch\n").expect("Dockerfile");

        let result =
            LocalExecutor::default().plan(&manifest, temp.path(), "api", ExecutionProfile::Build);
        assert!(matches!(
            result,
            Err(ExecutorError::UnsupportedTool("container.build"))
        ));
    }

    #[test]
    fn path_expansion_rejects_symlink_escape() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let workspace = tempfile::tempdir().expect("workspace");
            let outside = tempfile::tempdir().expect("outside workspace");
            fs::create_dir_all(workspace.path().join("tests")).expect("tests directory");
            fs::write(
                outside.path().join("secret.py"),
                "print('not in workspace')",
            )
            .expect("file");
            symlink(
                outside.path().join("secret.py"),
                workspace.path().join("tests/linked.py"),
            )
            .expect("symlink");

            let result = expand_paths(workspace.path(), &["tests/**"], &[], 100, 100, "unit-test");
            assert!(matches!(result, Err(ExecutorError::PathSearch { .. })));
        }
    }

    #[cfg(unix)]
    #[test]
    fn captures_bounded_stdout_and_stderr() {
        let temp = tempfile::tempdir().expect("working directory");
        let step = PlannedStep {
            id: "capture".to_owned(),
            tool: chetap_factory_manifest::ToolKind::RustCargo,
            program: "sh".to_owned(),
            arguments: vec![
                OsString::from("-c"),
                OsString::from("printf '0123456789'; printf 'error' >&2"),
            ],
            working_directory: PathBuf::from(temp.path()),
            timeout_seconds: 5,
        };

        let result = run_step(&step, 4).expect("run shell fixture");
        assert_eq!(result.outcome, StepOutcome::Passed);
        assert_eq!(result.stdout, "0123");
        assert_eq!(result.stderr, "erro");
        assert!(result.stdout_truncated);
        assert!(result.stderr_truncated);
    }

    #[cfg(unix)]
    #[test]
    fn stops_background_descendants_after_the_tool_leader_exits() {
        let temp = tempfile::tempdir().expect("working directory");
        let marker = temp.path().join("descendant-finished.txt");
        let step = PlannedStep {
            id: "orphan-cleanup".to_owned(),
            tool: chetap_factory_manifest::ToolKind::RustCargo,
            program: "sh".to_owned(),
            arguments: vec![
                OsString::from("-c"),
                OsString::from("(sleep 1; touch \"$1\") & exit 0"),
                OsString::from("executor-test"),
                marker.as_os_str().to_owned(),
            ],
            working_directory: PathBuf::from(temp.path()),
            timeout_seconds: 5,
        };

        let result = run_step(&step, 1024).expect("leader exits successfully");
        assert_eq!(result.outcome, StepOutcome::Passed);
        std::thread::sleep(Duration::from_millis(1_100));
        assert!(
            !marker.exists(),
            "a background descendant outlived its process group"
        );
    }

    #[cfg(unix)]
    #[test]
    fn process_group_guard_kills_descendants_when_dropped() {
        let temp = tempfile::tempdir().expect("working directory");
        let marker = temp.path().join("must-not-exist.txt");
        let mut command = Command::new("sh");
        command
            .args([
                OsString::from("-c"),
                OsString::from("(sleep 1; touch \"$1\") & sleep 30"),
                OsString::from("executor-test"),
                marker.as_os_str().to_owned(),
            ])
            .current_dir(temp.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let guard = ProcessGroupGuard::new(command.group().spawn().expect("start grouped process"));
        std::thread::sleep(Duration::from_millis(100));
        drop(guard);

        std::thread::sleep(Duration::from_millis(1_100));
        assert!(
            !marker.exists(),
            "dropping the process guard left a descendant running"
        );
    }

    #[cfg(unix)]
    #[test]
    fn timeout_terminates_the_process_group() {
        let temp = tempfile::tempdir().expect("working directory");
        let step = PlannedStep {
            id: "timeout".to_owned(),
            tool: chetap_factory_manifest::ToolKind::RustCargo,
            program: "sh".to_owned(),
            arguments: vec![OsString::from("-c"), OsString::from("sleep 15")],
            working_directory: PathBuf::from(temp.path()),
            timeout_seconds: 1,
        };

        let started = std::time::Instant::now();
        let result = run_step(&step, 1024).expect("timed process");
        assert_eq!(result.outcome, StepOutcome::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
