# Quickstart

## Local development

Requires Python 3.12+.

```bash
python -m venv .venv
source .venv/bin/activate
pip install -e ".[dev]"
cp .env.example .env
alembic upgrade head
uvicorn apps.control_plane.factory.main:app --reload --port 8780
```

OpenAPI docs: http://127.0.0.1:8780/docs

Create a task:

```bash
curl -X POST http://127.0.0.1:8780/api/v1/tasks \
  -H 'Content-Type: application/json' \
  -d '{"title":"Investigate upload validation","repository":"erfankasraie/Chetap-print-server","task_type":"bug"}'
```

The development profile intentionally skips API-key enforcement. Never expose that profile to an untrusted network.

## OpenMausBot worker

The worker runs on the host (not inside the API container) so it can use the same local OpenMausBot installation and signed-in desktop session.

1. Install the factory package in a virtual environment on the host: `pip install .`.
2. Run `openmausbot login` as the same Linux user that will run the worker, then approve the terminal session in OpenMausBot.
3. Run `openmausbot doctor --json` and confirm it reports healthy.
4. Create a separate worker environment file from `deploy/worker.env.example` and keep it mode `0600`. Do not copy the API's GitHub token or human approval key into the worker environment. Set `FACTORY_API_KEY` to the same secret used by the API, and set `OPENMAUSBOT_TARGET` to the implementation bot and `OPENMAUSBOT_REVIEWER_TARGET` to a different, independently configured reviewer bot. The reviewer must have read access to the allowed repositories and must not share the implementer's role.
5. Ensure that bot has the required Chetap repository access configured inside OpenMausBot. The Factory deliberately does not pass its API key or a GitHub token to the agent process.
6. Run `chetap-factory-worker --check`, then `chetap-factory-worker`. The preflight requires two distinct configured bots; a task will be blocked if the independent reviewer cannot complete.

The worker claims one task at a time, starts an idempotent OpenMausBot `run` for that task, renews its lease while the job runs, and records the result. OpenMausBot's strict job wait includes work delegated to teammates. Each task gets a separate exported result directory. Run one worker for the first rollout; multi-worker scheduling and worker-to-bot affinity need a later hardening milestone before parallel workers are enabled.

A worker result enters `in_review`, `blocked` or `failed`; it cannot approve or merge its own work. If the bot needs a human answer or approval, the task is marked blocked for review. The worker does not deploy to production.

The worker expects the OpenMausBot headless CLI available in the same user's PATH (or at `OPENMAUSBOT_BIN`). The CLI options are based on the documented OpenMausBot 0.1.195 interface. Do not run the worker as root.

For a persistent host service, adapt `deploy/chetap-factory-worker.service.example`: replace the Linux user and installation paths, create `/var/lib/chetap-factory` owned by that user, place the worker environment in `/etc/chetap-factory/worker.env` with mode `0600`, then install the unit and run `systemctl daemon-reload` and `systemctl enable --now chetap-factory-worker`. Keep the service under the same OS user that completed `openmausbot login`; do not put tokens in the unit file or repository.

## Local-first quality gate

Task-specific tests are executed locally by the agent before any push or PR. The Factory stores a concise report (command, exit code, duration and redacted output tail) in its own database. It does not upload test logs or artifacts to GitHub. GitHub Actions is manual-only.

For the Factory repository, install development dependencies and run:

    pip install -e ".[dev]"
    python scripts/local_quality_gate.py

Add --docker for local Compose validation and Docker image build. Set FACTORY_TEST_POSTGRES_URL to include PostgreSQL. Reports are written to the private, git-ignored .factory-local directory.

See the Local Quality Gate document for the policy and Chetap repository workflow.

## Docker Compose

Generate unique secrets first, copy `.env.example` to `.env`, and set `POSTGRES_PASSWORD`, `FACTORY_API_KEY` and a separate `FACTORY_APPROVAL_KEY`. Optionally set `FACTORY_GITHUB_TOKEN` to a read-only GitHub App installation token; it is available only to the API container and is never passed to agents. Compose applies Alembic migrations before starting the API. Then run:

```bash
docker compose up --build -d
docker compose logs -f factory-api
```

The API binds to loopback on port 8780. Put it behind an authenticated reverse proxy if remote access is needed. Production API-key enforcement is enabled when `ENVIRONMENT=production`.
