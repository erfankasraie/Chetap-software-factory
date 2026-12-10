# Chetap Software Factory

An auditable, AI-assisted software delivery control plane for Chetap Print.

## Current milestone

- FastAPI control plane for task intake and lifecycle management.
- Durable worker claim/heartbeat/completion protocol with expiring leases.
- Task audit events, bounded retries and repository allowlist.
- Host-side OpenMausBot implementation worker plus a separate independent reviewer bot.
- Local-only quality gate with manual-only GitHub Actions fallback.
- Read-only Factory GitHub PR/review sync and commit-bound human approval.
- Local-first quality gate with manual-only GitHub Actions fallback.

The first rollout is intentionally single-worker and PR-oriented. It does not merge or deploy to production. Local quality checks run on the worker before any push; GitHub Actions is manual-only. The Factory records local validation evidence, branch/commit/PR metadata and read-only GitHub review state. Marking work done requires a separate human approval credential bound to the reviewed commit. Live OpenMausBot execution and OS-level per-task isolation remain pending; independent reviewer workflow is implemented but still needs a live host smoke test.

## Documentation

- [Quickstart](docs/QUICKSTART.md)
- [Architecture and safety boundaries](docs/ARCHITECTURE.md)
- [Implementation roadmap](docs/ROADMAP.md)
- [Automated and live acceptance test plan](docs/TEST_PLAN.md)
- [Local-first quality gate](docs/LOCAL_QUALITY_GATE.md)

## Local API

```bash
pip install -e ".[dev]"
uvicorn apps.control_plane.factory.main:app --reload --port 8780
```

OpenAPI: http://127.0.0.1:8780/docs
