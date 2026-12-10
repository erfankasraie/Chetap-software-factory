# Roadmap

## M0 — Foundation
- [x] Repository initialized
- [x] FastAPI control-plane skeleton
- [x] Persistent task records and guarded state transitions
- [x] Container baseline and initial CI workflow

## M1 — Durable orchestration and test readiness
- [x] Worker claim/heartbeat/complete protocol
- [x] Expiring worker leases and abandoned-run recovery
- [x] Bounded task retry attempts
- [x] Append-only task audit events
- [x] Initial repository allowlist
- [x] Production API-key enforcement on protected endpoints
- [x] Worker configuration and runtime/API preflight validation
- [x] Alembic schema migrations for SQLite and PostgreSQL
- [x] PostgreSQL row-locking integration test for concurrent claims
- [x] CI runs lint, migrations and tests against SQLite and PostgreSQL
- [x] Lease expiry, retry exhaustion, cancellation and worker-ownership tests

## M2 — GitHub integration (required before full end-to-end acceptance)
- [ ] Define and implement a least-privilege GitHub App or token integration owned by the Factory
- [ ] Persist task branch, commit and pull-request references
- [ ] Collect PR checks and review summaries
- [ ] Enforce required checks before a task can be marked done
- [ ] Reconcile duplicate/retried PR creation idempotently

## M3 — Agent runtime and isolation
- [x] Verify OpenMausBot 0.1.195 headless CLI interface
- [x] Implement host-side OpenMausBot CLI worker adapter
- [x] Separate OpenMausBot conversations and export directories per task attempt
- [ ] Enforce isolated OS/container workspace per task (not prompt-only)
- [ ] Add callback/webhook contract and richer runtime event ingestion
- [ ] Add agent role templates and independent reviewer
- [ ] Record model/provider selection, token usage and cost budgets per run
- [ ] Add worker identity stronger than the shared Factory API key

## M4 — Quality and release controls
- [ ] Reusable test/lint/security gate profiles per repository
- [ ] Independent review and required-check policy enforcement
- [ ] Staging deployment and smoke tests
- [ ] Human approval identity and immutable approval record for production
- [ ] Rollback and post-deploy health checks

## M5 — Operations (can follow the first controlled pilot)
- [ ] Web dashboard
- [ ] OpenTelemetry metrics, traces and structured logs
- [ ] Alerting, backups and disaster recovery

## Test-readiness boundary
The automated database/control-plane suite is now green on SQLite and PostgreSQL. The Factory is not yet ready for an unattended production pilot: Factory-owned GitHub integration, enforced task workspace isolation, independent review and auditable human approval remain open. See [Test Plan](TEST_PLAN.md) for the automated and live acceptance gates.
