use std::collections::BTreeMap;

use crate::error::{ValidationErrors, ValidationIssue};
use crate::model::Manifest;

/// Repository-wide view of the providers declared by a set of manifests.
///
/// v1 deliberately requires exact version matches. Compatibility ranges are not inferred.
#[derive(Debug, Clone, Default)]
pub struct ContractRegistry {
    providers: BTreeMap<(String, String), String>,
}

impl ContractRegistry {
    pub fn from_manifests(manifests: &[Manifest]) -> Result<Self, ValidationErrors> {
        let mut issues = Vec::new();
        let mut providers = BTreeMap::new();

        for manifest in manifests {
            if let Err(errors) = manifest.validate() {
                issues.extend(errors.issues);
            }

            for component in &manifest.components {
                let Some(contracts) = &component.contracts else {
                    continue;
                };
                for contract in &contracts.provides {
                    let key = (contract.id.clone(), contract.version.clone());
                    let owner = format!("{}:{}", manifest.project.key, component.key);
                    if let Some(previous) = providers.insert(key.clone(), owner.clone()) {
                        issues.push(ValidationIssue::new(
                            "contract.duplicate_provider",
                            format!("{}.contracts.provides", component.key),
                            format!(
                                "contract {} {} is provided by both {} and {}",
                                key.0, key.1, previous, owner
                            ),
                        ));
                    }
                }
            }
        }

        for manifest in manifests {
            for component in &manifest.components {
                let Some(contracts) = &component.contracts else {
                    continue;
                };
                for (index, contract) in contracts.consumes.iter().enumerate() {
                    let exact_key = (contract.id.clone(), contract.version.clone());
                    if !providers.contains_key(&exact_key) {
                        let available: Vec<&str> = providers
                            .keys()
                            .filter(|(id, _)| id == &contract.id)
                            .map(|(_, version)| version.as_str())
                            .collect();

                        if available.is_empty() {
                            issues.push(ValidationIssue::new(
                                "contract.missing_provider",
                                format!("{}.contracts.consumes[{index}]", component.key),
                                format!(
                                    "no connected repository provides contract {}",
                                    contract.id
                                ),
                            ));
                        } else {
                            issues.push(ValidationIssue::new(
                                "contract.version_mismatch",
                                format!("{}.contracts.consumes[{index}]", component.key),
                                format!(
                                    "requested {} {}; available versions: {}",
                                    contract.id,
                                    contract.version,
                                    available.join(", ")
                                ),
                            ));
                        }
                    }
                }
            }
        }

        if issues.is_empty() {
            Ok(Self { providers })
        } else {
            Err(ValidationErrors::new(issues))
        }
    }

    pub fn provider_for(&self, id: &str, version: &str) -> Option<&str> {
        self.providers
            .get(&(id.to_owned(), version.to_owned()))
            .map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.providers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }
}
