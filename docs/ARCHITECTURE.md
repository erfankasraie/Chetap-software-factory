# Chetap Ops — Architecture

## System shape

Chetap Ops is a self-hosted control plane with a resource-aware local execution capability.

```
Browser
  |
Ops Console (Next.js, RTL)
  |
Ops API (Rust) -------- GitHub App (selected repos, PRs, exact SHAs)
  |
PostgreSQL (jobs, component map, artifacts, releases, audit)
  |
Local Scheduler / Resource Manager
  |
Local Executor (restricted OS identity, one heavy job by default)
  |                 |                    |
Component tests   Build/cache layer   Compose service adapter
  |                 |                    |
Local reports     Immutable artifacts  Preview / Promote / Rollback

Host Agent (separate identity) -> host telemetry only
```

## Components

### Ops Console
- Next.js App Router, TypeScript, responsive RTL Persian interface.
- Calls the Ops API; it never holds infrastructure credentials.
- Distinguishes live, stale, demo and disconnected data.
- Shows selected PRs, exact SHAs, component test impact and direct release units separately.

### Ops API
- Rust service for authentication, authorization, orchestration, audit and read models.
- Exposes typed operations, not arbitrary shell or Docker commands.
- Pins every validation and release decision to a repository identity and immutable commit SHA.
- Records actor, target, scope, preconditions, approval, outcome and correlation ID.

### Local Scheduler and Executor
- Runs on the selected Chetap Ops host; it is not a fleet of disposable VMs or a sandbox platform.
- Defaults to one active heavy job; concurrency is configurable only within measured host capacity.
- Executes reviewed manifest profiles for selected repositories and PRs under a restricted OS account.
- Applies CPU, memory, process, disk and wall-clock budgets using systemd/cgroups.
- Uses persistent Git mirrors, Cargo/npm/Python caches and BuildKit cache mounts to minimize repeated downloads and builds.
- Does not expose a terminal or arbitrary command API to the browser.
- Does not receive production secrets, database credentials, signing keys or Host Agent private keys.
- Requires an explicit trust policy for selected repository PRs; untrusted forks are not eligible for host execution.

The existing telemetry Host Agent remains separate. It reports host metrics and does not receive execution jobs.

### Component Impact and Release Units
- Test impact follows the dependency graph: directly changed components, downstream contract consumers and upstream build/test prerequisites.
- Release impact is calculated separately from direct changed paths and each component's `delivery.release_paths`.
- A service included because of a shared API contract may need tests without needing a deployment.
- Components embedded in one image share a release unit. Services sharing an image but running as separate Compose services can be restarted independently.
- Compose files, service names and profiles are explicit manifest metadata, not inferred from arbitrary shell strings.

### GitHub Connector
- Use a dedicated least-privilege GitHub App.
- Discover only explicitly installed repositories and selected PR metadata/content.
- Verify repository identity and exact head SHA before creating a validation request.
- Never treat a branch name as an immutable build target.
- Keep provider credentials in the API/connector boundary; do not pass installation tokens into test processes.

### Artifact and cache layer
- Artifacts are immutable and addressed by digest.
- Reuse local BuildKit and language-package caches; enforce cache size/retention budgets.
- Store metadata, digests and provenance in PostgreSQL; keep large artifacts outside the database.
- Do not rebuild an existing verified artifact merely to promote it to another environment.
- Retain current and previous known-good artifacts for each release unit.

### Preview and production delivery
- Build only components selected by the PR impact and explicit preview request.
- Preview configuration is separate from production configuration and contains no production secrets.
- A preview may contain one or more component services if contract compatibility requires a combined view.
- Promotion selects an already-tested immutable artifact for a specific release unit.
- Rollback restores the previous image digest for that unit; it does not imply rolling back a database migration or unrelated service.
- Restart only the declared Compose services. Never run a whole-stack `up` for a single-component promotion.

## State boundaries

PostgreSQL is the durable source of truth for hosts, agents, repositories, components, jobs, attempts, previews, artifacts, release manifests, approvals and audit events.

Redis is optional ephemeral coordination/cache, never the only copy of durable job or release state.

## Domain invariants

1. Every test, preview and artifact is bound to an immutable repository commit SHA.
2. A new PR commit invalidates prior validation evidence and approval for the old SHA.
3. Test dependency expansion never silently expands the production release target.
4. A release manifest records component, release-unit, artifact digest, config identity, migration requirements, checks and approval.
5. Rollback is scoped to one release unit and a retained known-good image digest.
6. Database migrations are assessed separately using forward/expand-contract compatibility and backup safeguards.
7. Missing heartbeat or metrics mean unknown, never healthy.
8. Every privileged operation has actor, scope, preflight, audit event and reported outcome.

## Initial deployment topology

Run one Ops Console, one Rust Ops API and PostgreSQL; Redis remains optional. Install the local Executor as a separately managed host service under its own restricted identity. Keep Host Agent telemetry separate. Do not mount the Docker socket into the API or Console.
