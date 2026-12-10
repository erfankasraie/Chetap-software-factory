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

## M2 — Factory-owned GitHub integration
- [ ] Configure a least-privilege GitHub App installation credential for the Factory API only
- [ ] Fetch PR metadata and review state server-side without exposing credentials to agents
- [ ] Persist and reconcile PR/check status idempotently
- [ ] Enforce branch/repository ownership and allowed PR base branches
- [ ] Require successful local gate and authenticated human approval before marking work done

## M3 — Agent runtime and isolation
- [x] OpenMausBot host-side worker adapter and per-attempt export directories
- [ ] Enforce isolated OS/container workspace per task (not prompt-only)
- [ ] Add independent reviewer target and reviewer result record
- [ ] Verify local test report independently in reviewer workspace
- [ ] Add per-worker identity stronger than the shared Factory API key
- [ ] Record model/provider selection, token usage and cost budgets per run

## M4 — Quality and release controls
- [ ] Reusable local test/lint/security profiles for both Chetap Print repositories
- [ ] Staging smoke tests
- [ ] Authenticated human approval identity and immutable approval record
- [ ] Rollback and post-deploy health checks

## M5 — Operations
- [ ] Dashboard, OpenTelemetry, alerting, backups and disaster recovery

## Release boundary

The local validation report is agent-attested evidence, not cryptographic proof. The first rollout remains single-worker and must not be used for unattended production changes until per-task isolation, independent reviewer verification and human approval are enforced. See the Local Quality Gate and Test Plan documents.
