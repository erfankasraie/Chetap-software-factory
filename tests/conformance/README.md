# Manifest v1 schema conformance fixtures

- `valid/` contains YAML documents that must be accepted by the published JSON Schema.
- `invalid/` contains syntactically valid YAML documents that must be rejected by the schema.

The two repository onboarding examples under `examples/` are also positive conformance inputs.

Run `bash scripts/test-factory-manifest-conformance.sh`. Semantic checks such as dependency resolution, duplicate component keys, acyclic graphs, symlink-safe path resolution and contract-registry matching are deliberately separate from JSON Schema conformance.
