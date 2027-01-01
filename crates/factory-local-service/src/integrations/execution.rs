use std::{fs, io::Read, path::PathBuf};

use axum::{
    Json,
    extract::{Path as AxumPath, State},
    http::StatusCode,
};
use chetap_factory_core::ProjectRecord;
use chetap_factory_executor::{
    ExecutionPlan, ExecutionPolicy, ExecutionProfile, LocalExecutor, StepResult,
};
use chetap_factory_manifest::{MANIFEST_PATH, MAX_MANIFEST_BYTES, Manifest, validate_workspace};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    integrations::{ApiError, PendingExecutionPlan, api_error, unix_now},
};

const PLAN_LIFETIME_SECONDS: i64 = 300;
const MAX_PENDING_PLANS: usize = 10;
const MAX_PLAN_STEPS: usize = 64;
const MAX_RETURNED_OUTPUT_BYTES_PER_STREAM: usize = 32 * 1024;
const MAX_PLAN_SUMMARY_BYTES: usize = 256 * 1024;
const MAX_PLAN_SCAN_ENTRIES: usize = 25_000;
const MAX_PLAN_MATCHED_PATHS: usize = 2_048;

pub(crate) struct PendingExecutionPlan {
    pub(crate) project_id: String,
    pub(crate) workspace_root: PathBuf,
    pub(crate) manifest_digest: String,
    pub(crate) expires_at_unix: i64,
    pub(crate) plan: ExecutionPlan,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PlanRequest {
    project_id: String,
    component: String,
    profile: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct ProjectComponentSummary {
    key: String,
    name: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct ProjectSummary {
    id: String,
    name: String,
    root_path: String,
    created_at_unix: i64,
    manifest_status: &'static str,
    manifest_error: Option<&'static str>,
    components: Vec<ProjectComponentSummary>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ProjectsResponse {
    projects: Vec<ProjectSummary>,
}

#[derive(Debug, Serialize)]
pub(crate) struct PlannedStepSummary {
    id: String,
    tool: String,
    program: String,
    arguments: Vec<String>,
    working_directory: String,
    timeout_seconds: u32,
}

#[derive(Debug, Serialize)]
pub(crate) struct PlanResponse {
    plan_id: String,
    project_id: String,
    project_name: String,
    component_key: String,
    component_name: String,
    profile: &'static str,
    manifest_digest: String,
    expires_at_unix: i64,
    steps: Vec<PlannedStepSummary>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ExecuteRequest {
    confirmed: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct ExecutionStepResponse {
    id: String,
    tool: String,
    outcome: &'static str,
    exit_code: Option<i32>,
    elapsed_ms: u64,
    stdout: String,
    stderr: String,
    output_truncated: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct ExecutionResponse {
    manifest_digest: String,
    component_key: String,
    profile: &'static str,
    total_steps: usize,
    successful: bool,
    steps: Vec<ExecutionStepResponse>,
}

pub(crate) async fn projects_list(
    State(state): State<AppState>,
) -> Result<Json<ProjectsResponse>, (StatusCode, Json<ApiError>)> {
    let projects = state
        .store
        .lock()
        .await
        .list_projects()
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error"))?;

    let mut summaries = Vec::with_capacity(projects.len());
    for project in projects {
        let (manifest_status, manifest_error, components) =
            match load_project_manifest(&project) {
                Ok((_, manifest)) => (
                    "ready",
                    None,
                    manifest
                        .components
                        .iter()
                        .map(|component| ProjectComponentSummary {
                            key: component.key.clone(),
                            name: component.name.clone(),
                        })
                        .collect(),
                ),
                Err(error) => ("unavailable", Some(error), Vec::new()),
            };

        summaries.push(ProjectSummary {
            id: project.id,
            name: project.name,
            root_path: project.root_path.to_string_lossy().into_owned(),
            created_at_unix: project.created_at_unix,
            manifest_status,
            manifest_error,
            components,
        });
    }

    Ok(Json(ProjectsResponse { projects: summaries }))
}

pub(crate) async fn execution_plan_create(
    State(state): State<AppState>,
    Json(request): Json<PlanRequest>,
) -> Result<Json<PlanResponse>, (StatusCode, Json<ApiError>)> {
    if request.project_id.is_empty()
        || request.project_id.len() > 128
        || request.component.is_empty()
        || request.component.len() > 128
    {
        return Err(api_error(StatusCode::BAD_REQUEST, "invalid_plan_request"));
    }

    let profile = parse_profile(&request.profile)
        .ok_or_else(|| api_error(StatusCode::BAD_REQUEST, "invalid_execution_profile"))?;

    let project = state
        .store
        .lock()
        .await
        .list_projects()
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error"))?
        .into_iter()
        .find(|project| project.id == request.project_id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "project_not_found"))?;

    let (workspace_root, manifest) = load_project_manifest(&project)
        .map_err(|_| api_error(StatusCode::UNPROCESSABLE_ENTITY, "manifest_unavailable"))?;
    let planning_policy = ExecutionPolicy {
        max_workspace_entries_to_scan: MAX_PLAN_SCAN_ENTRIES,
        max_matched_paths: MAX_PLAN_MATCHED_PATHS,
        ..ExecutionPolicy::default()
    };
    let executor = LocalExecutor::new(planning_policy);
    let plan = executor
        .plan(&manifest, &workspace_root, &request.component, profile)
        .map_err(|_| api_error(StatusCode::UNPROCESSABLE_ENTITY, "execution_plan_invalid"))?;

    if plan.steps().is_empty() || plan.steps().len() > MAX_PLAN_STEPS {
        return Err(api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "execution_plan_step_limit",
        ));
    }

    let mut summaries = Vec::with_capacity(plan.steps().len());
    let mut summary_bytes = 0usize;
    for step in plan.steps() {
        let id = step.id().to_owned();
        let tool = format!("{:?}", step.tool());
        let program = step.program().to_owned();
        let working_directory = step
            .working_directory()
            .to_string_lossy()
            .into_owned();
        summary_bytes = summary_bytes
            .saturating_add(id.len())
            .saturating_add(tool.len())
            .saturating_add(program.len())
            .saturating_add(working_directory.len());
        let mut arguments = Vec::with_capacity(step.arguments().len());
        for argument in step.arguments() {
            let argument = argument.to_string_lossy().into_owned();
            summary_bytes = summary_bytes.saturating_add(argument.len());
            if summary_bytes > MAX_PLAN_SUMMARY_BYTES {
                return Err(api_error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "execution_plan_too_large",
                ));
            }
            arguments.push(argument);
        }
        if summary_bytes > MAX_PLAN_SUMMARY_BYTES {
            return Err(api_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "execution_plan_too_large",
            ));
        }
        summaries.push(PlannedStepSummary {
            id,
            tool,
            program,
            arguments,
            working_directory,
            timeout_seconds: step.timeout_seconds(),
        });
    }

    let now = unix_now()?;
    let expires_at_unix = now.saturating_add(PLAN_LIFETIME_SECONDS);
    let plan_id = Uuid::new_v4().to_string();

    {
        let mut pending = state.pending_execution_plans.lock().await;
        pending.retain(|_, value| value.expires_at_unix > now);
        if pending.len() >= MAX_PENDING_PLANS {
            return Err(api_error(
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_pending_execution_plans",
            ));
        }
        pending.insert(
            plan_id.clone(),
            PendingExecutionPlan {
                project_id: project.id.clone(),
                workspace_root,
                manifest_digest: plan.manifest_digest().to_owned(),
                expires_at_unix,
                plan: plan.clone(),
            },
        );
    }

    Ok(Json(PlanResponse {
        plan_id,
        project_id: project.id,
        project_name: project.name,
        component_key: plan.component_key().to_owned(),
        component_name: plan.component_name().to_owned(),
        profile: plan.profile().as_str(),
        manifest_digest: plan.manifest_digest().to_owned(),
        expires_at_unix,
        steps: summaries,
    }))
}

pub(crate) async fn execution_plan_run(
    State(state): State<AppState>,
    AxumPath(plan_id): AxumPath<String>,
    Json(request): Json<ExecuteRequest>,
) -> Result<Json<ExecutionResponse>, (StatusCode, Json<ApiError>)> {
    if !request.confirmed {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "explicit_confirmation_required",
        ));
    }

    // Only one local native run may execute at a time. The owned guard is moved
    // into the blocking worker so it remains held for the full process lifetime.
    let execution_guard = state
        .execution_lock
        .clone()
        .try_lock_owned()
        .map_err(|_| api_error(StatusCode::CONFLICT, "execution_already_running"))?;

    let pending = state
        .pending_execution_plans
        .lock()
        .await
        .remove(&plan_id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "execution_plan_not_found"))?;

