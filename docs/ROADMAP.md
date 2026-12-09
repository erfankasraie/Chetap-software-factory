# Roadmap

## M0 — Foundation
- [x] Repository initialized
- [x] FastAPI control-plane skeleton
- [x] Persistent task records and guarded state transitions
- [x] Policy endpoint and container baseline
- [ ] CI verified on GitHub Actions

## M1 — Orchestration
- [ ] Durable worker/queue and concurrency limits
- [ ] Run records, append-only audit events and idempotency
- [ ] Retry policy, cancellation and timeout handling
- [ ] Task decomposition and dependency graph

## M2 — GitHub integration
- [ ] GitHub App or least-privilege token
- [ ] Repository allowlist
- [ ] Per-task branch/worktree and cleanup
- [ ] PR creation, check collection and review summaries

## M3 — Agent runtime
- [ ] Verify OpenMausBot 0.1.195 supported invocation interface
- [ ] Implement runtime adapter and callback/webhook contract
- [ ] Private isolated desktop/workspace per task
- [ ] Agent role templates and independent reviewer

## M4 — Quality and release
- [ ] Reusable test/lint/security gate profiles per repository
- [ ] Staging deployment and smoke tests
- [ ] Human approval record for production
- [ ] Rollback and post-deploy health checks

## M5 — Operations
- [ ] Web dashboard
- [ ] OpenTelemetry metrics, traces and structured logs
- [ ] Cost and token budgets per task/model/provider
- [ ] Alerting, backups and disaster recovery
