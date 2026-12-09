# Roadmap

## M0 — Foundation
- [x] Repository initialized
- [x] FastAPI control-plane skeleton
- [x] Persistent task records and guarded state transitions
- [x] Container baseline and initial CI workflow

## M1 — Durable orchestration foundation
- [x] Worker claim/heartbeat/complete protocol
- [x] Expiring worker leases and abandoned-run recovery
- [x] Bounded task retry attempts
- [x] Append-only task audit events
- [x] Initial repository allowlist
- [x] Verify CI on GitHub Actions
- [ ] Add PostgreSQL concurrency integration tests

## M2 — GitHub integration
- [ ] GitHub App or least-privilege token
- [ ] Per-task branch/worktree and cleanup
- [ ] PR creation, check collection and review summaries
- [ ] Enforce required checks before review completion

## M3 — Agent runtime
- [x] Verify OpenMausBot 0.1.195 headless CLI interface
- [x] Implement host-side OpenMausBot CLI worker adapter
- [ ] Add callback/webhook contract and richer runtime event ingestion
- [ ] Private isolated desktop/workspace per task
- [ ] Agent role templates and independent reviewer
- [ ] Record model/provider selection and token/cost budgets per run

## M4 — Quality and release
- [ ] Reusable test/lint/security gate profiles per repository
- [ ] Staging deployment and smoke tests
- [ ] Human approval record for production
- [ ] Rollback and post-deploy health checks

## M5 — Operations
- [ ] Web dashboard
- [ ] OpenTelemetry metrics, traces and structured logs
- [ ] Alerting, backups and disaster recovery
