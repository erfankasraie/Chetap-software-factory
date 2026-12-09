# Chetap Software Factory — Architecture

## Goal
Turn an approved engineering request into an auditable, tested pull request. Production deployment remains human-approved.

## Initial scope
- `erfankasraie/Chetap-print-server`
- `erfankasraie/Chetap-print-client`
- Android repository onboarding is a later milestone.

## Components
1. **Control plane** — task intake, state transitions, policy and audit boundary.
2. **Orchestrator** — durable task queue, worker leases, retry limits and concurrency control.
3. **Runtime adapter** — invokes OpenMausBot initially; adapters must be replaceable.
4. **Context engine** — repository docs, architecture decisions, code ownership and task context.
5. **Model router** — cost strategy; provider fixed for the lifetime of a task run.
6. **GitHub adapter** — isolated branch/worktree, commits, PR and status collection.
7. **Quality gates** — tests, lint, dependency/security scans and independent review.
8. **Release controller** — staging first; production requires an explicit human approval.

## Task lifecycle
`queued -> planned -> in_progress -> in_review -> done`
A task may move to `blocked`, `failed` or `cancelled` where allowed. A failed task can be re-queued. Terminal states cannot be silently reopened.

## Worker protocol (implemented foundation)
- Worker authenticates with the factory API key and claims one task. In this milestone, `worker_id` is an attribution identifier, not a separate cryptographic identity.
- Claim returns a unique run ID, attempt number, task payload and expiring lease.
- Worker heartbeats extend the lease; only the claiming worker may complete that run.
- Expired leases are marked abandoned and the task is re-queued.
- Attempts are capped by policy; exhausted tasks are marked failed.
- Worker completion can move a task only to `in_review`, `blocked` or `failed`; it cannot self-approve a task as done. Late heartbeats/completions are rejected after cancellation.
- Before production use, replace the shared API key with per-worker credentials or signed workload identity.
- Task lifecycle events are recorded in an append-only audit-events table.

The queue uses database row locking with `SKIP LOCKED` where supported (PostgreSQL). SQLite is for local development and is not a multi-worker production queue.

## Safety invariants
- One isolated workspace and branch per task run (runtime adapter milestone).
- No shared mutable working tree between agents.
- Agents cannot approve their own changes.
- Merge requires successful required CI checks and policy approval.
- Production credentials are never mounted into agent workspaces.
- Production deployment is disabled until a separate release approval workflow exists.
- Every transition and external action must be auditable.

## Runtime integration contract
OpenMausBot is the first runtime adapter, not the orchestration source of truth. The factory owns task IDs, status, policy and audit history. The host-side worker invokes the documented OpenMausBot 0.1.195 headless CLI (`run --json --strict --send-id --export`), waits for the full delegated job, renews the factory lease, and maps the result to review/blocked/failed. Each factory task starts a separate OpenMausBot conversation; the task ID is the idempotency key. The worker must run as the same OS user as the signed-in OpenMausBot session. Factory API and GitHub credentials are removed from the child CLI environment. The configured bot must already have the required repository access; the worker does not create credentials or grant permissions.

## Model policy
Default strategy: `cost`. Provider selection: `fixed-per-task`. The chosen provider/model and budget must be recorded before execution; retries must not silently switch provider.

## Deployment
Local: SQLite and the FastAPI development server.
Server: PostgreSQL via Compose. Bind the API to loopback or a trusted reverse proxy, use a unique API key, back up PostgreSQL, and keep production deployment credentials outside the control plane until release controls are implemented.