    let now = unix_now()?;
    if pending.expires_at_unix <= now {
        return Err(api_error(StatusCode::GONE, "execution_plan_expired"));
    }

    let project = state
        .store
        .lock()
        .await
        .list_projects()
        .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "store_error"))?
        .into_iter()
        .find(|project| project.id == pending.project_id)
        .ok_or_else(|| api_error(StatusCode::CONFLICT, "project_registration_changed"))?;

    let (workspace_root, manifest) = load_project_manifest(&project)
        .map_err(|_| api_error(StatusCode::CONFLICT, "manifest_changed"))?;
    if workspace_root != pending.workspace_root {
        return Err(api_error(StatusCode::CONFLICT, "project_path_changed"));
    }
    let current_digest = manifest
        .canonical_digest()
        .map_err(|_| api_error(StatusCode::UNPROCESSABLE_ENTITY, "manifest_invalid"))?;
    if current_digest != pending.manifest_digest {
        return Err(api_error(StatusCode::CONFLICT, "manifest_changed"));
    }

    let policy = ExecutionPolicy {
        output_limit_bytes_per_stream: MAX_RETURNED_OUTPUT_BYTES_PER_STREAM,
        ..ExecutionPolicy::default()
    };
    let executor = LocalExecutor::new(policy);
    let plan = pending.plan;

    let report = tokio::task::spawn_blocking(move || {
        let _execution_guard = execution_guard;
        executor.execute(&plan, true)
    })
    .await
    .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "execution_worker_failed"))?
    .map_err(|_| api_error(StatusCode::INTERNAL_SERVER_ERROR, "execution_failed"))?;

    Ok(Json(ExecutionResponse {
        manifest_digest: report.manifest_digest,
        component_key: report.component_key,
        profile: report.profile.as_str(),
        total_steps: report.total_steps,
        successful: report.successful,
        steps: report.steps.into_iter().map(step_response).collect(),
    }))
}

