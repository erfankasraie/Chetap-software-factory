# Chetap Ops — Implementation Roadmap

## Foundation — delivered / current follow-ups
- [x] Establish product scope, architecture boundaries, Rust API and RTL Console.
- [x] PostgreSQL persistence, operator authentication, RBAC, audit and telemetry Host Agent.
- [x] Versioned Component Catalog, dependency graph, conservative changed-path analysis and Quick/Full declarations.
- [x] Durable commit-pinned Job requests and Runner identity/lease protocol (protocol only; no command execution).
- [x] Safe host deploy/update script for Chetap Ops itself (`scripts/deploy.sh`, PR #4).
- [ ] Run current post-review smoke validation on redlab and complete GitHub App installation.
- [ ] Commit/review npm and Cargo lockfiles.

## Milestone 2 — resource-aware local validation
- [x] Separate test impact from direct release impact in the component model.
- [x] Declare release-unit, shared-artifact, Compose service and release-path metadata for Chetap Print runtime components.
- [ ] Add PR discovery and exact head-SHA verification through the selected GitHub App.
- [ ] Implement a single local Executor service on the Chetap Ops host; default to one heavy job.
- [ ] Execute reviewed component Quick/Full profiles locally; no full sandbox, VM-per-PR or Kubernetes.
- [ ] Add systemd/cgroup CPU, RAM, disk, PID, IO and timeout budgets.
- [ ] Reuse Git mirrors, Cargo/npm/Python caches and BuildKit cache; report downloads/cache hit rate.
- [ ] Add cancellation, durable result summaries, bounded retries and GitHub Check reporting.
- [ ] Add a trust gate: only explicitly selected first-party repositories/PRs; never untrusted forks or production secrets.

## Milestone 3 — selected PR Preview
- [ ] Select an individual PR and pin preview to an exact immutable SHA.
- [ ] Build only direct release units requested for preview; keep downstream-only test consumers out of deploy targets.
- [ ] Support component-specific preview environment values with secret masking and no production secret inheritance.
- [ ] Start only selected Compose service(s); combine components only where contract compatibility requires it.
- [ ] Add logs, test evidence, resource usage, expiry, stop/sleep and cleanup.
- [ ] Rebuild only on relevant SHA/component changes; reuse verified artifacts.

## Milestone 4 — independent component release management
- [ ] Add immutable artifact storage and provenance keyed by digest.
- [ ] Persist a release manifest per runtime release unit and configuration identity.
- [ ] Promote an already-tested artifact without rebuilding it.
- [ ] Update/restart only the declared Compose service(s) for the selected release unit.
- [ ] Keep per-component history and previous known-good image digests.
- [ ] Implement component-scoped rollback and post-rollback health checks.
- [ ] Enforce migration compatibility, expand/contract policy, backup evidence and explicit approval for DB-affecting changes.

## Milestone 5 — operations maturity
- [ ] Backup inventory and restore drills.
- [ ] Host maintenance and workload draining.
- [ ] Notifications and scheduled maintenance.
- [ ] Dependency-aware service health and incident timeline.
- [ ] Capacity planning, cache eviction and bandwidth budgets.

## Release gates
- A test dependency is not automatically a production deployment target.
- No release from an unverified commit SHA or untrusted fork PR.
- No PR process receives production secrets or application data.
- No Docker socket is mounted into the Console or API.
- No promotion without immutable artifact identity, preflight, approval and audit.
- Rollback is service-scoped; database rollback is a separate recovery workflow.
- Missing telemetry means unknown, never healthy.
