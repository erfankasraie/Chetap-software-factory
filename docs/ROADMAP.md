# Chetap Ops — Implementation Roadmap

## Foundation — in review
- [x] Establish product scope and architecture boundaries.
- [x] Create the first RTL operations console shell.
- [x] Bootstrap the Rust API and isolated Compose topology.
- [x] Validate the real local Compose smoke test on redlab.
- [x] Run the latest login-throttling + Rust Host Agent Compose smoke test on redlab (user-reported success, 2027-01-01).
- [ ] Run the manual hosted quality workflow for the exact branch head.
- [ ] Commit and review npm and Cargo lockfiles.

## Milestone 1 — persistence, identity and host inventory
- [x] Add PostgreSQL schema for users, roles, sessions, hosts, agents, one-time enrolment tokens, repositories, components, jobs, attempts, and audit events.
- [x] Seed the initial role vocabulary.
- [x] Connect API readiness and inventory counts to PostgreSQL.
- [x] Implement one-time Owner bootstrap, Argon2 password login, normalized-identity login throttling, hashed session tokens, logout/revocation, and authenticated identity.
- [x] Implement one-time Host Agent enrollment and Ed25519-signed sequence-protected heartbeat protocol.
- [x] Connect the Console to authenticated API sessions, live host inventory, and optional read-only GitHub repository metadata; keep Preview/Release data disconnected.
- [x] Expose a role-gated, read-only Audit API and render allow-listed recent events in the authenticated Console.
- [x] Implement the initial Rust Host Agent binary with HTTPS-only remote enrollment, local Ed25519 key storage, signed heartbeat delivery, and no remote-command capability.
- [ ] Run the expanded GitHub-inventory + Host Agent Compose smoke test on redlab and run the manual hosted quality workflow for the exact branch head.
- [x] Implement optional GitHub App authentication, bounded read-only installation repository sync, PostgreSQL inventory reconciliation, Audit event, and authenticated Console inventory page.
- [ ] Install/configure the GitHub App with Metadata: Read-only and validate a real installation sync.

## Milestone 2 — CI execution plane
- [ ] Component manifest and dependency graph for Chetap Print Server and Client.
- [ ] Durable job lifecycle, cancellation, retries, and concurrency limits.
- [ ] Isolated runner provisioning with CPU, memory, storage, and network quotas.
- [ ] Quick/Full/Integration test profiles.
- [ ] GitHub Check Runs and commit-pinned result reporting.
- [ ] Local OCI registry, BuildKit cache, dependency cache, and bandwidth reporting.

## Milestone 3 — Preview & Review Center
- [ ] PR discovery and immutable SHA pinning.
- [ ] Component impact analysis and combined-preview decision.
- [ ] Isolated runtime and test-only data.
- [ ] Cloudflare Tunnel route, DNS, Access application, and policy lifecycle.
- [ ] Logs, build evidence, resource usage, expiry, sleep, and cleanup.
- [ ] Rebuild on commit update and approval invalidation.
- [ ] Mobile review, visual regression, and review notes.

## Milestone 4 — release management
- [ ] Immutable artifact registry and provenance.
- [ ] Release manifest and environment promotion.
- [ ] Preflight approvals and post-deploy smoke tests.
- [ ] Safe rollback for application artifacts/configuration.
- [ ] Migration compatibility and backup safeguards.

## Milestone 5 — operations maturity
- [ ] Backup inventory and restore drills.
- [ ] Host maintenance and workload draining.
- [ ] Notifications and scheduled maintenance.
- [ ] Dependency-aware service health and incident timeline.
- [ ] Capacity planning, cache policies, and bandwidth budgets.

## Release gates
- Never ship live-looking fake telemetry.
- No preview without enforced Access and network isolation.
- No production deployment from an untrusted fork PR.
- No privileged host action without typed authorization and audit.
- No release without immutable artifact references and rollback assessment.
- A green health endpoint is not proof that the system is operational.