fn step_response(step: StepResult) -> ExecutionStepResponse {
    let (stdout, stdout_cut) = bound_output(step.stdout);
    let (stderr, stderr_cut) = bound_output(step.stderr);
    ExecutionStepResponse {
        id: step.id,
        tool: format!("{:?}", step.tool),
        outcome: step.outcome.as_str(),
        exit_code: step.exit_code,
        elapsed_ms: step.elapsed_ms,
        stdout,
        stderr,
        output_truncated: step.stdout_truncated
            || step.stderr_truncated
            || stdout_cut
            || stderr_cut,
    }
}

fn bound_output(mut value: String) -> (String, bool) {
    if value.len() <= MAX_RETURNED_OUTPUT_BYTES_PER_STREAM {
        return (value, false);
    }
    let mut boundary = MAX_RETURNED_OUTPUT_BYTES_PER_STREAM;
    while !value.is_char_boundary(boundary) {
        boundary -= 1;
    }
    value.truncate(boundary);
    (value, true)
}

fn parse_profile(value: &str) -> Option<ExecutionProfile> {
    match value {
        "build" => Some(ExecutionProfile::Build),
        "quick" => Some(ExecutionProfile::Quick),
        "full" => Some(ExecutionProfile::Full),
        "lint" => Some(ExecutionProfile::Lint),
        "integration" => Some(ExecutionProfile::Integration),
        _ => None,
    }
}

fn load_project_manifest(
    project: &ProjectRecord,
) -> Result<(PathBuf, Manifest), &'static str> {
    let workspace_root = project
        .root_path
        .canonicalize()
        .map_err(|_| "project_root_unavailable")?;
    if !workspace_root.is_dir() {
        return Err("project_root_unavailable");
    }

    let manifest_path = fs::canonicalize(workspace_root.join(MANIFEST_PATH))
        .map_err(|_| "manifest_missing")?;
    if !manifest_path.starts_with(&workspace_root) || !manifest_path.is_file() {
        return Err("manifest_path_invalid");
    }

    let metadata = fs::metadata(&manifest_path).map_err(|_| "manifest_unavailable")?;
    if metadata.len() > MAX_MANIFEST_BYTES as u64 {
        return Err("manifest_too_large");
    }

    let mut source_bytes = Vec::with_capacity(MAX_MANIFEST_BYTES);
    fs::File::open(&manifest_path)
        .map_err(|_| "manifest_unreadable")?
        .take(MAX_MANIFEST_BYTES as u64 + 1)
        .read_to_end(&mut source_bytes)
        .map_err(|_| "manifest_unreadable")?;
    if source_bytes.len() > MAX_MANIFEST_BYTES {
        return Err("manifest_too_large");
    }
    let source = String::from_utf8(source_bytes).map_err(|_| "manifest_invalid")?;
    let manifest = Manifest::parse_yaml(&source).map_err(|_| "manifest_invalid")?;
    manifest.validate().map_err(|_| "manifest_invalid")?;
    validate_workspace(&manifest, &workspace_root).map_err(|_| "workspace_invalid")?;
    Ok((workspace_root, manifest))
}



#[cfg(test)]
mod tests {
    use super::{
        MAX_RETURNED_OUTPUT_BYTES_PER_STREAM, bound_output, parse_profile,
    };
    use chetap_factory_executor::ExecutionProfile;

    #[test]
    fn accepts_only_the_supported_execution_profiles() {
        assert_eq!(parse_profile("build"), Some(ExecutionProfile::Build));
        assert_eq!(parse_profile("quick"), Some(ExecutionProfile::Quick));
        assert_eq!(parse_profile("full"), Some(ExecutionProfile::Full));
        assert_eq!(parse_profile("lint"), Some(ExecutionProfile::Lint));
        assert_eq!(
            parse_profile("integration"),
            Some(ExecutionProfile::Integration)
        );
        assert_eq!(parse_profile("shell"), None);
        assert_eq!(parse_profile("Quick"), None);
    }

    #[test]
    fn response_output_is_bounded_without_splitting_utf8() {
        let input = format!(
            "{}م",
            "a".repeat(MAX_RETURNED_OUTPUT_BYTES_PER_STREAM - 1)
        );
        let (output, truncated) = bound_output(input);

        assert!(truncated);
        assert!(output.len() <= MAX_RETURNED_OUTPUT_BYTES_PER_STREAM);
        assert!(std::str::from_utf8(output.as_bytes()).is_ok());
    }

    #[test]
    fn response_output_remains_unchanged_when_within_limit() {
        let input = "local output".to_owned();
        let (output, truncated) = bound_output(input.clone());

        assert_eq!(output, input);
        assert!(!truncated);
    }
}
