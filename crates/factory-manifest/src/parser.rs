use serde_saphyr::{MergeKeyPolicy, from_str_multiple_with_options};
use sha2::{Digest, Sha256};

use crate::error::ManifestError;
use crate::model::Manifest;

pub const MANIFEST_PATH: &str = ".chetap/factory.yaml";
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;

impl Manifest {
    /// Parse one untrusted YAML 1.2 Manifest and run structural/semantic validation.
    ///
    /// YAML aliases, anchors, merge keys, custom tags, duplicate mapping keys and
    /// multiple documents are rejected. No filesystem or network access is performed.
    pub fn parse_yaml(input: &str) -> Result<Self, ManifestError> {
        if input.len() > MAX_MANIFEST_BYTES {
            return Err(ManifestError::InputTooLarge {
                actual: input.len(),
                maximum: MAX_MANIFEST_BYTES,
            });
        }

        let options = serde_saphyr::options! {
            skip_null_documents: false,
            reject_unsupported_tags: true,
            merge_keys: MergeKeyPolicy::Error,
            strict_booleans: true,
            no_schema: true,
            leading_zero_numbers_as_strings: true,
            allow_numeric_underscores: false,
            budget: serde_saphyr::budget! {
                max_documents: 1,
                max_depth: 32,
                flow_nesting_limit: 32,
                max_nodes: 10_000,
                max_events: 50_000,
                max_total_scalar_bytes: 192 * 1024,
                max_total_comment_bytes: 32 * 1024,
                max_aliases: 0,
                max_anchors: 0,
                max_recorded_anchor_events: 0,
                max_recorded_anchor_bytes: 0,
                max_merge_keys: 0,
            },
        };

        let mut documents: Vec<Manifest> =
            from_str_multiple_with_options::<Manifest, Vec<Manifest>>(input, options)
                .map_err(|error| ManifestError::Yaml(error.to_string()))?;

        if documents.len() != 1 {
            return Err(ManifestError::Yaml(format!(
                "expected exactly one YAML document, found {}",
                documents.len()
            )));
        }

        let manifest = documents.remove(0);
        manifest.validate().map_err(ManifestError::Invalid)?;
        Ok(manifest)
    }

    /// Compute sha256 over RFC 8785 canonical JSON of the normalized typed Manifest.
    /// Optional absent fields remain absent; no defaults are injected before hashing.
    pub fn canonical_digest(&self) -> Result<String, ManifestError> {
        self.validate().map_err(ManifestError::Invalid)?;
        let canonical = serde_jcs::strict::to_vec(self)
            .map_err(|error| ManifestError::Canonicalization(error.to_string()))?;
        let digest = Sha256::digest(canonical);
        let mut hex = String::with_capacity(64);
        for byte in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{byte:02x}");
        }
        Ok(format!("sha256:{hex}"))
    }
}
