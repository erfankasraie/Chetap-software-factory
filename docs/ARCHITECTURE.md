# Chetap Software Factory — Target Architecture

## System shape

Chetap Software Factory is a local-first application with one shared Rust Core. Desktop, CLI, and the local web console are clients of that Core. The local machine is the default control plane and execution plane.

```text
       Tauri Desktop        CLI       Local Web Console
              \\             |              /
               \\            |             /
                    Rust Core
                       |
       +---------------+----------------+
       |               |                |
  Project/Git      Manifest &       Local State
  Registry         Impact Engine    SQLite
       |               |                |
       +---------------+----------------+
                       |
              Local Execution Engine
                /              \\
        Native Processes     Optional OCI
        Build / Test         Docker / Podman
                \\              /
                 Preview Runtime
                       |
               Artifact & Release
                  Store
                       |
                Deploy Orchestrator
                 /             \\
          Local Targets      Remote Targets
                              SSH / Broker

       Optional Provider Adapters: GitHub, Cloudflare,
       GitLab, registries, notification providers
```

## Architectural rules

1. The Rust Core owns domain rules, orchestration, policy checks, and persistence.
2. Desktop, CLI, and web UI must not implement separate versions of business logic.
3. Core workflows must function with no provider credentials and no network connection, except workflows that inherently need a remote target.
4. SQLite is the default durable store for a single-user installation. PostgreSQL is not required.
5. Native process execution is the baseline. Docker/Podman are optional execution backends.
6. The local service binds to loopback by default. LAN or public access is explicit, authenticated, and disabled by default.
7. Remote deployment is an adapter and must not be a prerequisite for local use.
8. Artifacts are immutable and content-addressed. Promotion references the same digest.
9. Repository manifests describe validation intent but do not authorize arbitrary commands.
10. Every privileged operation has typed inputs, preconditions, authorization, audit evidence, and an explicit outcome.

## Rust workspace target

### `factory-core`
Shared application/domain services, project registry, orchestration, policy model, event model, and interfaces.

### `factory-cli`
CLI adapter over `factory-core`. No independent business rules.

### `factory-local-service`
Loopback HTTP/WebSocket service used by Desktop and browser clients. It owns no duplicate domain logic.

### `factory-manifest`
Existing safe parser, schema and semantic validation, workspace path checks, dependency graph, contract registry, and canonical digest. Preserve and evolve this crate.

### `factory-execution`
Local process supervisor, cancellation, timeouts, resource policy, structured logs, and execution backend interface.

### `factory-artifact`
Content-addressed artifact store, digest verification, release manifest, retention, and optional signing.

### `factory-deploy`
Typed deployment plans, target adapters, preflight, activation, health verification, promotion, and rollback.

### `factory-provider-github` / `factory-provider-cloudflare`
Optional provider adapters. Provider SDKs and credentials must not leak into the core domain model.

### Existing transitional crates
- `ops-api`: refactor its reusable typed API, auth, audit, and policy foundations into the local service; remove mandatory remote-control-plane assumptions.
- `ops-agent`: do not require it for local execution. Reassess it as a constrained remote deployment endpoint only if SSH-only deployment cannot meet a documented requirement.
- Runner protocol: preserve useful lease, identity, and bounded-execution lessons, but do not make remote runners part of the product's normal execution path.

## Persistence and filesystem layout

Use SQLite for local durable metadata and migrations. Keep source repositories untouched unless the user opts into repository-owned configuration.

A platform-appropriate data directory contains:
- database and schema migrations;
- content-addressed artifact objects;
- execution logs and evidence;
- preview metadata and temporary runtime state;
- encrypted or OS-backed credential references;
- backups and diagnostic bundles.

Large artifacts and logs live in the filesystem/object store; SQLite stores metadata, indexes, digests, and lifecycle state.

## Execution model

- Resolve the project root and validate all paths against it.
- Resolve commands only from validated profiles and explicit user-approved configuration.
- Never evaluate shell strings assembled from manifest data.
- Prefer argument-vector process spawning with explicit working directory and environment.
- Apply timeouts, cancellation, output limits, concurrency controls, and resource limits where supported.
- Redact secrets from logs and child-process diagnostics.
- For untrusted code, offer an isolated Docker/Podman backend when available and clearly state that native execution is not a security sandbox.
- Do not mount the Docker socket or sensitive host directories into untrusted build containers.
- Treat a local user's explicit execution approval as permission to run code, not as proof that code is safe.

