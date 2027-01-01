use std::collections::BTreeSet;

use globset::Glob;
use serde_json::Value;

use crate::error::{ValidationErrors, ValidationIssue};
use crate::graph::DependencyGraph;
use crate::model::{Component, Contract, Manifest, Step, ToolKind};

pub(crate) const MAX_COMPONENTS: usize = 256;
pub(crate) const MAX_STEPS_PER_LIST: usize = 64;
pub(crate) const MAX_TIMEOUT_SECONDS: u32 = 21_600;

pub fn is_valid_identifier(value: &str) -> bool {
    if value.is_empty() || value.len() > 64 {
        return false;
    }

    let mut parts = value.split('-');
    let Some(first) = parts.next() else {
        return false;
    };

    if first.is_empty()
        || !first.as_bytes()[0].is_ascii_lowercase()
        || !first
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    {
        return false;
    }

    parts.all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    })
}

pub fn is_safe_relative_path(value: &str, allow_dot: bool) -> bool {
    if value.is_empty()
        || value.len() > 512
        || value.starts_with('/')
        || value.contains('\\')
        || value.contains(':')
    {
        return false;
    }

    if allow_dot && value == "." {
        return true;
    }

    value.split('/').all(|part| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    })
}

pub fn is_safe_glob(value: &str) -> bool {
    if value.is_empty()
        || value.len() > 512
        || value.starts_with('/')
        || value.contains('\\')
        || value.contains(':')
    {
        return false;
    }

    if value
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return false;
    }

    Glob::new(value).is_ok()
}

pub(crate) fn validate_manifest(manifest: &Manifest) -> Result<DependencyGraph, ValidationErrors> {
    let mut issues = Vec::new();

    if manifest.schema_version != 1 {
        issues.push(ValidationIssue::new(
            "manifest.unsupported_schema_version",
            "schema_version",
            "only schema_version 1 is supported",
        ));
    }

    if !is_valid_identifier(&manifest.project.key) {
        issues.push(ValidationIssue::new(
            "project.invalid_key",
            "project.key",
            "must be a lowercase kebab-case identifier",
        ));
    }
    if manifest.project.name.trim().is_empty() || manifest.project.name.len() > 120 {
        issues.push(ValidationIssue::new(
            "project.invalid_name",
            "project.name",
            "must contain 1 to 120 non-whitespace characters",
        ));
    }
    if let Some(version) = &manifest.project.version {
        if !is_semver(version) {
            issues.push(ValidationIssue::new(
                "project.invalid_version",
                "project.version",
                "must be a valid major.minor.patch version",
            ));
        }
    }

    if let Some(repository) = &manifest.repository {
        if repository
            .provider
            .as_deref()
            .is_some_and(|provider| provider != "github")
        {
            issues.push(ValidationIssue::new(
                "repository.unsupported_provider",
                "repository.provider",
                "v1 supports the github provider only",
            ));
        }
        if let Some(branch) = &repository.default_branch {
            if branch.trim().is_empty()
                || branch.len() > 255
                || branch.starts_with('/')
                || branch.contains("..")
                || branch.contains('\\')
                || branch.contains(' ')
            {
                issues.push(ValidationIssue::new(
                    "repository.invalid_default_branch",
                    "repository.default_branch",
                    "must be a non-empty Git branch hint without traversal or whitespace",
                ));
            }
        }
    }

    if manifest.components.is_empty() || manifest.components.len() > MAX_COMPONENTS {
        issues.push(ValidationIssue::new(
            "components.invalid_count",
            "components",
            format!("must contain between 1 and {MAX_COMPONENTS} components"),
        ));
    }

    let mut component_keys = BTreeSet::new();
    for (index, component) in manifest.components.iter().enumerate() {
        let path = format!("components[{index}]");
        validate_component(component, &path, &mut component_keys, &mut issues);
    }

    let known_keys: BTreeSet<&str> = manifest
        .components
        .iter()
        .map(|component| component.key.as_str())
        .collect();

    for (index, component) in manifest.components.iter().enumerate() {
        let component_path = format!("components[{index}]");
        let mut dependencies = BTreeSet::new();
        for (dependency_index, dependency) in component.depends_on.iter().enumerate() {
            let path = format!("{component_path}.depends_on[{dependency_index}]");
            if dependency == &component.key {
                issues.push(ValidationIssue::new(
                    "dependency.self_reference",
                    path.clone(),
                    "a component cannot depend on itself",
                ));
            } else if !known_keys.contains(dependency.as_str()) {
                issues.push(ValidationIssue::new(
                    "dependency.unknown_component",
                    path.clone(),
                    format!("component '{dependency}' does not exist in this Manifest"),
                ));
            }
            if !dependencies.insert(dependency) {
                issues.push(ValidationIssue::new(
                    "dependency.duplicate",
                    path,
                    format!("dependency '{dependency}' is repeated"),
                ));
            }
        }
    }

    if issues.is_empty() {
        let graph = DependencyGraph::from_manifest(manifest);
        if let Err(cyclic) = graph.topological_order() {
            issues.push(ValidationIssue::new(
                "dependency.cycle",
                "components",
                format!(
                    "dependency graph contains a cycle involving: {}",
                    cyclic.join(", ")
                ),
            ));
        } else {
            return Ok(graph);
        }
    }

    Err(ValidationErrors::new(issues))
}

