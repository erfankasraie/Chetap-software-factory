# Roadmap

## M0 — Foundation
- [x] FastAPI control plane and guarded task lifecycle
- [x] Durable worker leases, retries and audit events
- [x] SQLite development and PostgreSQL production schemas

## M1 — Local-first quality and delivery metadata
- [x] Local validation report API with command, exit code, duration and redacted output tail
- [x] Require passing local checks before a worker can complete a task into review
- [x] Persist task branch, commit SHA and draft PR URL on each run
- [x] OpenMausBot worker requires machine-readable local validation evidence
- [x] GitHub Actions is manual-only; no push or PR workflow triggers
- [x] Local Factory quality-gate runner with private report output
- [ ] Run the local quality-gate script on the Chetap host and verify results

## M2 — Factory-owned GitHub integration and approval
- [x] Read-only GitHub PR/review synchronizer using a Factory API-only credential
- [x] Validate PR repository, base branch, head branch and commit against the task record
- [x] Persist PR state, draft state, review state and sync timestamp
- [x] Separate human approval credential and immutable approval record bound to commit SHA
- [x] Require passing local gate and human approval before marking work done
- [ ] Configure a production GitHub App installation credential and validate live access
- [ ] Add idempotent scheduled PR reconciliation

## M3 — Agent runtime and isolation
- [x] OpenMausBot host-side worker adapter and per-attempt export directories
- [ ] Enforce isolated OS/container workspace per task (currently the agent is instructed to create a fresh worktree, but OS isolation is not enforced)
- [x] Add separate OpenMausBot reviewer target and structured review report
- [x] Require independent local checks and reviewer approval before entering review
- [ ] Verify reviewer workspace is OS/container isolated from implementer
- [ ] Add per-worker identity stronger than the shared Factory API key
- [ ] Record model/provider selection, token usage and cost budgets per run

## M4 — Quality and release controls
- [ ] Reusable local test/lint/security profiles for both Chetap Print repositories
- [ ] Staging smoke tests
- [ ] Production release approval and immutable audit trail
- [ ] Rollback and post-deploy health checks

## M5 — Operations
- [ ] Dashboard, OpenTelemetry, alerting, backups and disaster recovery

## Release boundary

The local validation report is agent-attested evidence, not cryptographic proof. The first rollout remains single-worker and must not be used for unattended production changes until per-task isolation and independent reviewer verification are enforced. See the Local Quality Gate and Test Plan documents.
