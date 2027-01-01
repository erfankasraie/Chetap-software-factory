# Chetap Print Component Catalog

## Purpose

The component catalog is Chetap Ops' declarative map of the Chetap Print Server and Device Client repositories. It records component ownership, source-path triggers, dependency edges, build targets, test profiles and manual acceptance gates.

The source of truth is:

- `manifests/chetap-print.components.json`
- Schema version: `1`
- Manifest version: `2027.01.01.5`

The manifest is versioned with the Ops code. API startup does not execute its commands. An Owner, Admin or Operator can synchronize its validated metadata into PostgreSQL using the Component Catalog page.

## Catalog scope

### Chetap Print Server

| Component | Scope | Current operational note |
|---|---|---|
| `server-api` | Root FastAPI application, migrations, tests, wheelhouse and API image | Existing API service; repository's Rust-first migration policy remains in effect for new product code |
| `server-admin-ui` | React/Vite admin application | Built into the API image by the root Dockerfile |
| `server-customer-portal` | Next.js customer portal | Separate service in production Compose |
| `server-conversion-worker` | Document conversion image | Separate Dockerfile exists; not declared as a service in the inspected production Compose file |
| `server-release-builder` | Release builder image and tests | API references a builder URL; deployment wiring is not declared in the inspected production Compose file |
| `server-release-signer` | Release signing image and tests | Deployment/invocation relationship is not verified in the inspected production Compose file |
| `server-physical-harness` | Rust offline physical-test harness | Test tool only; its own documentation describes no production consumers or remote hardware entry point |

### Chetap Print Client

| Component | Scope | Current operational note |
|---|---|---|
| `client-legacy-runtime` | Existing device runtime, installers and compatibility tests | Temporary broad compatibility boundary during incremental Rust migration |
| `client-rust-protocol` | Rust protocol crate | Preserves shared protocol contracts |
| `client-rust-store` | Rust client persistence crate | SQLite-backed local state |
| `client-hardware-acceptance` | Physical printer/scanner acceptance | Manual operator gate; never a generic CI command |

The Server and Client repositories each retain their own engineering rules. Chetap Ops does not add application source code to either product repository.

## Path matching and impact analysis

The API accepts a repository name and up to 500 changed paths at `POST /api/v1/components/impact`. It validates relative paths, finds direct component triggers, then follows dependency edges to include downstream consumers. The response separates source-affected components from upstream build/test prerequisites: `affected_components` contains the changed components and their consumers, while `required_components` contains dependencies needed to build or test them, in topological order.

- Exact file paths match only that file.
- Directory prefixes include descendants.
- The Client legacy-compatibility component deliberately uses a broad wildcard while migration coverage remains coarse.
- Any unmatched path or broad fallback forces Full validation for the repository rather than silently under-selecting tests.
- A change to a dependency includes its downstream consumers. For example, Server API changes include the Customer Portal, declared support components, the Client compatibility suite, and the Rust protocol crate because they depend on the shared API contract.
- Manual hardware gates are returned as manual requirements and are never converted into unattended CI jobs.

Impact analysis is rejected with HTTP 409 until the database catalog version and SHA-256 digest match the built-in manifest. Synchronize the catalog after changing its manifest.

## Declarative command policy

Build and profile entries are data, not an execution API. The validator rejects unsafe paths, unknown component keys, duplicate dependencies, dependency cycles, unsupported executable names, shell evaluation flags, Docker socket references, privileged Docker flags, excessive argument counts, and unbounded timeouts.

The current executable allow-list is deliberately narrow: `cargo`, `docker build`, `npm`, `python3`, `ruff`, and the reviewed Client local-test script through `bash`. Unknown subcommands and arbitrary scripts are rejected. This is a manifest validation boundary, not a sandbox. Before any runner can consume these entries, a later milestone must enforce:

- Commit-pinned checkout and trusted repository identity.
- Isolated ephemeral workspaces, credentials and network egress.
- CPU, memory, disk, PID, concurrency and runtime limits.
- A separate policy for untrusted PRs and forks.
- Cancellation, retries, durable job transitions and append-only audit.
- No production credentials or host Docker socket in untrusted jobs.

Do not invoke these command arrays from the API or Console. No job dispatch, runner polling, Docker execution, GitHub Check writing, deployment, or host mutation is implemented by this milestone.

## Synchronization and persistence

`POST /api/v1/components/sync` is limited to Owner, Admin and Operator. It validates the built-in manifest before writing, obtains a PostgreSQL advisory transaction lock, and persists repositories, components, dependency edges, manifest version and digest, plus an Audit event in one transaction.

Repeated synchronization is idempotent. Stale catalog-managed components are disabled; historical rows are retained. The API does not delete product repositories or source data.

The authenticated `GET /api/v1/components` returns the persisted catalog and dependency edges. It does not expose executable command arguments to ordinary readers.

## Verification

The isolated Compose smoke script covers:

- Authentication on component read and sync routes.
- Initial unsynchronized state and the impact-analysis 409 gate.
- Initial manifest synchronization and expected repository/component counts.
- Persisted dependencies and manual hardware classification.
- Quick impact propagation, unmatched-path Full fallback, and physical hardware Manual Gate output.
- Path traversal rejection.
- Repeat synchronization without duplicate repositories/components/dependency edges.

The current branch's expanded Component Catalog smoke and Rust/Console build still need to run on redlab before this milestone is considered validated. A software smoke result never substitutes for physical printer/scanner acceptance.


## Durable validation requests

The Job API consumes the current synchronized manifest and persists an impact-derived request pinned to a repository and commit SHA. It stores component keys and manual gates only; executable command arrays remain private declarative policy and are not returned by Job endpoints.

- `POST /api/v1/jobs` creates a request; pass a unique `Idempotency-Key` header.
- `GET /api/v1/jobs` lists visible requests; users without Operator/Admin/Owner role see only their own.
- `GET /api/v1/jobs/{job_id}` returns an allow-listed request summary and attempt history.
- `POST /api/v1/jobs/{job_id}/cancel` cancels queued work or records a cancellation request for running work.
- `POST /api/v1/jobs/{job_id}/retry` requeues a failed/expired job only when a terminal attempt exists and the bounded attempt limit is not exhausted.

The Job API persists and governs requests; newly created Jobs remain `execution_enabled: false` and Provider verification pending. The separate Runner protocol now provides Ed25519 identity enrollment, signed heartbeat, atomic claim, bounded per-Runner concurrency, short lease renewal/completion, expiry recovery and revocation. Claim returns a metadata-only validation plan and refuses normal Jobs until both execution gates are explicitly approved. No Runner process or command execution is part of this milestone.


## Runner protocol boundary

Runner inventory and enrollment are managed separately from the Host Agent. The Runner API uses an independent Ed25519 identity and exact-body sequence-protected signatures. Claim is atomic and returns only a commit/manifest validation plan and short lease; it never returns a command array.

See [RUNNER-PROTOCOL.md](RUNNER-PROTOCOL.md). The isolated smoke fixture explicitly marks only temporary test Jobs as provider-verified and execution-enabled to exercise claim/lease transitions. Normal Job creation never sets either flag.
