# Chetap Software Factory

An auditable, AI-assisted software delivery control plane for Chetap Print.

## Current milestone

- FastAPI control plane for task intake and lifecycle management.
- Durable worker claim/heartbeat/completion protocol with expiring leases.
- Task audit events, bounded retries and repository allowlist.
- Host-side OpenMausBot 0.1.195 headless CLI worker.
- GitHub Actions CI using SHA-256-aware checkout.

The first rollout is intentionally single-worker and PR-oriented. It does not merge or deploy to production. SQLite/PostgreSQL migrations, lint and automated tests run in CI; live OpenMausBot execution and Factory-owned GitHub check reconciliation remain pending. The complete acceptance sequence is documented in `docs/TEST_PLAN.md`.

## Documentation

- [Quickstart](docs/QUICKSTART.md)
- [Architecture and safety boundaries](docs/ARCHITECTURE.md)
- [Implementation roadmap](docs/ROADMAP.md)\n- [Automated and live acceptance test plan](docs/TEST_PLAN.md)

## Local API

```bash
pip install -e ".[dev]"
uvicorn apps.control_plane.factory.main:app --reload --port 8780
```

OpenAPI: http://127.0.0.1:8780/docs
