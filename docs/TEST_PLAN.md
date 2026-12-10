# Chetap Software Factory — Test Plan

## 1. Automated CI gate

Every push and pull request runs one combined workflow:

1. SHA-256-aware repository checkout.
2. Python 3.12 dependency installation.
3. Ruff lint.
4. Alembic migration from an empty SQLite database.
5. Full pytest suite against SQLite.
6. Alembic migration from an empty PostgreSQL 16 database.
7. Full pytest suite against PostgreSQL, including concurrent worker-claim locking.

The suite covers:
- Task creation, allowlist enforcement and guarded state transitions.
- Worker claim, ownership, heartbeat and completion.
- Cancellation races and rejection of late worker updates.
- Expired lease recovery, retry attempt increments and retry exhaustion.
- Audit event creation.
- Production API-key enforcement on protected endpoints.
- OpenMausBot prompt scope, result classification and credential filtering.
- Worker environment validation.
- Concurrent PostgreSQL claims: two workers must not receive the same queued task.

## 2. Live host acceptance gate

Run only after CI is green. Use a disposable task and a non-production branch.

### API and worker preflight

1. Start the Factory API and PostgreSQL stack with a unique API key.
2. Run `openmausbot doctor --json` as the Linux user that owns the signed-in OpenMausBot session.
3. Configure the worker environment file with mode `0600`; do not commit it.
4. Run `chetap-factory-worker --check`. This checks the OpenMausBot runtime, Factory health endpoint and authenticated Factory policy endpoint.
5. Start exactly one worker for the first live run.

### End-to-end task

1. Submit a canary task to one of the two allowlisted Chetap Print repositories.
2. Confirm the task enters `in_progress`, a run is created and its attempt number is 1.
3. Confirm the worker starts a separate OpenMausBot conversation and creates a per-attempt export directory.
4. Confirm heartbeats extend the lease while the CLI is active.
5. Confirm the agent changes only the requested repository, runs the repository checks and reports exact outcomes.
6. Confirm a draft PR is reported when GitHub access permits it.
7. Confirm the Factory records the run summary and moves the task to `in_review`, `blocked` or `failed`—never directly to `done`.
8. Confirm task events and run history are queryable through the protected API.

### Safety and recovery checks

- Cancel a running canary task and verify late heartbeat/completion calls are rejected.
- Expire a disposable run lease and verify the next claim abandons the old run and increments the attempt.
- Verify retry exhaustion marks the task failed.
- Verify an invalid API key cannot access protected endpoints.
- Verify the agent process does not inherit Factory or GitHub token environment variables.
- Verify no merge, deployment or production access occurs.

## 3. Current status and release boundary

- Automated CI: green on SQLite and PostgreSQL at the latest validated branch commit.
- Live OpenMausBot host test: pending; requires the user's Chetap host and configured bot session.
- Factory-owned GitHub check collection, enforced per-task OS/container isolation, independent reviewer and authenticated human approval: not yet implemented.

Do not treat the CI result as production readiness. Keep the PR in draft until the live host acceptance gate and remaining M2–M4 controls are complete.
