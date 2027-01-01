# Chetap Ops — Implementation Roadmap

## Foundation — validation pending
- [x] Establish product scope and architecture boundaries.
- [x] Create the first RTL operations console shell.
- [x] Add demo views for overview, previews, releases, and infrastructure.
- [x] Bootstrap a Rust API with explicit liveness, readiness, and disconnected integration state.
- [x] Add a manual quality workflow for format, test, lint, type-check, and build validation.
- [x] Add local Compose topology for console, API, PostgreSQL, and optional Redis.
- [x] Add an isolated Compose smoke-test script for Console, API, PostgreSQL, Redis, and bootstrap safety invariants.
- [ ] Commit and review npm and Cargo lockfiles for repeatable dependency resolution.
- [ ] Execute the first manual quality workflow and local Compose smoke test.

## Milestone 1 — identity and inventory
- GitHub App installation and repository inventory.
- User identity, RBAC, session security, and audit foundation.
- Host and Agent registration with one-time enrolment credentials.
- Signed heartbeats and telemetry freshness.
- Read-only service/container inventory; no deploy or host mutation privileges yet.

## Milestone 2 — CI execution plane
- Component manifest and dependency graph.
- Durable job lifecycle, cancellation, retries, and concurrency limits.
- Isolated runner provisioning with CPU, memory, storage, and network quotas.
- Quick/Full/Integration test profiles.
- GitHub Check Runs and commit-pinned result reporting.
- Local OCI registry, BuildKit cache, dependency cache, and bandwidth reporting.

## Milestone 3 — Preview & Review Center
- PR discovery and immutable SHA pinning.
- Component impact analysis and combined-preview decision.
- Isolated runtime and test-only data.
- Cloudflare Tunnel route, DNS, Access application, and policy lifecycle.
- Logs, build evidence, resource usage, expiry, sleep, and cleanup.
- Rebuild on commit update and approval invalidation.
- Mobile review, visual regression, and review notes.

## Milestone 4 — release management
- Immutable artifact registry and provenance.
- Release manifest and environment promotion.
- Preflight approvals and post-deploy smoke tests.
- Safe rollback for application artifacts/configuration.
- Migration compatibility and backup safeguards.

## Milestone 5 — operations maturity
- Backup inventory and restore drills.
- Host maintenance and workload draining.
- Notifications and scheduled maintenance.
- Dependency-aware service health and incident timeline.
- Capacity planning, cache policies, and bandwidth budgets.

## Release gates
- Never ship live-looking fake telemetry.
- No preview without enforced Access and network isolation.
- No production deployment from an untrusted fork PR.
- No privileged host action without typed authorization and audit.
- No release without immutable artifact references and rollback assessment.
- A green health endpoint is not proof that the system is operational.