fn validate_component(
    component: &Component,
    path: &str,
    component_keys: &mut BTreeSet<String>,
    issues: &mut Vec<ValidationIssue>,
) {
    if !is_valid_identifier(&component.key) {
        issues.push(ValidationIssue::new(
            "component.invalid_key",
            format!("{path}.key"),
            "must be a lowercase kebab-case identifier",
        ));
    }
    if !component_keys.insert(component.key.clone()) {
        issues.push(ValidationIssue::new(
            "component.duplicate_key",
            format!("{path}.key"),
            format!("component key '{}' is duplicated", component.key),
        ));
    }
    if component.name.trim().is_empty() || component.name.len() > 120 {
        issues.push(ValidationIssue::new(
            "component.invalid_name",
            format!("{path}.name"),
            "must contain 1 to 120 non-whitespace characters",
        ));
    }
    if !is_safe_relative_path(&component.root, true) {
        issues.push(ValidationIssue::new(
            "path.unsafe_component_root",
            format!("{path}.root"),
            "must be a repository-relative path without traversal",
        ));
    }

    validate_glob_list(
        &component.triggers,
        &format!("{path}.triggers"),
        true,
        issues,
    );
    validate_glob_list(
        &component.exclude_paths,
        &format!("{path}.exclude_paths"),
        false,
        issues,
    );

    if component.build.len() > MAX_STEPS_PER_LIST {
        issues.push(ValidationIssue::new(
            "step.too_many",
            format!("{path}.build"),
            format!("a build list may contain at most {MAX_STEPS_PER_LIST} steps"),
        ));
    }

    let profiles = [
        ("quick", component.tests.quick.as_deref()),
        ("full", component.tests.full.as_deref()),
        ("lint", component.tests.lint.as_deref()),
        ("integration", component.tests.integration.as_deref()),
    ];

    if profiles.iter().all(|(_, steps)| steps.is_none()) {
        issues.push(ValidationIssue::new(
            "tests.empty_profiles",
            format!("{path}.tests"),
            "at least one non-empty test profile must be declared",
        ));
    }

    let mut step_ids = BTreeSet::new();
    for (step_index, step) in component.build.iter().enumerate() {
        validate_step(
            step,
            &format!("{path}.build[{step_index}]"),
            &component.root,
            &mut step_ids,
            issues,
        );
    }

    for (profile_name, steps) in profiles {
        if let Some(steps) = steps {
            if steps.is_empty() || steps.len() > MAX_STEPS_PER_LIST {
                issues.push(ValidationIssue::new(
                    "tests.invalid_profile_size",
                    format!("{path}.tests.{profile_name}"),
                    format!("profile must contain between 1 and {MAX_STEPS_PER_LIST} steps"),
                ));
            }
            for (step_index, step) in steps.iter().enumerate() {
                validate_step(
                    step,
                    &format!("{path}.tests.{profile_name}[{step_index}]"),
                    &component.root,
                    &mut step_ids,
                    issues,
                );
            }
        }
    }

    if let Some(contracts) = &component.contracts {
        validate_contract_list(
            &contracts.provides,
            &format!("{path}.contracts.provides"),
            issues,
        );
        validate_contract_list(
            &contracts.consumes,
            &format!("{path}.contracts.consumes"),
            issues,
        );
    }
}

