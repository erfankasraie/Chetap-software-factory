use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MANIFEST_JSON: &str = include_str!("../../../manifests/chetap-print.components.json");

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentManifest {
    pub schema_version: u32,
    pub manifest_version: String,
    pub product_key: String,
    pub description: String,
    pub repositories: Vec<RepositorySpec>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RepositorySpec {
    pub repository_id: String,
    pub full_name: String,
    pub default_branch: String,
    pub components: Vec<ComponentSpec>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentSpec {
    pub key: String,
    pub name: String,
    pub description: String,
    pub root_path: String,
    pub kind: String,
    pub operational_status: String,
    pub trigger_paths: Vec<String>,
    #[serde(default)]
    pub exclude_paths: Vec<String>,
    #[serde(default)]
    pub delivery: Option<DeliverySpec>,
    pub depends_on: Vec<String>,
    pub build: Vec<CommandSpec>,
    pub profiles: HashMap<String, Vec<CommandSpec>>,
    pub manual_gates: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeliverySpec {
    pub release_unit: String,
    pub artifact_key: String,
    pub strategy: String,
    pub compose_files: Vec<String>,
    pub services: Vec<String>,
    #[serde(default)]
    pub compose_profiles: Vec<String>,
    pub release_paths: Vec<String>,
    pub rollback_mode: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CommandSpec {
    pub cwd: String,
    pub argv: Vec<String>,
    pub timeout_seconds: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImpactComponent {
    pub key: String,
    pub name: String,
    pub repository: String,
    pub kind: String,
    pub operational_status: String,
    pub recommended_profile: String,
    pub manual: bool,
    pub manual_gates: Vec<String>,
    pub delivery: Option<DeliverySpec>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImpactReleaseUnit {
    pub release_unit: String,
    pub artifact_key: String,
    pub strategy: String,
    pub compose_files: Vec<String>,
    pub services: Vec<String>,
    pub compose_profiles: Vec<String>,
    pub rollback_mode: String,
    pub changed_components: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImpactPlan {
    pub repository: String,
    pub changed_paths: Vec<String>,
    pub matched_components: Vec<String>,
    pub unmatched_paths: Vec<String>,
    pub conservative_fallback_paths: Vec<String>,
    pub requires_full_validation: bool,
    pub recommended_profile: String,
    pub affected_components: Vec<ImpactComponent>,
    pub required_components: Vec<ImpactComponent>,
    pub release_units: Vec<ImpactReleaseUnit>,
    pub manual_gates: Vec<String>,
}

pub fn builtin_manifest() -> Result<ComponentManifest, String> {
    let manifest = serde_json::from_str::<ComponentManifest>(MANIFEST_JSON).map_err(|_| {
        "The built-in component manifest is invalid JSON or has an unsupported field.".to_owned()
    })?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

pub fn builtin_manifest_digest() -> String {
    format!("{:x}", Sha256::digest(MANIFEST_JSON.as_bytes()))
}

fn valid_repository_full_name(value: &str) -> bool {
    let Some((owner, name)) = value.split_once('/') else {
        return false;
    };
    if owner.is_empty() || name.is_empty() || name.contains('/') {
        return false;
    }

    fn valid_segment(segment: &str, allow_dots: bool) -> bool {
        !segment.is_empty()
            && segment.len() <= 100
            && !segment.starts_with('-')
            && !segment.ends_with('-')
            && !segment.starts_with('.')
            && !segment.ends_with('.')
            && !segment.contains("..")
            && segment.bytes().all(|byte| {
                byte.is_ascii_alphanumeric()
                    || byte == b'-'
                    || byte == b'_'
                    || (allow_dots && byte == b'.')
            })
    }

    valid_segment(owner, false) && valid_segment(name, true)
}

pub fn validate_manifest(manifest: &ComponentManifest) -> Result<(), String> {
    if manifest.schema_version != 2 {
        return Err("Unsupported component manifest schema version.".to_owned());
    }
    if !valid_key(&manifest.product_key)
        || manifest.manifest_version.trim().is_empty()
        || manifest.manifest_version.len() > 64
        || manifest.description.len() > 2_000
    {
        return Err("Component manifest metadata is invalid.".to_owned());
    }
    if manifest.repositories.is_empty() || manifest.repositories.len() > 20 {
        return Err("Component manifest must contain between 1 and 20 repositories.".to_owned());
    }

    let mut repository_ids = HashSet::new();
    let mut repository_names = HashSet::new();
    let mut components: HashMap<String, &ComponentSpec> = HashMap::new();
    let mut total_command_definitions = 0usize;

    for repository in &manifest.repositories {
        let id = repository
            .repository_id
            .parse::<u64>()
            .map_err(|_| "GitHub repository ID must be a positive numeric string.".to_owned())?;
        if id == 0
            || repository.full_name.len() > 255
            || !valid_repository_full_name(&repository.full_name)
            || repository.default_branch.is_empty()
            || repository.default_branch.len() > 128
            || repository.default_branch.chars().any(char::is_control)
            || !repository_ids.insert(repository.repository_id.clone())
            || !repository_names.insert(repository.full_name.to_ascii_lowercase())
            || repository.components.is_empty()
            || repository.components.len() > 100
        {
            return Err(
                "Repository identity or component list is invalid or duplicated.".to_owned(),
            );
        }

        for component in &repository.components {
            total_command_definitions = total_command_definitions
                .saturating_add(component.build.len())
                .saturating_add(component.profiles.values().map(Vec::len).sum::<usize>());
            if total_command_definitions > 5_000 {
                return Err(
                    "Component manifest exceeds the 5,000 command-definition safety limit."
                        .to_owned(),
                );
            }
            if components.len() >= 200 {
                return Err("Component manifest exceeds the 200-component safety limit.".to_owned());
            }
            if !valid_key(&component.key)
                || component.name.trim().is_empty()
                || component.name.len() > 120
                || component.description.len() > 2_000
                || !safe_relative_path(&component.root_path)
                || component.kind.trim().is_empty()
                || component.operational_status.trim().is_empty()
                || component.trigger_paths.is_empty()
                || component.trigger_paths.len() > 200
                || component
                    .trigger_paths
                    .iter()
                    .any(|pattern| !valid_trigger_pattern(pattern))
                || component.exclude_paths.len() > 200
                || component
                    .exclude_paths
                    .iter()
                    .any(|pattern| !valid_trigger_pattern(pattern))
                || component
                    .delivery
                    .as_ref()
                    .is_some_and(|delivery| !valid_delivery(delivery))
                || component.depends_on.len() > 30
                || component.build.len() > 20
                || component.profiles.len() > 8
                || component.manual_gates.len() > 20
                || component
                    .manual_gates
                    .iter()
                    .any(|gate| gate.trim().is_empty() || gate.len() > 500)
                || components
                    .insert(component.key.clone(), component)
                    .is_some()
            {
                return Err(format!(
                    "Component '{}' has invalid metadata or a duplicate key.",
                    component.key
                ));
            }

            let manual = component.kind == "manual_acceptance";
            if manual {
                if !component.build.is_empty()
                    || !component.profiles.is_empty()
                    || component.manual_gates.is_empty()
                {
                    return Err(format!(
                        "Manual component '{}' must have manual gates and no executable commands.",
                        component.key
                    ));
                }
            } else if component.profiles.is_empty() {
                return Err(format!(
                    "Automated component '{}' must define at least one test profile.",
                    component.key
                ));
            }

            for (profile, commands) in &component.profiles {
                if !matches!(
                    profile.as_str(),
                    "quick" | "full" | "lint" | "integration" | "release"
                ) || commands.is_empty()
                    || commands.len() > 30
                {
                    return Err(format!(
                        "Component '{}' has an unsupported or empty profile.",
                        component.key
                    ));
                }
                for command in commands {
                    validate_command(&component.key, command)?;
                }
            }
            for command in &component.build {
                validate_command(&component.key, command)?;
            }
        }
    }

    let mut release_targets: HashMap<String, DeliverySpec> = HashMap::new();
    for component in components.values() {
        if let Some(delivery) = &component.delivery {
            if let Some(previous) = release_targets.get(&delivery.release_unit) {
                if !same_release_target(previous, delivery) {
                    return Err(format!(
                        "Release unit '{}' has inconsistent runtime target metadata.",
                        delivery.release_unit
                    ));
                }
            } else {
                release_targets.insert(delivery.release_unit.clone(), delivery.clone());
            }
        }
    }

    let mut graph: HashMap<String, Vec<String>> = HashMap::new();
    for component in components.values() {
        let mut unique_dependencies = HashSet::new();
        for dependency in &component.depends_on {
            if !components.contains_key(dependency)
                || dependency == &component.key
                || !unique_dependencies.insert(dependency)
            {
                return Err(format!(
                    "Component '{}' references an unknown, duplicate or self dependency.",
                    component.key
                ));
            }
        }
        graph.insert(component.key.clone(), component.depends_on.clone());
    }

    topological_order(&graph)?;
    Ok(())
}

fn valid_delivery(delivery: &DeliverySpec) -> bool {
    let unique_paths = |paths: &[String], max: usize, allow_empty: bool| {
        (allow_empty || !paths.is_empty())
            && paths.len() <= max
            && paths.iter().all(|path| valid_trigger_pattern(path))
            && paths.iter().collect::<HashSet<_>>().len() == paths.len()
    };
    let unique_keys = |values: &[String], max: usize, allow_empty: bool| {
        (allow_empty || !values.is_empty())
            && values.len() <= max
            && values.iter().all(|value| valid_key(value))
            && values.iter().collect::<HashSet<_>>().len() == values.len()
    };
    valid_key(&delivery.release_unit)
        && valid_key(&delivery.artifact_key)
        && delivery.strategy == "compose_service"
        && delivery.rollback_mode == "image_digest"
        && unique_paths(&delivery.compose_files, 8, false)
        && delivery
            .compose_files
            .iter()
            .all(|path| path.ends_with(".yml") || path.ends_with(".yaml"))
        && unique_keys(&delivery.services, 8, false)
        && unique_keys(&delivery.compose_profiles, 8, true)
        && unique_paths(&delivery.release_paths, 200, false)
}

fn same_release_target(left: &DeliverySpec, right: &DeliverySpec) -> bool {
    left.release_unit == right.release_unit
        && left.artifact_key == right.artifact_key
        && left.strategy == right.strategy
        && left.compose_files == right.compose_files
        && left.services == right.services
        && left.compose_profiles == right.compose_profiles
        && left.rollback_mode == right.rollback_mode
}

fn validate_command(component_key: &str, command: &CommandSpec) -> Result<(), String> {
    if !safe_relative_path(&command.cwd)
        || command.argv.is_empty()
        || command.argv.len() > 32
        || !(10..=7_200).contains(&command.timeout_seconds)
        || command.argv.iter().any(|argument| {
            argument.is_empty()
                || argument.len() > 1_024
                || argument.chars().any(char::is_control)
                || matches!(argument.as_str(), "-c" | "-e" | "--command")
                || argument.contains("/var/run/docker.sock")
                || argument.contains("--privileged")
        })
    {
        return Err(format!(
            "Component '{}' contains an unsafe command definition.",
            component_key
        ));
    }

    let argv = command.argv.iter().map(String::as_str).collect::<Vec<_>>();
    let allowed = match argv.as_slice() {
        [
            "docker",
            "build",
            "--file",
            dockerfile,
            "--tag",
            image_tag,
            context,
        ] => {
            let tag_name = image_tag.strip_suffix(":ci").unwrap_or_default();
            safe_relative_path(dockerfile)
                && safe_relative_path(context)
                && !tag_name.is_empty()
                && image_tag.len() <= 160
                && tag_name.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(byte, b'-' | b'_' | b'.' | b'/')
                })
        }
        ["cargo", "build", "--locked", "--all-targets"]
        | ["cargo", "test", "--locked", "--all-targets"]
        | ["cargo", "test", "--locked", "--workspace"]
        | [
            "cargo",
            "clippy",
            "--locked",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ]
        | [
            "cargo",
            "clippy",
            "--locked",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ] => true,
        ["cargo", operation, "--locked", "-p", package] => {
            matches!(*operation, "build" | "test") && valid_package_name(package)
        }
        ["npm", "ci", "--no-audit", "--no-fund"]
        | ["npm", "run", "admin:build"]
        | ["npm", "run", "typecheck"]
        | ["npm", "run", "build"] => true,
        ["python3", "-m", "pytest", rest @ ..] => valid_pytest_arguments(rest),
        ["ruff", "check", "app", "tests"] => true,
        ["node", "--test"] => true,
        ["bash", "scripts/run-local-tests.sh"] | ["bash", "deploy/run-predeploy-tests.sh"] => true,
        _ => false,
    };

    if !allowed {
        return Err(format!(
            "Component '{}' uses a command outside the reviewed command grammar.",
            component_key
        ));
    }
    Ok(())
}

fn valid_package_name(value: &str) -> bool {
    matches!(value, "chetap-client-protocol" | "chetap-client-store")
}

fn valid_pytest_arguments(arguments: &[&str]) -> bool {
    let mut has_test_target = false;
    for argument in arguments {
        if matches!(*argument, "-q" | "-ra") {
            continue;
        }
        if !safe_relative_path(argument)
            || !(*argument == "tests"
                || *argument == "release-builder/tests"
                || *argument == "release-signer/tests"
                || argument.starts_with("tests/")
                || argument.starts_with("release-builder/tests/")
                || argument.starts_with("release-signer/tests/"))
        {
            return false;
        }
        has_test_target = true;
    }
    has_test_target
}

fn valid_key(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !value.starts_with('-')
        && !value.ends_with('-')
}

fn safe_relative_path(value: &str) -> bool {
    if value == "." {
        return true;
    }
    if value.is_empty()
        || value.starts_with('/')
        || value.contains('\\')
        || value.chars().any(char::is_control)
    {
        return false;
    }
    value
        .trim_end_matches('/')
        .split('/')
        .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn valid_trigger_pattern(pattern: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix("/**") {
        return safe_relative_path(prefix);
    }
    safe_relative_path(pattern)
}

fn path_matches(pattern: &str, path: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix("**") {
        return path.starts_with(prefix);
    }
    if pattern.ends_with('/') {
        return path.starts_with(pattern);
    }
    path == pattern
}

fn topological_order(graph: &HashMap<String, Vec<String>>) -> Result<Vec<String>, String> {
    fn visit(
        key: &str,
        graph: &HashMap<String, Vec<String>>,
        states: &mut HashMap<String, u8>,
        output: &mut Vec<String>,
    ) -> Result<(), String> {
        match states.get(key).copied().unwrap_or(0) {
            1 => return Err(format!("Component dependency cycle detected at '{key}'.")),
            2 => return Ok(()),
            _ => {}
        }

        states.insert(key.to_owned(), 1);
        for dependency in graph.get(key).into_iter().flatten() {
            visit(dependency, graph, states, output)?;
        }
        states.insert(key.to_owned(), 2);
        output.push(key.to_owned());
        Ok(())
    }

    let mut keys = graph.keys().cloned().collect::<Vec<_>>();
    keys.sort();
    let mut states = HashMap::new();
    let mut output = Vec::with_capacity(keys.len());
    for key in keys {
        visit(&key, graph, &mut states, &mut output)?;
    }
    Ok(output)
}

pub fn calculate_impact(
    manifest: &ComponentManifest,
    repository_full_name: &str,
    changed_paths: &[String],
) -> Result<ImpactPlan, String> {
    if changed_paths.is_empty() || changed_paths.len() > 500 {
        return Err("Impact analysis requires between 1 and 500 changed paths.".to_owned());
    }
    for path in changed_paths {
        if !safe_relative_path(path) || path == "." {
            return Err(
                "A changed path is absolute, empty or contains an unsafe path segment.".to_owned(),
            );
        }
    }

    let repository = manifest
        .repositories
        .iter()
        .find(|repository| {
            repository
                .full_name
                .eq_ignore_ascii_case(repository_full_name)
        })
        .ok_or_else(|| "Repository is not registered in the component catalog.".to_owned())?;

    let mut direct = HashSet::new();
    let mut unmatched_paths = Vec::new();
    let mut conservative_fallback_paths = Vec::new();
    for path in changed_paths {
        let mut matched = false;
        for component in &repository.components {
            for pattern in &component.trigger_paths {
                if path_matches(pattern, path)
                    && !component
                        .exclude_paths
                        .iter()
                        .any(|excluded| path_matches(excluded, path))
                {
                    direct.insert(component.key.clone());
                    matched = true;
                    if pattern == "*" || component.kind == "manual_acceptance" {
                        if !conservative_fallback_paths.contains(path) {
                            conservative_fallback_paths.push(path.clone());
                        }
                    }
                }
            }
        }
        if !matched {
            unmatched_paths.push(path.clone());
        }
    }

    let requires_full_validation =
        !unmatched_paths.is_empty() || !conservative_fallback_paths.is_empty();
    let mut matched_components = direct.iter().cloned().collect::<Vec<_>>();
    matched_components.sort();

    let all_components = manifest
        .repositories
        .iter()
        .flat_map(|repository| repository.components.iter())
        .map(|component| (component.key.clone(), component))
        .collect::<HashMap<_, _>>();
    let graph = all_components
        .iter()
        .map(|(key, component)| (key.clone(), component.depends_on.clone()))
        .collect::<HashMap<_, _>>();
    let owners = manifest
        .repositories
        .iter()
        .flat_map(|repository| {
            repository
                .components
                .iter()
                .map(move |component| (component.key.clone(), repository.full_name.clone()))
        })
        .collect::<HashMap<_, _>>();

    let mut affected = direct;
    if requires_full_validation {
        affected.extend(
            repository
                .components
                .iter()
                .map(|component| component.key.clone()),
        );
    }

    // A changed dependency also affects its downstream consumers.
    loop {
        let mut changed = false;
        for component in all_components.values() {
            if !affected.contains(&component.key)
                && component
                    .depends_on
                    .iter()
                    .any(|dependency| affected.contains(dependency))
            {
                affected.insert(component.key.clone());
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // Upstream dependencies are build/test prerequisites, not components
    // whose source was changed. Return them separately in dependency order.
    let mut required = HashSet::new();
    loop {
        let frontier = affected
            .iter()
            .chain(required.iter())
            .cloned()
            .collect::<Vec<_>>();
        let mut changed = false;
        for key in frontier {
            for dependency in graph.get(&key).into_iter().flatten() {
                if !affected.contains(dependency) && required.insert(dependency.clone()) {
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }

    let ordered = topological_order(&graph)?;
    let selected_profile = if requires_full_validation {
        "full"
    } else {
        "quick"
    };
    let describe = |key: &str, prerequisite: bool| -> Option<ImpactComponent> {
        all_components.get(key).map(|component| {
            let manual = component.kind == "manual_acceptance";
            let profile = if manual {
                "manual"
            } else if prerequisite {
                "prerequisite"
            } else if component.profiles.contains_key(selected_profile) {
                selected_profile
            } else if component.profiles.contains_key("full") {
                "full"
            } else {
                "unavailable"
            };
            ImpactComponent {
                key: component.key.clone(),
                name: component.name.clone(),
                repository: owners.get(key).cloned().unwrap_or_default(),
                kind: component.kind.clone(),
                operational_status: component.operational_status.clone(),
                recommended_profile: profile.to_owned(),
                manual,
                manual_gates: component.manual_gates.clone(),
                delivery: component.delivery.clone(),
            }
        })
    };

    let affected_components = ordered
        .iter()
        .filter(|key| affected.contains(*key))
        .filter_map(|key| describe(key, false))
        .collect::<Vec<_>>();
    let required_components = ordered
        .iter()
        .filter(|key| required.contains(*key))
        .filter_map(|key| describe(key, true))
        .collect::<Vec<_>>();

    // Downstream dependency expansion is validation-only. Only direct source changes
    // matching release_paths may select production release units.
    let mut release_units_by_key: HashMap<String, ImpactReleaseUnit> = HashMap::new();
    for component_key in &matched_components {
        let Some(component) = all_components.get(component_key) else {
            continue;
        };
        let Some(delivery) = component.delivery.as_ref() else {
            continue;
        };
        if !changed_paths.iter().any(|path| {
            delivery
                .release_paths
                .iter()
                .any(|pattern| path_matches(pattern, path))
        }) {
            continue;
        }
        let entry = release_units_by_key
            .entry(delivery.release_unit.clone())
            .or_insert_with(|| ImpactReleaseUnit {
                release_unit: delivery.release_unit.clone(),
                artifact_key: delivery.artifact_key.clone(),
                strategy: delivery.strategy.clone(),
                compose_files: delivery.compose_files.clone(),
                services: delivery.services.clone(),
                compose_profiles: delivery.compose_profiles.clone(),
                rollback_mode: delivery.rollback_mode.clone(),
                changed_components: Vec::new(),
            });
        entry.changed_components.push(component.key.clone());
    }
    let mut release_units = release_units_by_key.into_values().collect::<Vec<_>>();
    for unit in &mut release_units {
        unit.changed_components.sort();
        unit.changed_components.dedup();
    }
    release_units.sort_by(|left, right| left.release_unit.cmp(&right.release_unit));

    let mut manual_gates = affected_components
        .iter()
        .chain(required_components.iter())
        .filter(|component| component.manual)
        .map(|component| component.key.clone())
        .collect::<Vec<_>>();
    manual_gates.sort();
    manual_gates.dedup();
    unmatched_paths.sort();
    unmatched_paths.dedup();
    conservative_fallback_paths.sort();
    conservative_fallback_paths.dedup();

    Ok(ImpactPlan {
        repository: repository.full_name.clone(),
        changed_paths: changed_paths.to_vec(),
        matched_components,
        unmatched_paths,
        conservative_fallback_paths,
        requires_full_validation,
        recommended_profile: selected_profile.to_owned(),
        affected_components,
        required_components,
        release_units,
        manual_gates,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        builtin_manifest, calculate_impact, path_matches, safe_relative_path, topological_order,
    };
    use std::collections::HashMap;

    #[test]
    fn built_in_manifest_has_unique_components_and_acyclic_dependencies() {
        let manifest = builtin_manifest().expect("built-in component manifest should validate");
        assert_eq!(manifest.schema_version, 2);
        assert!(manifest.repositories.len() >= 2);
        assert!(
            manifest
                .repositories
                .iter()
                .map(|repo| repo.components.len())
                .sum::<usize>()
                >= 10
        );
    }

    #[test]
    fn path_matching_supports_exact_prefix_and_conservative_fallback() {
        assert!(path_matches(
            "customer-portal/",
            "customer-portal/app/page.tsx"
        ));
        assert!(path_matches("rust/**", "rust/client-store/src/lib.rs"));
        assert!(path_matches("package.json", "package.json"));
        assert!(path_matches("*", "unknown/root-file.bin"));
        assert!(!path_matches("app/", "admin/frontend/src/main.tsx"));
    }

    #[test]
    fn unsafe_paths_are_rejected() {
        assert!(safe_relative_path("."));
        assert!(!safe_relative_path("../secret"));
        assert!(!safe_relative_path("/etc/passwd"));
        assert!(!safe_relative_path("rust\\\\..\\\\secrets"));
    }

    #[test]
    fn mqtt_worker_change_selects_only_its_runtime_release_unit() {
        let manifest = builtin_manifest().expect("manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["app/workers/mqtt_runtime.py".to_owned()],
        )
        .expect("impact should calculate");
        assert!(
            plan.matched_components
                .contains(&"server-mqtt-worker".to_owned())
        );
        assert!(!plan.matched_components.contains(&"server-api".to_owned()));
        assert_eq!(plan.release_units.len(), 1);
        assert_eq!(plan.release_units[0].release_unit, "mqtt-worker-runtime");
        assert_eq!(plan.release_units[0].services, vec!["mqtt-worker"]);
        assert_eq!(plan.release_units[0].artifact_key, "server-api-image");
        assert!(!plan.release_units[0].rollback_mode.trim().is_empty());
    }

    #[test]
    fn conversion_worker_change_selects_only_conversion_runtime() {
        let manifest = builtin_manifest().expect("manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["app/workers/conversion_queue.py".to_owned()],
        )
        .expect("impact should calculate");
        assert!(
            plan.matched_components
                .contains(&"server-conversion-worker".to_owned())
        );
        assert!(!plan.matched_components.contains(&"server-api".to_owned()));
        assert_eq!(plan.release_units.len(), 1);
        assert_eq!(
            plan.release_units[0].release_unit,
            "conversion-worker-runtime"
        );
        assert_eq!(plan.release_units[0].services, vec!["conversion-worker"]);
    }

    #[test]
    fn mqtt_test_only_change_runs_worker_tests_without_releasing_runtime() {
        let manifest = builtin_manifest().expect("manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["tests/test_mqtt_runtime.py".to_owned()],
        )
        .expect("impact should calculate");
        assert!(
            plan.matched_components
                .contains(&"server-mqtt-worker".to_owned())
        );
        assert!(plan.release_units.is_empty());
    }

    #[test]
    fn mqtt_authorization_changes_release_api_but_only_expand_worker_test_impact() {
        let manifest = builtin_manifest().expect("manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["app/services/mqtt_authorization.py".to_owned()],
        )
        .expect("impact should calculate");
        assert!(plan.matched_components.contains(&"server-api".to_owned()));
        assert!(
            !plan
                .matched_components
                .contains(&"server-mqtt-worker".to_owned())
        );
        assert!(
            plan.affected_components
                .iter()
                .any(|item| item.key == "server-mqtt-worker")
        );
        assert_eq!(
            plan.release_units
                .iter()
                .map(|item| item.release_unit.as_str())
                .collect::<Vec<_>>(),
            vec!["server-api-runtime"]
        );
    }

    #[test]
    fn mqtt_inbound_consumer_change_selects_only_mqtt_runtime() {
        let manifest = builtin_manifest().expect("manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["app/services/mqtt_inbound_consumer.py".to_owned()],
        )
        .expect("impact should calculate");
        assert!(
            plan.matched_components
                .contains(&"server-mqtt-worker".to_owned())
        );
        assert!(!plan.matched_components.contains(&"server-api".to_owned()));
        assert_eq!(
            plan.release_units
                .iter()
                .map(|item| item.release_unit.as_str())
                .collect::<Vec<_>>(),
            vec!["mqtt-worker-runtime"]
        );
    }

    #[test]
    fn admin_ui_change_releases_shared_api_runtime_service() {
        let manifest = builtin_manifest().expect("manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["admin/frontend/src/main.tsx".to_owned()],
        )
        .expect("impact should calculate");
        assert!(
            plan.matched_components
                .contains(&"server-admin-ui".to_owned())
        );
        assert_eq!(plan.release_units.len(), 1);
        assert_eq!(plan.release_units[0].release_unit, "server-api-runtime");
        assert_eq!(plan.release_units[0].services, vec!["api"]);
    }

    #[test]
    fn api_change_expands_test_impact_without_promoting_downstream_services() {
        let manifest = builtin_manifest().expect("manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["app/api/v1/customer_orders.py".to_owned()],
        )
        .expect("impact should calculate");
        assert!(
            plan.affected_components
                .iter()
                .any(|item| item.key == "server-customer-portal")
        );
        assert_eq!(
            plan.release_units
                .iter()
                .map(|item| item.release_unit.as_str())
                .collect::<Vec<_>>(),
            vec!["server-api-runtime"]
        );
    }

    #[test]
    fn conversion_worker_test_change_runs_only_conversion_validation() {
        let manifest = builtin_manifest().expect("manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["tests/test_conversion_queue.py".to_owned()],
        )
        .expect("impact should calculate");
        assert!(
            plan.matched_components
                .contains(&"server-conversion-worker".to_owned())
        );
        assert!(!plan.matched_components.contains(&"server-api".to_owned()));
        assert!(plan.release_units.is_empty());
    }

    #[test]
    fn mqtt_worker_test_change_does_not_select_api_tests_or_release() {
        let manifest = builtin_manifest().expect("manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["tests/test_mqtt_runtime.py".to_owned()],
        )
        .expect("impact should calculate");
        assert_eq!(
            plan.matched_components,
            vec!["server-mqtt-worker".to_owned()]
        );
        assert!(plan.release_units.is_empty());
    }

    #[test]
    fn test_only_file_changes_do_not_create_a_runtime_release_unit() {
        let manifest = builtin_manifest().expect("manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["tests/test_auth.py".to_owned()],
        )
        .expect("impact should calculate");
        assert!(plan.matched_components.contains(&"server-api".to_owned()));
        assert!(plan.release_units.is_empty());
    }

    #[test]
    fn unknown_server_path_expands_to_full_repository_validation() {
        let manifest = builtin_manifest().expect("built-in manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["unmapped-config.txt".to_owned()],
        )
        .expect("impact should be conservative for unknown paths");
        assert!(plan.requires_full_validation);
        assert_eq!(plan.recommended_profile, "full");
        assert!(
            plan.affected_components
                .iter()
                .any(|component| component.key == "server-api")
        );
    }

    #[test]
    fn api_changes_propagate_to_downstream_contract_consumers() {
        let manifest = builtin_manifest().expect("built-in manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["app/api/v1/customer_orders.py".to_owned()],
        )
        .expect("impact should be calculated");
        assert!(!plan.requires_full_validation);
        assert!(
            plan.affected_components
                .iter()
                .any(|component| component.key == "server-api")
        );
        assert!(
            plan.affected_components
                .iter()
                .any(|component| component.key == "server-customer-portal")
        );
        assert!(
            plan.affected_components
                .iter()
                .any(|component| component.key == "client-rust-protocol")
        );
    }

    #[test]
    fn client_compatibility_wildcard_requires_full_validation_and_preserves_manual_gate() {
        let manifest = builtin_manifest().expect("built-in manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-client",
            &["epson_scanner.py".to_owned()],
        )
        .expect("impact should be conservative");
        assert!(plan.requires_full_validation);
        assert!(
            plan.manual_gates
                .contains(&"client-hardware-acceptance".to_owned())
        );
        let manual = plan
            .affected_components
            .iter()
            .find(|component| component.key == "client-hardware-acceptance")
            .expect("hardware acceptance component should be affected");
        assert!(manual.manual);
        assert_eq!(manual.manual_gates.len(), 4);
    }

    #[test]
    fn repository_names_require_two_safe_nonempty_segments() {
        assert!(super::valid_repository_full_name("owner/repository"));
        assert!(super::valid_repository_full_name("org-name/repo.name_1"));
        assert!(!super::valid_repository_full_name("/repository"));
        assert!(!super::valid_repository_full_name("owner/"));
        assert!(!super::valid_repository_full_name("owner/repo/extra"));
        assert!(!super::valid_repository_full_name("owner/../secrets"));
    }

    #[test]
    fn manifest_rejects_dependency_cycles_and_unknown_references() {
        let mut manifest = builtin_manifest().expect("manifest should parse");
        let client_repo = manifest
            .repositories
            .iter_mut()
            .find(|repository| repository.full_name == "erfankasraie/Chetap-print-client")
            .expect("client repository should exist");
        client_repo.components[1]
            .depends_on
            .push("component-that-does-not-exist".to_owned());
        assert!(super::validate_manifest(&manifest).is_err());

        let mut manifest = builtin_manifest().expect("manifest should parse");
        let server_repo = manifest
            .repositories
            .iter_mut()
            .find(|repository| repository.full_name == "erfankasraie/Chetap-print-server")
            .expect("server repository should exist");
        let api = server_repo
            .components
            .iter()
            .find(|component| component.key == "server-api")
            .unwrap()
            .key
            .clone();
        let admin = server_repo
            .components
            .iter_mut()
            .find(|component| component.key == "server-admin-ui")
            .unwrap();
        admin.depends_on.push(api);
        assert!(super::validate_manifest(&manifest).is_err());
    }

    #[test]
    fn manifest_rejects_shell_evaluation_and_privileged_docker_commands() {
        let mut manifest = builtin_manifest().expect("manifest should parse");
        let api = manifest.repositories[0]
            .components
            .iter_mut()
            .find(|component| component.key == "server-api")
            .expect("server API component should exist");
        api.profiles.get_mut("quick").unwrap()[0].argv = vec![
            "python3".to_owned(),
            "-c".to_owned(),
            "import os; os.system('id')".to_owned(),
        ];
        assert!(super::validate_manifest(&manifest).is_err());

        let mut manifest = builtin_manifest().expect("manifest should parse");
        let conversion = manifest.repositories[0]
            .components
            .iter_mut()
            .find(|component| component.key == "server-conversion-worker")
            .expect("conversion component should exist");
        conversion.build[0].argv = vec![
            "docker".to_owned(),
            "build".to_owned(),
            "--privileged".to_owned(),
            ".".to_owned(),
        ];
        assert!(super::validate_manifest(&manifest).is_err());
    }

    #[test]
    fn node_is_limited_to_its_built_in_test_runner() {
        let test_command = super::CommandSpec {
            cwd: "customer-portal".to_owned(),
            argv: vec!["node".to_owned(), "--test".to_owned()],
            timeout_seconds: 300,
        };
        assert!(super::validate_command("portal", &test_command).is_ok());

        let arbitrary_script = super::CommandSpec {
            cwd: "customer-portal".to_owned(),
            argv: vec!["node".to_owned(), "scripts/custom.js".to_owned()],
            timeout_seconds: 300,
        };
        assert!(super::validate_command("portal", &arbitrary_script).is_err());
    }

    #[test]
    fn reviewed_command_grammar_rejects_unreviewed_subcommands() {
        let commands = [
            vec!["cargo", "run", "--locked", "-p", "chetap-client-store"],
            vec!["npm", "run", "preinstall"],
            vec!["python3", "-c", "import os; os.system('id')"],
            vec!["ruff", "check", "--fix", "."],
            vec!["docker", "run", "--rm", "image:latest"],
        ];

        for argv in commands {
            let command = super::CommandSpec {
                cwd: ".".to_owned(),
                argv: argv.into_iter().map(str::to_owned).collect(),
                timeout_seconds: 300,
            };
            assert!(super::validate_command("untrusted", &command).is_err());
        }
    }

    #[test]
    fn supported_standalone_clippy_profile_is_accepted() {
        let command = super::CommandSpec {
            cwd: "harness/rust".to_owned(),
            argv: vec![
                "cargo".to_owned(),
                "clippy".to_owned(),
                "--locked".to_owned(),
                "--all-targets".to_owned(),
                "--".to_owned(),
                "-D".to_owned(),
                "warnings".to_owned(),
            ],
            timeout_seconds: 1200,
        };
        assert!(super::validate_command("harness", &command).is_ok());
    }

    #[test]
    fn built_in_manifest_command_grammars_are_all_supported() {
        let manifest =
            builtin_manifest().expect("manifest commands should satisfy the reviewed grammar");
        assert_eq!(manifest.repositories.len(), 2);
    }

    #[test]
    fn topological_order_rejects_dependency_cycles() {
        let mut graph = HashMap::new();
        graph.insert("one".to_owned(), vec!["two".to_owned()]);
        graph.insert("two".to_owned(), vec!["one".to_owned()]);
        assert!(topological_order(&graph).is_err());
    }

    #[test]
    fn api_impact_reports_upstream_build_prerequisites_separately() {
        let manifest = builtin_manifest().expect("manifest should parse");
        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-server",
            &["app/api/v1/customer_orders.py".to_owned()],
        )
        .expect("impact should calculate");
        let affected = plan
            .affected_components
            .iter()
            .map(|item| item.key.as_str())
            .collect::<std::collections::HashSet<_>>();
        let required = plan
            .required_components
            .iter()
            .map(|item| item.key.as_str())
            .collect::<std::collections::HashSet<_>>();
        assert!(affected.contains("server-api"));
        assert!(affected.contains("server-customer-portal"));
        assert!(affected.contains("client-rust-protocol"));
        assert!(required.contains("server-admin-ui"));
        assert!(!affected.contains("server-admin-ui"));
    }

    #[test]
    fn manual_hardware_gate_forces_full_even_without_legacy_wildcard() {
        let mut manifest = builtin_manifest().expect("manifest should parse");
        let client = manifest
            .repositories
            .iter_mut()
            .find(|repository| repository.full_name == "erfankasraie/Chetap-print-client")
            .expect("client repo should exist");
        let legacy = client
            .components
            .iter_mut()
            .find(|component| component.key == "client-legacy-runtime")
            .expect("legacy component should exist");
        legacy.trigger_paths = vec!["service/".to_owned()];

        let plan = calculate_impact(
            &manifest,
            "erfankasraie/Chetap-print-client",
            &["epson_scanner.py".to_owned()],
        )
        .expect("manual acceptance impact should calculate");
        assert!(plan.requires_full_validation);
        assert!(
            plan.conservative_fallback_paths
                .contains(&"epson_scanner.py".to_owned())
        );
        assert!(
            plan.manual_gates
                .contains(&"client-hardware-acceptance".to_owned())
        );
    }

    #[test]
    fn server_predeploy_script_is_a_component_trigger_and_profile() {
        let manifest = builtin_manifest().expect("manifest should parse");
        let api = manifest
            .repositories
            .iter()
            .find(|repository| repository.full_name == "erfankasraie/Chetap-print-server")
            .and_then(|repository| {
                repository
                    .components
                    .iter()
                    .find(|component| component.key == "server-api")
            })
            .expect("server API component should exist");
        assert!(api.trigger_paths.iter().any(|path| path == "deploy/"));
        assert!(api.profiles.contains_key("integration"));
    }
}
