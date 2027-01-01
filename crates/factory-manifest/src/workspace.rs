use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::error::{ValidationErrors, ValidationIssue};
use crate::model::Manifest;
use crate::validation::is_safe_relative_path;

/// Verify repository-relative filesystem declarations without running any tools.
///
/// The workspace is assumed to be the exact commit checkout. Existing symlinks are
/// canonicalized and rejected if their targets leave the canonical workspace root.
pub fn validate_workspace(
    manifest: &Manifest,
    workspace_root: &Path,
) -> Result<(), ValidationErrors> {
    manifest.validate()?;
    let mut issues = Vec::new();

    let canonical_root = match fs::canonicalize(workspace_root) {
        Ok(path) if path.is_dir() => path,
        Ok(_) => {
            issues.push(ValidationIssue::new(
                "workspace.root_not_directory",
                ".",
                "workspace root must be a directory",
            ));
            return Err(ValidationErrors::new(issues));
        }
        Err(error) => {
            issues.push(ValidationIssue::new(
                "workspace.root_unavailable",
                ".",
                format!("cannot resolve workspace root: {error}"),
            ));
            return Err(ValidationErrors::new(issues));
        }
    };

    for component in &manifest.components {
        let component_path = format!("components.{}", component.key);
        let component_root = match resolve_directory(&canonical_root, &component.root) {
            Ok(path) => path,
            Err(message) => {
                issues.push(ValidationIssue::new(
                    "workspace.invalid_component_root",
                    format!("{component_path}.root"),
                    message,
                ));
                continue;
            }
        };

        for step in all_steps(component) {
            let working_directory = step
                .working_directory
                .as_deref()
                .unwrap_or(component.root.as_str());

            if let Err(message) = resolve_directory(&canonical_root, working_directory) {
                issues.push(ValidationIssue::new(
                    "workspace.invalid_working_directory",
                    format!("{component_path}.step.{}.working_directory", step.id),
                    message,
                ));
                continue;
            }

            if step.tool == crate::model::ToolKind::ContainerBuild {
                let dockerfile = input_string(&step.inputs, "dockerfile");
                let context = input_string(&step.inputs, "context");

                if let Some(dockerfile) = dockerfile {
                    if let Err(message) = resolve_file(&canonical_root, working_directory, dockerfile) {
                        issues.push(ValidationIssue::new(
                            "workspace.invalid_dockerfile",
                            format!("{component_path}.step.{}.inputs.dockerfile", step.id),
                            message,
                        ));
                    }
                }

                if let Some(context) = context {
                    if let Err(message) = resolve_directory_from(
                        &canonical_root,
                        working_directory,
                        context,
                    ) {
                        issues.push(ValidationIssue::new(
                            "workspace.invalid_build_context",
                            format!("{component_path}.step.{}.inputs.context", step.id),
                            message,
                        ));
                    }
                }
            }
        }

        let _ = component_root;
    }

    if issues.is_empty() {
        Ok(())
    } else {
        Err(ValidationErrors::new(issues))
    }
}

/// Resolve one concrete path returned by a future glob expansion.
///
/// Call this for every matched test or trigger path before granting it to an executor.
pub fn resolve_workspace_match(
    workspace_root: &Path,
    repository_relative_path: &str,
) -> Result<PathBuf, String> {
    if !is_safe_relative_path(repository_relative_path, true) {
        return Err("path is not a safe repository-relative path".to_owned());
    }

    let root = fs::canonicalize(workspace_root)
        .map_err(|error| format!("cannot resolve workspace root: {error}"))?;
    let candidate = fs::canonicalize(root.join(repository_relative_path))
        .map_err(|error| format!("cannot resolve matched path: {error}"))?;

    if !candidate.starts_with(&root) {
        return Err("resolved path escapes the workspace through a symlink".to_owned());
    }

    Ok(candidate)
}

fn resolve_directory(root: &Path, relative: &str) -> Result<PathBuf, String> {
    resolve_directory_from(root, ".", relative)
}

fn resolve_directory_from(
    root: &Path,
    working_directory: &str,
    relative: &str,
) -> Result<PathBuf, String> {
    if !is_safe_relative_path(working_directory, true)
        || !is_safe_relative_path(relative, true)
    {
        return Err("path is not a safe repository-relative path".to_owned());
    }

    let working = fs::canonicalize(root.join(working_directory))
        .map_err(|error| format!("cannot resolve working directory: {error}"))?;
    if !working.starts_with(root) || !working.is_dir() {
        return Err("working directory leaves the workspace or is not a directory".to_owned());
    }

    let target = fs::canonicalize(working.join(relative))
        .map_err(|error| format!("cannot resolve directory: {error}"))?;
    if !target.starts_with(root) || !target.is_dir() {
        return Err("directory leaves the workspace or is not a directory".to_owned());
    }

    Ok(target)
}

fn resolve_file(
    root: &Path,
    working_directory: &str,
    relative: &str,
) -> Result<PathBuf, String> {
    if !is_safe_relative_path(working_directory, true)
        || !is_safe_relative_path(relative, true)
    {
        return Err("path is not a safe repository-relative path".to_owned());
    }

    let working = fs::canonicalize(root.join(working_directory))
        .map_err(|error| format!("cannot resolve working directory: {error}"))?;
    if !working.starts_with(root) || !working.is_dir() {
        return Err("working directory leaves the workspace or is not a directory".to_owned());
    }

    let target = fs::canonicalize(working.join(relative))
        .map_err(|error| format!("cannot resolve file: {error}"))?;
    if !target.starts_with(root) || !target.is_file() {
        return Err("file leaves the workspace or is not a file".to_owned());
    }

    Ok(target)
}

fn input_string<'a>(inputs: &'a Value, name: &str) -> Option<&'a str> {
    inputs.get(name).and_then(Value::as_str)
}

fn all_steps(component: &crate::model::Component) -> Vec<&crate::model::Step> {
    let mut steps: Vec<&crate::model::Step> = component.build.iter().collect();
    for profile in [
        component.tests.quick.as_deref(),
        component.tests.full.as_deref(),
        component.tests.lint.as_deref(),
        component.tests.integration.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        steps.extend(profile.iter());
    }
    steps
}