fn validate_glob_list(
    values: &[String],
    path: &str,
    required: bool,
    issues: &mut Vec<ValidationIssue>,
) {
    if required && values.is_empty() {
        issues.push(ValidationIssue::new(
            "path.empty_triggers",
            path,
            "at least one trigger pattern is required",
        ));
    }
    if values.len() > 512 {
        issues.push(ValidationIssue::new(
            "path.too_many_patterns",
            path,
            "at most 512 path patterns are allowed",
        ));
    }

    let mut seen = BTreeSet::new();
    for (index, pattern) in values.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        if !seen.insert(pattern) {
            issues.push(ValidationIssue::new(
                "path.duplicate_pattern",
                item_path.clone(),
                "path pattern is duplicated",
            ));
        }
        if !is_safe_glob(pattern) {
            issues.push(ValidationIssue::new(
                "path.invalid_glob",
                item_path,
                "must be a valid repository-relative glob without traversal",
            ));
        }
    }
}

fn validate_step(
    step: &Step,
    path: &str,
    component_root: &str,
    step_ids: &mut BTreeSet<String>,
    issues: &mut Vec<ValidationIssue>,
) {
    if !is_valid_identifier(&step.id) {
        issues.push(ValidationIssue::new(
            "step.invalid_id",
            format!("{path}.id"),
            "must be a lowercase kebab-case identifier",
        ));
    }
    if !step_ids.insert(step.id.clone()) {
        issues.push(ValidationIssue::new(
            "step.duplicate_id",
            format!("{path}.id"),
            format!("step id '{}' is duplicated within the component", step.id),
        ));
    }
    if step
        .timeout_seconds
        .is_some_and(|timeout| timeout == 0 || timeout > MAX_TIMEOUT_SECONDS)
    {
        issues.push(ValidationIssue::new(
            "step.invalid_timeout",
            format!("{path}.timeout_seconds"),
            format!("timeout must be between 1 and {MAX_TIMEOUT_SECONDS} seconds"),
        ));
    }
    if let Some(working_directory) = &step.working_directory {
        if !is_safe_relative_path(working_directory, true) {
            issues.push(ValidationIssue::new(
                "path.unsafe_working_directory",
                format!("{path}.working_directory"),
                "must be a repository-relative path without traversal",
            ));
        }
    }

    if !step.inputs.is_object() {
        issues.push(ValidationIssue::new(
            "tool.inputs_not_object",
            format!("{path}.inputs"),
            "tool inputs must be a mapping",
        ));
        return;
    }

    match step.tool {
        ToolKind::RustCargo => validate_rust_cargo(&step.inputs, path, issues),
        ToolKind::NodeNpmScript => validate_npm_script(&step.inputs, path, issues),
        ToolKind::PythonPytest => validate_python_paths(
            &step.inputs,
            path,
            issues,
            &["paths", "quiet", "fail_fast"],
            true,
        ),
        ToolKind::PythonRuff => {
            validate_python_paths(&step.inputs, path, issues, &["paths"], false)
        }
        ToolKind::ContainerBuild => {
            validate_container_build(&step.inputs, path, component_root, issues)
        }
    }
}

fn object_has_only_keys(
    value: &Value,
    allowed: &[&str],
    path: &str,
    issues: &mut Vec<ValidationIssue>,
) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    let mut valid = true;
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            valid = false;
            issues.push(ValidationIssue::new(
                "tool.unknown_input",
                format!("{path}.inputs.{key}"),
                format!("input '{key}' is not supported by this typed tool"),
            ));
        }
    }
    valid
}

fn require_string<'a>(
    value: &'a Value,
    key: &str,
    path: &str,
    issues: &mut Vec<ValidationIssue>,
) -> Option<&'a str> {
    match value.get(key).and_then(Value::as_str) {
        Some(value) if !value.trim().is_empty() => Some(value),
        _ => {
            issues.push(ValidationIssue::new(
                "tool.required_string",
                format!("{path}.inputs.{key}"),
                "a non-empty string is required",
            ));
            None
        }
    }
}

fn validate_optional_bool(value: &Value, key: &str, path: &str, issues: &mut Vec<ValidationIssue>) {
    if value.get(key).is_some_and(|item| !item.is_boolean()) {
        issues.push(ValidationIssue::new(
            "tool.invalid_boolean",
            format!("{path}.inputs.{key}"),
            "value must be a YAML boolean",
        ));
    }
}

