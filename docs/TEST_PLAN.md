# Chetap Software Factory — Test Plan

## 1. Local-first gate (default)

All task-specific tests run on the worker's local, isolated workspace before any push or PR. The agent inspects the target repository's engineering instructions and CI definitions, runs focused tests and required full tests/lint/type-check/security/build commands locally, and reports each command, exit code, duration and a short redacted output tail. A task cannot enter in_review unless every reported local check has exit code 0. No GitHub Actions run or test artifact upload is permitted as part of this default gate.

The implementation report is agent-attested, not cryptographic proof. A separate reviewer bot now independently inspects the exact commit and runs its own local checks before the task can enter review. OS-level isolation is still required for stronger trust.

For the Factory repository itself:

    pip install -e ".[dev]"
    python scripts/local_quality_gate.py

Use --docker to start a temporary local PostgreSQL 16 container, run its migration/tests, validate Compose and build the Docker image. Set FACTORY_TEST_POSTGRES_URL to use an existing disposable PostgreSQL database instead.

## 2. GitHub Actions fallback

The workflow is workflow_dispatch only. It never runs automatically on push or pull request. Manual use is an explicit exception to the local-only policy and must be requested by a human.

## 3. API test coverage

- Task lifecycle, allowlist and audit history.
- Worker ownership, heartbeat, completion and cancellation races.
- Lease expiry, recovery and retry exhaustion.
- Local validation report persistence and failed-check rejection.
- No transition to review without a passing local report.
- OpenMausBot report parsing, prompt scope and secret filtering.
- Independent reviewer report validation and rejection of failed reviewer checks.
- Separate commit-bound human approval and rejection of placeholder approval credentials.
- PostgreSQL concurrent claims.
- Read-only GitHub PR sync, task/commit/branch/base binding and human approval credential enforcement.
- Commit-bound human approval before marking a task done.

## 4. Live host acceptance

1. Run openmausbot doctor --json as the signed-in Linux user.
2. Start the Factory API and one worker.
3. Submit a disposable task to an allowlisted repository.
4. Confirm the implementation agent runs all repository-required checks locally before push.
5. Confirm the separate reviewer bot inspects the exact commit and runs its own local checks.
6. Confirm the Factory blocks in_review unless both local gates pass.
7. Confirm local reports appear in Factory run details and the Factory repository's GitHub Actions workflow is not triggered.
8. Confirm draft PR metadata can be synced using the API-only read token.
9. Verify a failed or missing local report or reviewer decision prevents in_review.
10. Verify done requires separate human approval bound to the exact commit.
11. Verify cancellation, lease recovery and API authentication.

## 5. Release boundary

Automated tests previously passed on SQLite and PostgreSQL. The latest local-validation changes must be run through scripts/local_quality_gate.py before merging. Live OpenMausBot implementation/reviewer execution and per-task OS/container isolation remain pending. Read-only GitHub PR sync is implemented but needs a live installation-token test.
