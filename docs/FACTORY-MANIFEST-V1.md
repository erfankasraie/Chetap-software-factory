# Chetap Factory Manifest v1

## Status and purpose

Chetap Factory Manifest is the repository-owned, versioned description of a project's logical components, source impact, validation profiles and software contracts.

The canonical discovery path is:

```text
<repository-root>/
└── .chetap/
    └── factory.yaml
```

Version 1 uses YAML 1.2 and the JSON Schema at `schemas/chetap-factory-manifest-v1.schema.json`. The document is identified by `schema_version: 1`.

The Rust implementation lives in `crates/factory-manifest` and exposes a parser, semantic validator, dependency graph, cross-repository contract registry, workspace path validator and canonical digest API. It is a metadata engine only; it does not execute tools or contact GitHub.

The Manifest is **declarative untrusted input**. It is not a script, a permission document, an execution sandbox or a deployment authorization.

## Ownership and trust boundaries

- The repository owns its component declarations, source triggers, dependency relationships, validation profile requests and provided/consumed contracts.
- Chetap Ops owns repository trust, tool availability, tool-specific argument policy, runner selection, resource/network limits, secret access, approvals, artifact attestation and production release authorization.
- A valid schema never makes a tool available. The Factory Tool Registry and repository/commit trust policy must independently authorize every requested tool.
- A repository cannot grant itself production access, Docker daemon access, secrets, host privileges or approval rights by adding fields to this file. Unknown fields are rejected.
- No free-form `command`, shell string, environment injection, secret reference or deployment target is part of v1.

The current internal Chetap Print release catalog remains Factory-owned operational policy while this standard is introduced. The repository Manifest describes logical components and contracts; it does not authorize a Production Compose service or replace the host broker allow-list.

## Minimal shape

A small Rust repository can start with:

```yaml
schema_version: 1

project:
  key: sample-rust-service
  name: Sample Rust Service

components:
  - key: api
    name: API
    type: service
    root: .
    triggers:
      - src/**
      - tests/**
      - Cargo.toml
      - Cargo.lock
    depends_on: []
    tests:
      quick:
        - id: api-quick
          tool: rust.cargo
          inputs:
            subcommand: test
            package: api
            locked: true
          timeout_seconds: 600
```

See the complete samples under `examples/`.

## Top-level fields

| Field | Required | Meaning |
|---|---:|---|
| `schema_version` | yes | Integer schema major version; v1 is `1`. |
| `project` | yes | Stable project key and display name; optional informational SemVer version. |
| `repository` | no | Informational provider/default-branch hints. GitHub repository metadata remains authoritative. |
| `components` | yes | One or more logical components defined by this repository. |

`repository.default_branch` is not a checkout instruction. The connector resolves the repository identity and the exact commit from GitHub; the Manifest cannot redirect a job to a different branch or repository.

## Component fields

| Field | Required | Meaning |
|---|---:|---|
| `key` | yes | Stable kebab-case identifier, unique within the Manifest. |
| `name` | yes | Human-readable component name. |
| `type` | yes | One of `service`, `web_application`, `worker`, `library`, `cli`, `tooling`, `embedded_frontend`. |
| `root` | yes | Repository-relative component root. `.` means repository root. |
| `triggers` | yes | Repository-relative glob patterns that select this component for validation impact. |
| `exclude_paths` | no | Explicit repository-relative exclusions from broad trigger matches. |
| `depends_on` | yes | Keys of other components in this same Manifest. Use an empty array when there are no dependencies. |
| `build` | no | Typed build-tool requests. |
| `tests` | yes | One or more of `quick`, `full`, `lint`, `integration`; each is a non-empty list of typed tool requests. |
| `contracts` | no | Interfaces this component provides or consumes. |

Triggers are repository-relative even when a component's `root` is a subdirectory. They select validation impact, not production deployment. Exclusions only narrow a match; they cannot override Factory policy or mandatory checks.

## Typed tools in v1

Each step contains an `id`, a registered `tool`, typed `inputs`, and optional `working_directory` and `timeout_seconds`.

If `working_directory` is omitted, the component's `root` is used. When it is supplied, it is always repository-relative (not relative to the component root).

The v1 schema recognizes these tool identifiers:

| Tool | Typed inputs | Notes |
|---|---|---|
| `rust.cargo` | `subcommand`, optional `package`, `all_targets`, `locked`, `features` | Only `check`, `test`, `clippy`, `build` are declared. |
| `node.npm_script` | `script`, optional `package_manager` | Runs a repository-owned package script; this is still untrusted code execution. |
| `python.pytest` | `paths`, optional `quiet`, `fail_fast` | Paths are workspace-relative and constrained by the Tool Registry. |
| `python.ruff` | `paths` | Lint-only tool profile. |
| `container.build` | `dockerfile`, `context`, optional `target` | Must use a separately authorized rootless/isolated builder; never expose the host Docker socket to a job. |

The Tool Registry maps each identifier and its typed inputs to a fixed implementation. It validates every value, constructs the process argument vector itself and rejects unsupported options. It must not concatenate values into a shell command.

A repository-requested timeout is a ceiling request for that step, not a resource grant. The effective timeout is the lower of the requested value and the Factory policy limit. CPU, memory, disk, PID, network and concurrency budgets are always centrally enforced.

Running Cargo build scripts, npm scripts, Python tests or container build instructions executes repository-controlled code. These tools therefore run only in the workspace trust tier and isolation policy approved for that exact repository and commit. Schema validity is not evidence that code is safe.