fn validate_rust_cargo(value: &Value, path: &str, issues: &mut Vec<ValidationIssue>) {
    object_has_only_keys(
        value,
        &["subcommand", "package", "all_targets", "locked", "features"],
        path,
        issues,
    );

    let subcommand = require_string(value, "subcommand", path, issues);
    if subcommand.is_some_and(|value| !["check", "test", "clippy", "build"].contains(&value)) {
        issues.push(ValidationIssue::new(
            "tool.invalid_cargo_subcommand",
            format!("{path}.inputs.subcommand"),
            "allowed subcommands are check, test, clippy and build",
        ));
    }

    if let Some(package) = value.get("package") {
        if !package.as_str().is_some_and(|name| {
            !name.is_empty()
                && name.len() <= 128
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        }) {
            issues.push(ValidationIssue::new(
                "tool.invalid_cargo_package",
                format!("{path}.inputs.package"),
                "package must be a simple Cargo package name",
            ));
        }
    }

    validate_optional_bool(value, "all_targets", path, issues);
    validate_optional_bool(value, "locked", path, issues);

    if let Some(features) = value.get("features") {
        let Some(features) = features.as_array() else {
            issues.push(ValidationIssue::new(
                "tool.invalid_features",
                format!("{path}.inputs.features"),
                "features must be an array of strings",
            ));
            return;
        };
        if features.len() > 64 {
            issues.push(ValidationIssue::new(
                "tool.too_many_features",
                format!("{path}.inputs.features"),
                "at most 64 features are allowed",
            ));
        }
        let mut seen = BTreeSet::new();
        for (index, feature) in features.iter().enumerate() {
            let Some(feature) = feature.as_str() else {
                issues.push(ValidationIssue::new(
                    "tool.invalid_feature",
                    format!("{path}.inputs.features[{index}]"),
                    "feature must be a string",
                ));
                continue;
            };
            if feature.is_empty()
                || feature.len() > 128
                || !feature
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
            {
                issues.push(ValidationIssue::new(
                    "tool.invalid_feature",
                    format!("{path}.inputs.features[{index}]"),
                    "feature contains unsupported characters",
                ));
            }
            if !seen.insert(feature) {
                issues.push(ValidationIssue::new(
                    "tool.duplicate_feature",
                    format!("{path}.inputs.features[{index}]"),
                    "feature is duplicated",
                ));
            }
        }
    }
}

fn validate_npm_script(value: &Value, path: &str, issues: &mut Vec<ValidationIssue>) {
    object_has_only_keys(value, &["script", "package_manager"], path, issues);
    if let Some(script) = require_string(value, "script", path, issues) {
        if script.len() > 64
            || !script
                .bytes()
                .next()
                .is_some_and(|byte| byte.is_ascii_alphanumeric())
            || !script
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'_' | b'-'))
        {
            issues.push(ValidationIssue::new(
                "tool.invalid_npm_script",
                format!("{path}.inputs.script"),
                "script must be a package-script identifier, not a shell command",
            ));
        }
    }

    if let Some(manager) = value.get("package_manager") {
        if !manager
            .as_str()
            .is_some_and(|value| ["npm", "pnpm", "yarn"].contains(&value))
        {
            issues.push(ValidationIssue::new(
                "tool.invalid_package_manager",
                format!("{path}.inputs.package_manager"),
                "allowed package managers are npm, pnpm and yarn",
            ));
        }
    }
}

fn validate_python_paths(
    value: &Value,
    path: &str,
    issues: &mut Vec<ValidationIssue>,
    allowed: &[&str],
    has_flags: bool,
) {
    object_has_only_keys(value, allowed, path, issues);
    let Some(paths) = value.get("paths") else {
        issues.push(ValidationIssue::new(
            "tool.missing_paths",
            format!("{path}.inputs.paths"),
            "at least one path pattern is required",
        ));
        return;
    };
    let Some(paths) = paths.as_array() else {
        issues.push(ValidationIssue::new(
            "tool.invalid_paths",
            format!("{path}.inputs.paths"),
            "paths must be an array of repository-relative strings",
        ));
        return;
    };
    if paths.is_empty() || paths.len() > 128 {
        issues.push(ValidationIssue::new(
            "tool.invalid_paths_count",
            format!("{path}.inputs.paths"),
            "paths must contain between 1 and 128 entries",
        ));
    }
    let mut seen = BTreeSet::new();
    for (index, item) in paths.iter().enumerate() {
        let item_path = format!("{path}.inputs.paths[{index}]");
        let Some(pattern) = item.as_str() else {
            issues.push(ValidationIssue::new(
                "tool.invalid_path_pattern",
                item_path,
                "path must be a string",
            ));
            continue;
        };
        if !is_safe_glob(pattern) {
            issues.push(ValidationIssue::new(
                "tool.invalid_path_pattern",
                item_path.clone(),
                "path must be a valid repository-relative glob without traversal",
            ));
        }
        if !seen.insert(pattern) {
            issues.push(ValidationIssue::new(
                "tool.duplicate_path_pattern",
                item_path,
                "path pattern is duplicated",
            ));
        }
    }

    if has_flags {
        validate_optional_bool(value, "quiet", path, issues);
        validate_optional_bool(value, "fail_fast", path, issues);
    }
}

