# Architecture

## Control plane

FastAPI owns task intake, repository allowlisting, guarded lifecycle transitions, worker leases, retry policy and append-only audit events. SQLite is intended for local development; PostgreSQL is the production queue database. Alembic manages schema migrations.

## Worker runtime

The host-side worker starts an OpenMausBot headless CLI session for each task. It runs under the same OS user as the authenticated OpenMausBot session. Each attempt receives a separate conversation/export directory. The worker does not pass Factory or GitHub credentials into the agent child process.

## Local-first quality gate

The agent discovers and executes the target repository's required test/lint/type-check/security/build commands inside its task-local workspace. It sends a structured summary to the Factory API; the API stores the checks and refuses in_review completion unless all reported exit codes are zero. Local logs and artifacts stay on the worker machine and are not uploaded to GitHub. GitHub Actions is manual-only.

The report is an agent attestation. It is not proof against a malicious or compromised agent. A distinct OpenMausBot reviewer now inspects the exact branch/commit and runs its own local checks before the task can enter review. The reviewer bot is separate by configuration, but OS/container-enforced per-task workspace isolation is still not implemented.

## Delivery metadata

Each TaskRun can persist its local validation report, branch, commit SHA and pull-request URL. Factory-owned GitHub integration uses an optional read-only installation token in the API container only. It validates PR repository, base branch, head branch and commit before storing PR/review metadata; it never uploads local tests or artifacts. The token is never passed to the OpenMausBot process.

## Safety boundaries

- Repository allowlist is limited to the Chetap Print server and client.
- Initial deployment is single-worker.
- Worker can report in_review, blocked or failed; it cannot approve work as done.
- Agents must not merge, deploy, alter branch protection or access production data.
- Marking a task done requires a separate human approval credential and an approval record bound to the exact commit SHA. Independent reviewer verification and production release approval remain separate controls.
