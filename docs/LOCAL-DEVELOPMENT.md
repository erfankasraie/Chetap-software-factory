# Local Development

## Docker Compose

Create a local environment file and start the foundation:

```sh
cp .env.example .env
# Change OPS_POSTGRES_PASSWORD in .env before sharing this environment.
docker compose up --build -d
docker compose ps
```

Endpoints are bound to loopback only:

- Console: http://127.0.0.1:13000
- API liveness: http://127.0.0.1:18080/healthz
- API readiness: http://127.0.0.1:18080/readyz
- PostgreSQL: 127.0.0.1:15432

Redis is optional and stays on the Compose network:

```sh
docker compose --profile cache up --build -d
```

Stop containers without deleting the named database volume:

```sh
docker compose down
```

**Data warning:** `docker compose down -v` removes the local PostgreSQL and Redis volumes.

## Current integration boundary

PostgreSQL and Redis are provisioned as local development dependencies, but the bootstrap API does not connect to either service yet. The console still uses clearly labelled demo data. The API's `/readyz` endpoint intentionally returns HTTP 503 until identity, database, and durable job-store integration are implemented and verified. Do not treat a running container or a successful `/healthz` response as operational readiness.

No GitHub credentials, Cloudflare credentials, host sockets, production secrets, or host paths are mounted into these containers.

## Manual quality workflow

The `Ops Foundation Quality` GitHub Actions workflow is available through **Actions → Ops Foundation Quality → Run workflow**. It checks Rust formatting, tests, Clippy, and release compilation; type-checks and builds the Next.js console; and validates the Compose file.

The workflow is intentionally `workflow_dispatch`-only. A push or pull-request update does not start a hosted CI run automatically.

The current console package does not yet include a committed npm lockfile, and the Rust workspace does not yet include a Cargo lockfile. The workflow therefore resolves dependencies during the run; add and review both lockfiles before making this workflow a required release gate.