fn validate_container_build(
    value: &Value,
    path: &str,
    _component_root: &str,
    issues: &mut Vec<ValidationIssue>,
) {
    object_has_only_keys(value, &["dockerfile", "context", "target"], path, issues);
    for key in ["dockerfile", "context"] {
        if let Some(path_value) = require_string(value, key, path, issues) {
            if !is_safe_relative_path(path_value, true) {
                issues.push(ValidationIssue::new(
                    "path.unsafe_container_path",
                    format!("{path}.inputs.{key}"),
                    "must be a repository-relative path without traversal",
                ));
            }
        }
    }
    if let Some(target) = value.get("target") {
        if !target.as_str().is_some_and(|target| {
            !target.is_empty()
                && target.len() <= 128
                && target
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        }) {
            issues.push(ValidationIssue::new(
                "tool.invalid_container_target",
                format!("{path}.inputs.target"),
                "target must be a simple build-stage identifier",
            ));
        }
    }
}

fn validate_contract_list(contracts: &[Contract], path: &str, issues: &mut Vec<ValidationIssue>) {
    if contracts.len() > 128 {
        issues.push(ValidationIssue::new(
            "contract.too_many",
            path,
            "at most 128 contracts may be declared in each list",
        ));
    }
    let mut seen = BTreeSet::new();
    for (index, contract) in contracts.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        if !is_contract_id(&contract.id) {
            issues.push(ValidationIssue::new(
                "contract.invalid_id",
                format!("{item_path}.id"),
                "contract id must be a stable lowercase dotted or hyphenated identifier",
            ));
        }
        if !is_contract_version(&contract.version) {
            issues.push(ValidationIssue::new(
                "contract.invalid_version",
                format!("{item_path}.version"),
                "contract version must use vN, vN.M or vN.M.P",
            ));
        }
        if !seen.insert((contract.id.as_str(), contract.version.as_str())) {
            issues.push(ValidationIssue::new(
                "contract.duplicate_declaration",
                item_path,
                "the same contract id and version is repeated",
            ));
        }
    }
}

pub(crate) fn is_contract_id(value: &str) -> bool {
    if value.is_empty()
        || value.len() > 160
        || !value.as_bytes()[0].is_ascii_lowercase()
    {
        return false;
    }
    let mut previous_separator = true;
    for byte in value.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() {
            previous_separator = false;
        } else if matches!(byte, b'.' | b'-') && !previous_separator {
            previous_separator = true;
        } else {
            return false;
        }
    }
    !previous_separator
}

pub(crate) fn is_contract_version(value: &str) -> bool {
    let Some(version) = value.strip_prefix('v') else {
        return false;
    };
    let parts: Vec<&str> = version.split('.').collect();
    if !(1..=3).contains(&parts.len()) {
        return false;
    }
    parts.iter().all(|part| {
        !part.is_empty()
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && (part == &"0" || !part.starts_with('0'))
    })
}

fn is_semver(value: &str) -> bool {
    if value.is_empty() || value.len() > 64 || value.contains(' ') || value.matches('+').count() > 1
    {
        return false;
    }

    let (without_build, build) = match value.split_once('+') {
        Some((head, identifiers)) => {
            if !valid_semver_identifiers(identifiers, true) {
                return false;
            }
            (head, Some(identifiers))
        }
        None => (value, None),
    };
    let (core, prerelease) = match without_build.split_once('-') {
        Some((head, identifiers)) => {
            if !valid_semver_identifiers(identifiers, false) {
                return false;
            }
            (head, Some(identifiers))
        }
        None => (without_build, None),
    };

    let core_parts: Vec<&str> = core.split('.').collect();
    let valid_core = core_parts.len() == 3
        && core_parts.iter().all(|part| {
            !part.is_empty()
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && (*part == "0" || !part.starts_with('0'))
        });

    let _ = (prerelease, build);
    valid_core
}

fn valid_semver_identifiers(value: &str, allow_numeric_leading_zero: bool) -> bool {
    if value.is_empty() {
        return false;
    }

    value.split('.').all(|identifier| {
        !identifier.is_empty()
            && identifier
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            && (allow_numeric_leading_zero
                || !identifier.bytes().all(|byte| byte.is_ascii_digit())
                || identifier == "0"
                || !identifier.starts_with('0'))
    })
}