## Git and commit evidence

- Every validation run records repository identity, working-tree state, branch, exact commit SHA, and whether uncommitted changes were included.
- Evidence for a dirty working tree must include a stable diff/content digest or be marked non-reproducible.
- Provider operations are optional and use least-privilege credentials.
- A new commit invalidates prior commit-specific validation and review approval.

## Provider connections and credentials

The Integrations experience is implemented by Rust provider adapters behind Core-owned interfaces. See [Provider Connections](PROVIDER-CONNECTIONS.md) for the accepted GitHub and Cloudflare connection flows.

- GitHub uses a Chetap-owned GitHub App with Device Flow for local desktop/CLI authorization; users then select App installations and repositories.
- Cloudflare uses OAuth Authorization Code with PKCE and the exact pre-registered loopback callback URI. The current implementation uses a fixed local callback port; HTTP loopback acceptance by Cloudflare remains a release gate. A narrowly scoped API-token fallback is not part of the current Integrations Console flow.
- Public client IDs may be shipped in the application; client secrets and private signing keys must never be embedded in desktop binaries.
- Access/refresh tokens and API tokens live in the OS credential manager. SQLite stores opaque references and non-secret metadata only.
- The local service performs token exchange, refresh, revocation, and provider API calls. The UI never receives raw credentials.
- Connections grant capabilities, not blanket permission to act. Writes remain explicit and auditable.
- Provider credentials are never inherited by untrusted build/test subprocesses.

## Artifact and release invariants

1. Artifact bytes are immutable after creation.
2. Every artifact has a cryptographic content digest.
3. Release metadata binds artifact digest to source revision and validation evidence.
4. Deployment verifies the digest after transfer.
5. Promotion reuses the same artifact digest; no implicit rebuild.
6. Retention protects active and rollback-target artifacts.
7. Configuration and database migration compatibility are tracked separately from application bytes.
8. A rollback is allowed only when the target artifact and required configuration are retained and compatible.

## Remote deployment trust boundary

- SSH credentials remain on the user's machine and are never stored in repository files.
- Prefer a dedicated unprivileged account and constrained commands or a small deployment broker.
- Remote endpoint validates signed release metadata, artifact digest, target identity, expiry, and allowed operation.
- No general-purpose public shell endpoint is introduced.
- Production promotion requires an explicit confirmation and records target, actor, artifact, preflight, and outcome.
- The remote target must retain the previous known-good release until the new version passes health checks.
- Database migration rollback is a separate recovery procedure.

## Network and provider integrations

- GitHub and Cloudflare are optional adapters.
- Local Git, build, test, and preview workflows must not call provider APIs unless the user requests a provider operation.
- Cloudflare Tunnel and Access are optional for authenticated preview sharing; local preview is the default.
- Provider outages must not prevent offline local development.

## Migration from the previous Chetap Ops foundation

The existing Console, Ops API, Host Agent, PostgreSQL/Redis Compose setup, and Runner protocol are not the target runtime architecture.

Migration strategy:
1. Preserve and test the existing Manifest crate and domain rules.
2. Extract reusable typed API, auth, audit, and policy code into the shared Rust Core where appropriate.
3. Introduce SQLite-backed local state and local service.
4. Implement native local execution before any remote runner or agent work.
5. Rework the Console as a local client and add CLI access to the same Core.
6. Add artifact/release primitives before deployment.
7. Add SSH and provider adapters only after local release verification works end to end.
8. Retire obsolete central-control-plane and mandatory-runner assumptions only after equivalent local workflows are tested.

## Quality gates

- Core tests cover domain invariants without network access.
- CLI and UI integration tests exercise the same Core interfaces.
- Offline tests verify that provider-free workflows do not attempt network access.
- Security tests cover path traversal, command injection, secret redaction, untrusted manifests, cancellation, timeouts, and artifact tampering.
- Deployment tests use disposable local/SSH fixtures and never production by default.
