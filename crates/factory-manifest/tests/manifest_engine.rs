use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;

use chetap_factory_manifest::{
    ContractRegistry, Manifest, ManifestError, resolve_workspace_match, validate_workspace,
};

const MULTI_COMPONENT: &str =
    include_str!("../../../examples/multi-component/.chetap/factory.yaml");

#[test]
fn parses_reference_manifest_and_builds_dependency_graph() {
    let manifest = Manifest::parse_yaml(MULTI_COMPONENT).expect("reference manifest should parse");
    let graph = manifest
        .dependency_graph()
        .expect("dependency graph should be valid");

    assert_eq!(
        graph.topological_order().expect("DAG should sort"),
        vec!["server-api".to_owned(), "customer-portal".to_owned()]
    );
    assert_eq!(
        graph.downstream_closure(["server-api"]),
        ["customer-portal".to_owned(), "server-api".to_owned()]
            .into_iter()
            .collect()
    );
}

#[test]
fn rejects_duplicate_yaml_mapping_keys() {
    let yaml = r#"
schema_version: 1
project:
  key: example
  key: shadowed
  name: Example
components: []
"#;
    assert!(Manifest::parse_yaml(yaml).is_err());
}

#[test]
fn rejects_anchors_and_aliases() {
    let yaml = r#"
schema_version: 1
project: &project
  key: example
  name: Example
components:
  - key: api
    name: API
    type: service
    root: .
    triggers: [src/**]
    depends_on: []
    tests:
      quick:
        - id: check
          tool: rust.cargo
          inputs: {subcommand: check}
"#;
    assert!(Manifest::parse_yaml(yaml).is_err());

    let alias_yaml = r#"
schema_version: 1
project:
  key: example
  name: Example
components: *items
"#;
    assert!(Manifest::parse_yaml(alias_yaml).is_err());
}

#[test]
fn rejects_merge_keys_custom_tags_and_multiple_documents() {
    let merge_yaml = r#"
schema_version: 1
project:
  key: example
  name: Example
components:
  - <<: {key: api}
    name: API
    type: service
    root: .
    triggers: [src/**]
    depends_on: []
    tests:
      quick:
        - id: check
          tool: rust.cargo
          inputs: {subcommand: check}
"#;
    assert!(Manifest::parse_yaml(merge_yaml).is_err());

    let custom_tag = r#"
schema_version: 1
project: !custom {key: example, name: Example}
components: []
"#;
    assert!(Manifest::parse_yaml(custom_tag).is_err());

    let multiple = format!("{MULTI_COMPONENT}\n---\n{MULTI_COMPONENT}");
    assert!(Manifest::parse_yaml(&multiple).is_err());
}

#[test]
fn rejects_unknown_fields_and_arbitrary_commands() {
    let unknown = r#"
schema_version: 1
project:
  key: example
  name: Example
allow_shell: true
components:
  - key: api
    name: API
    type: service
    root: .
    triggers: [src/**]
    depends_on: []
    tests:
      quick:
        - id: check
          tool: rust.cargo
          inputs: {subcommand: check}
"#;
    assert!(Manifest::parse_yaml(unknown).is_err());

    let command = MULTI_COMPONENT.replace(
        "tool: python.pytest",
        "tool: python.pytest\n          command: bash",
    );
    assert!(Manifest::parse_yaml(&command).is_err());

    let shell_tool = MULTI_COMPONENT.replace("tool: python.pytest", "tool: shell.exec");
    assert!(Manifest::parse_yaml(&shell_tool).is_err());
}

#[test]
fn rejects_tool_input_injection_and_wrong_types() {
    let injected = MULTI_COMPONENT.replace(
        "quiet: true",
        "quiet: true\n              shell: 'bash -c unsafe'",
    );
    assert!(Manifest::parse_yaml(&injected).is_err());

    let wrong_type = MULTI_COMPONENT.replace("quiet: true", "quiet: 'true'");
    assert!(Manifest::parse_yaml(&wrong_type).is_err());

    let invalid_npm_script = MULTI_COMPONENT.replace("script: build", "script: 'build && id'");
    assert!(Manifest::parse_yaml(&invalid_npm_script).is_err());
}

#[test]
fn rejects_unsafe_paths_and_invalid_globs() {
    let traversal = MULTI_COMPONENT.replace("root: customer-portal", "root: ../outside");
    assert!(matches!(
        Manifest::parse_yaml(&traversal),
        Err(ManifestError::Invalid(_))
    ));

    let traversal_trigger = MULTI_COMPONENT.replace("- customer-portal/**", "- ../outside/**");
    assert!(Manifest::parse_yaml(&traversal_trigger).is_err());

    let traversal_workdir = MULTI_COMPONENT.replace(
        "working_directory: customer-portal",
        "working_directory: ../../tmp",
    );
    assert!(Manifest::parse_yaml(&traversal_workdir).is_err());
}

#[test]
fn rejects_unknown_dependencies_and_cycles() {
    let unknown =
        MULTI_COMPONENT.replace("- server-api\n    build:", "- missing-service\n    build:");
    let error = Manifest::parse_yaml(&unknown).expect_err("unknown dependency must fail");
    assert!(error.to_string().contains("unknown_component"));

    let mut manifest = Manifest::parse_yaml(MULTI_COMPONENT).expect("base example");
    manifest.components[0].depends_on = vec!["customer-portal".to_owned()];
    let issues = manifest.validate().expect_err("cycle must fail");
    assert!(
        issues
            .issues
            .iter()
            .any(|issue| issue.code == "dependency.cycle")
    );
}

#[test]
fn rejects_duplicate_component_keys_and_step_ids() {
    let mut manifest = Manifest::parse_yaml(MULTI_COMPONENT).expect("base example");
    manifest.components[1].key = "server-api".to_owned();
    let errors = manifest
        .validate()
        .expect_err("duplicate component key must fail");
    assert!(
        errors
            .issues
            .iter()
            .any(|issue| issue.code == "component.duplicate_key")
    );

    let mut manifest = Manifest::parse_yaml(MULTI_COMPONENT).expect("base example");
    let quick_step = manifest.components[0].tests.quick.as_ref().unwrap()[0].clone();
    manifest.components[0].build.push(quick_step);
    let errors = manifest
        .validate()
        .expect_err("duplicate step ID must fail");
    assert!(
        errors
            .issues
            .iter()
            .any(|issue| issue.code == "step.duplicate_id")
    );
}

#[test]
fn canonical_digest_is_stable_across_whitespace_and_key_order() {
    let manifest = Manifest::parse_yaml(MULTI_COMPONENT).expect("reference manifest");
    let reordered = MULTI_COMPONENT
        .replace(
            "schema_version: 1\n\nproject:\n  key: sample-print-platform\n  name: Sample Print Platform\n  version: 1.0.0",
            "project:\n  version: 1.0.0\n  name: Sample Print Platform\n  key: sample-print-platform\n\nschema_version: 1",
        )
        .replace("name: Sample Print Platform", "name: Sample Print Platform # stable");
    let manifest_reordered = Manifest::parse_yaml(&reordered).expect("reordered valid YAML");

    assert_eq!(
        manifest.canonical_digest().expect("digest"),
        manifest_reordered.canonical_digest().expect("digest")
    );
}

#[test]
fn contract_registry_requires_exact_unique_provider_versions() {
    let manifest = Manifest::parse_yaml(MULTI_COMPONENT).expect("reference manifest");
    let registry = ContractRegistry::from_manifests(std::slice::from_ref(&manifest))
        .expect("consumer and provider match");
    assert_eq!(
        registry.provider_for("com.chetap.print.server-api", "v1"),
        Some("sample-print-platform:server-api")
    );

    let mut mismatch = manifest.clone();
    mismatch.components[1].contracts.as_mut().unwrap().consumes[0].version = "v2".to_owned();
    let errors = ContractRegistry::from_manifests(&[mismatch]).expect_err("version mismatch");
    assert!(
        errors
            .issues
            .iter()
            .any(|issue| issue.code == "contract.version_mismatch")
    );

    let mut duplicate = manifest.clone();
    duplicate.components[1].contracts = manifest.components[0].contracts.clone();
    let errors = ContractRegistry::from_manifests(&[duplicate]).expect_err("duplicate provider");
    assert!(
        errors
            .issues
            .iter()
            .any(|issue| issue.code == "contract.duplicate_provider")
    );
}

#[cfg(unix)]
#[test]
fn workspace_validator_rejects_symlink_escape() {
    let temporary = tempfile::tempdir().expect("temporary directory");
    let workspace = temporary.path().join("workspace");
    let outside = temporary.path().join("outside");
    fs::create_dir_all(workspace.join("customer-portal")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(workspace.join("Dockerfile"), "FROM scratch\n").unwrap();
    symlink(&outside, workspace.join("escape")).unwrap();

    let mut manifest = Manifest::parse_yaml(MULTI_COMPONENT).expect("reference manifest");
    manifest.components[1].root = "escape".to_owned();

    let errors = validate_workspace(&manifest, &workspace).expect_err("symlink must be rejected");
    assert!(
        errors
            .issues
            .iter()
            .any(|issue| issue.code == "workspace.invalid_component_root")
    );

    assert!(resolve_workspace_match(&workspace, "escape").is_err());
}

#[test]
fn workspace_validator_accepts_in_workspace_directories_and_build_inputs() {
    let temporary = tempfile::tempdir().expect("temporary directory");
    let workspace = temporary.path();
    fs::create_dir_all(workspace.join("customer-portal")).unwrap();
    fs::create_dir_all(workspace.join("app")).unwrap();
    fs::write(workspace.join("Dockerfile"), "FROM scratch\n").unwrap();

    let manifest = Manifest::parse_yaml(MULTI_COMPONENT).expect("reference manifest");
    assert!(validate_workspace(&manifest, workspace).is_ok());
    assert!(resolve_workspace_match(workspace, "customer-portal").is_ok());
}

#[test]
fn rejects_null_optional_fields_and_unsupported_versions() {
    let null_version = MULTI_COMPONENT.replace("version: 1.0.0", "version: null");
    assert!(Manifest::parse_yaml(&null_version).is_err());

    let mut manifest = Manifest::parse_yaml(MULTI_COMPONENT).expect("base example");
    manifest.schema_version = 2;
    let errors = manifest.validate().expect_err("unsupported schema");
    assert!(
        errors
            .issues
            .iter()
            .any(|issue| issue.code == "manifest.unsupported_schema_version")
    );
}

#[test]
fn validates_semver_prerelease_and_build_identifiers() {
    let manifest = Manifest::parse_yaml(MULTI_COMPONENT).expect("base example");
    let mut invalid = manifest.clone();
    invalid.project.version = Some("1.0.0-01".to_owned());
    assert!(invalid.validate().is_err());

    let mut invalid = manifest.clone();
    invalid.project.version = Some("1.0.0-".to_owned());
    assert!(invalid.validate().is_err());

    let mut invalid = manifest.clone();
    invalid.project.version = Some("1.0.0+".to_owned());
    assert!(invalid.validate().is_err());

    let mut valid = manifest;
    valid.project.version = Some("1.0.0-rc.1+build.7".to_owned());
    assert!(valid.validate().is_ok());
}

#[cfg(unix)]
#[test]
fn path_resolver_allows_workspace_root_and_rejects_parent_segments() {
    let temporary = tempfile::tempdir().expect("temporary directory");
    assert!(resolve_workspace_match(temporary.path(), ".").is_ok());
    assert!(resolve_workspace_match(temporary.path(), "../etc").is_err());
}

const REPOSITORY_MANIFEST: &str = include_str!("../../../.chetap/factory.yaml");

#[test]
fn validates_the_factory_repository_manifest_and_workspace_contracts() {
    let manifest = Manifest::parse_yaml(REPOSITORY_MANIFEST).expect("Factory repository Manifest");
    assert_eq!(manifest.components.len(), 9);
    assert!(
        manifest
            .components
            .iter()
            .any(|component| component.key == "factory-desktop")
    );

    let registry = ContractRegistry::from_manifests(std::slice::from_ref(&manifest))
        .expect("all in-repository contracts must resolve");
    assert_eq!(registry.len(), 6);
    assert_eq!(
        registry.provider_for("com.chetap.factory.local-api", "v1"),
        Some("chetap-software-factory:factory-local-service")
    );

    let workspace_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    validate_workspace(&manifest, &workspace_root)
        .expect("all declared component roots must exist in this checkout");
}
