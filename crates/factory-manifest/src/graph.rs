use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::model::Manifest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyGraph {
    dependencies: BTreeMap<String, BTreeSet<String>>,
    dependents: BTreeMap<String, BTreeSet<String>>,
}

impl DependencyGraph {
    pub(crate) fn from_manifest(manifest: &Manifest) -> Self {
        let mut dependencies = BTreeMap::new();
        let mut dependents: BTreeMap<String, BTreeSet<String>> = manifest
            .components
            .iter()
            .map(|component| (component.key.clone(), BTreeSet::new()))
            .collect();

        for component in &manifest.components {
            let deps: BTreeSet<String> = component.depends_on.iter().cloned().collect();
            for dependency in &deps {
                if let Some(children) = dependents.get_mut(dependency) {
                    children.insert(component.key.clone());
                }
            }
            dependencies.insert(component.key.clone(), deps);
        }

        Self {
            dependencies,
            dependents,
        }
    }

    pub fn component_keys(&self) -> impl Iterator<Item = &str> {
        self.dependencies.keys().map(String::as_str)
    }

    pub fn dependencies_of(&self, component: &str) -> Option<&BTreeSet<String>> {
        self.dependencies.get(component)
    }

    pub fn dependents_of(&self, component: &str) -> Option<&BTreeSet<String>> {
        self.dependents.get(component)
    }

    /// Returns dependency-first order. Independent components are ordered by key.
    pub fn topological_order(&self) -> Result<Vec<String>, Vec<String>> {
        let mut remaining: BTreeMap<String, usize> = self
            .dependencies
            .iter()
            .map(|(key, deps)| (key.clone(), deps.len()))
            .collect();

        let mut ready: BTreeSet<String> = remaining
            .iter()
            .filter_map(|(key, count)| (*count == 0).then_some(key.clone()))
            .collect();

        let mut ordered = Vec::with_capacity(remaining.len());
        while let Some(key) = ready.pop_first() {
            ordered.push(key.clone());

            if let Some(children) = self.dependents.get(&key) {
                for child in children {
                    if let Some(count) = remaining.get_mut(child) {
                        *count = count.saturating_sub(1);
                        if *count == 0 {
                            ready.insert(child.clone());
                        }
                    }
                }
            }
        }

        if ordered.len() == remaining.len() {
            Ok(ordered)
        } else {
            let emitted: BTreeSet<&str> = ordered.iter().map(String::as_str).collect();
            let cyclic = remaining
                .keys()
                .filter(|key| !emitted.contains(key.as_str()))
                .cloned()
                .collect();
            Err(cyclic)
        }
    }

    /// Returns changed components and all downstream consumers that need validation.
    /// This is validation impact only; it is not a release/deployment plan.
    pub fn downstream_closure<I, S>(&self, changed: I) -> BTreeSet<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut affected = BTreeSet::new();
        let mut queue = VecDeque::new();

        for key in changed {
            let key = key.as_ref();
            if self.dependencies.contains_key(key) && affected.insert(key.to_owned()) {
                queue.push_back(key.to_owned());
            }
        }

        while let Some(current) = queue.pop_front() {
            if let Some(children) = self.dependents.get(&current) {
                for child in children {
                    if affected.insert(child.clone()) {
                        queue.push_back(child.clone());
                    }
                }
            }
        }

        affected
    }
}
