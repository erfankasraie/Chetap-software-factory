# Quickstart

## Local development

Requires Python 3.12+.

```bash
python -m venv .venv
source .venv/bin/activate
pip install -e ".[dev]"
cp .env.example .env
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

## Tests

```bash
ruff check .
pytest
```

## Docker Compose

Generate unique secrets first, copy `.env.example` to `.env`, and set `POSTGRES_PASSWORD` and `FACTORY_API_KEY`. Then run:

```bash
docker compose up --build -d
docker compose logs -f factory-api
```

The API binds to loopback on port 8780. Put it behind an authenticated reverse proxy if remote access is needed. This foundation does not execute agents, modify repositories, merge pull requests, or deploy applications yet.