## Contracts

A component may publish interface identities under `contracts.provides` and declare dependencies on interfaces under `contracts.consumes`:

```yaml
contracts:
  provides:
    - id: com.example.orders.http-api
      version: v1
  consumes:
    - id: com.example.identity.user-profile
      version: v1
```

Contract IDs are stable names; versions use `vN`, `vN.M` or `vN.M.P`. The Rust Contract Registry compares exact versions in the connected repository set. It rejects missing providers, incompatible versions and ambiguous duplicate providers. Version compatibility ranges are deliberately not inferred in v1.

A contract change can expand validation impact to consumers even when no consumer files changed. That expansion is validation-only; it does not automatically select consumer components for release.

## Rust API

The `chetap-factory-manifest` crate exports:

- `Manifest::parse_yaml`: bounded YAML parsing and semantic validation; no file or network access.
- `Manifest::validate` and `Manifest::dependency_graph`: identifier, tool-input, path-pattern, dependency-reference and cycle checks.
- `DependencyGraph::topological_order`: dependency-first order.
- `DependencyGraph::downstream_closure`: direct changes plus downstream validation consumers (not deployment targets).
- `ContractRegistry::from_manifests`: cross-repository exact-version contract validation.
- `validate_workspace`: checks roots, working directories and container build paths against an exact checkout, including symlink escape protection.
- `resolve_workspace_match`: validates each concrete path returned by a future glob expansion before a runner receives it.
- `Manifest::canonical_digest`: `sha256:` digest over RFC 8785 canonical JSON of the normalized typed Manifest.

The parser rejects duplicate mapping keys, YAML anchors/aliases, merge keys, unsupported custom tags, null optional values, multiple documents and oversized/deep inputs. Unknown struct fields and unknown tool inputs are rejected. The parser does not resolve globs, access the filesystem or execute tools.

The Tool Registry and execution authorization remain separate. A known tool identifier only means that its input shape is recognized by the Manifest engine; it does not mean the tool is enabled for a repository or commit.

## Validation and workspace paths

JSON Schema validation is necessary but not sufficient. The Rust semantic validator additionally:

1. Rejects duplicate component keys and duplicate step IDs within a component.
2. Resolves every `depends_on` key, rejects self-dependencies and rejects dependency cycles.
3. Validates component roots, working directories and typed tool inputs.
4. Parses glob syntax and rejects patterns that escape the repository.
5. Resolves contract providers/consumers in the supplied connected-repository set.
6. Applies parser budgets for input bytes, depth, nodes, events, anchors, aliases and documents.

`validate_workspace` requires declared component roots, working directories, Dockerfiles and build contexts to exist in the exact workspace and remain inside its canonical root. The future executor must call `resolve_workspace_match` on every concrete glob result; lexical glob validation alone does not prove that a matched symlink stays inside the checkout.

## Safe YAML and commit binding

The parser uses a safe YAML 1.2 deserializer with bounded input and parser work. It rejects duplicate keys, anchors/aliases, merge keys, unsupported custom tags, multiple documents, invalid field types and unknown fields. Include and property-interpolation features are not enabled. Parsing must not instantiate application objects or perform file/network access.

Discovery and evaluation are bound to the exact full Git commit SHA being validated:

1. Resolve the GitHub repository identity and immutable commit SHA.
2. Read `.chetap/factory.yaml` from that commit, not from the current default branch.
3. Record the Git blob SHA and the schema version.
4. Parse the YAML, validate the schema and semantic rules, then compute a canonical manifest digest.
5. Plan only the tools and profiles independently authorized by Factory policy.
6. Execute in a dedicated, bounded workspace with no production secrets or host control sockets.

For digest stability, convert the parsed Manifest to RFC 8785 JSON Canonicalization Scheme bytes and compute SHA-256. Optional absent fields remain absent; the implementation does not inject defaults before hashing. Store both the Git blob SHA and canonical digest: they answer different questions (exact Git object versus parsed semantic content).

If a commit has no Manifest, the Factory must not silently borrow one from another branch or commit. Repository onboarding and any fallback validation behavior are explicit Factory policy decisions.

A Manifest change is itself a policy-relevant source change. Compare it with the last approved Manifest, audit the change and require the configured review/approval before accepting new tool/profile requests. A PR must not be able to remove Factory-mandated checks by editing its own Manifest.

## Conformance

Run the schema conformance suite locally after installing `check-jsonschema`:

```sh
python -m pip install check-jsonschema==0.31.3
bash scripts/test-factory-manifest-conformance.sh
```

Run the Rust engine tests with:

```sh
cargo test -p chetap-factory-manifest
cargo clippy -p chetap-factory-manifest --all-targets -- -D warnings
```

The schema suite validates the positive examples and verifies that intentionally invalid fixtures are rejected. Rust tests cover semantic parsing, path constraints, dependency graphs, contract matching, canonical digests and workspace symlink boundaries.

## Versioning policy

- `schema_version` is a major compatibility boundary. Breaking field or semantic changes require a new major version and schema file.
- New optional fields and compatible tool-profile additions may be introduced compatibly only when the parser, schema and Tool Registry are deployed together.
- Unknown fields and unsupported tools are rejected; there is no permissive fallback.
- A repository can keep an older supported manifest version until an explicit Factory deprecation window expires.
