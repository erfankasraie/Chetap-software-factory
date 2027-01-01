mod contracts;
mod error;
mod graph;
mod model;
mod parser;
mod validation;
mod workspace;

pub use contracts::ContractRegistry;
pub use error::{ManifestError, ValidationErrors, ValidationIssue};
pub use graph::DependencyGraph;
pub use model::{
    Component, ComponentContracts, ComponentType, Contract, Manifest, Project, Repository, Step,
    TestProfiles, ToolKind,
};
pub use parser::{MANIFEST_PATH, MAX_MANIFEST_BYTES};
pub use validation::{is_safe_glob, is_safe_relative_path, is_valid_identifier};
pub use workspace::{resolve_workspace_match, validate_workspace};

/// Version of the parser and semantic validation engine used in persisted snapshots.
pub const VALIDATOR_VERSION: &str = "1.0.0";

impl Manifest {
    /// Validate component metadata and return its dependency graph.
    pub fn validate(&self) -> Result<DependencyGraph, ValidationErrors> {
        validation::validate_manifest(self)
    }

    /// Return a dependency graph for this Manifest after semantic validation.
    pub fn dependency_graph(&self) -> Result<DependencyGraph, ValidationErrors> {
        self.validate()
    }
}
