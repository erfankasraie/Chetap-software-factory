# Chetap Ops

Chetap Ops is the self-hosted operations and software-delivery control plane for Chetap: infrastructure inventory, repository-aware CI, isolated execution, PR preview environments, release management, rollback, backups, and operational audit.

GitHub remains the source of truth for source code, branches, and pull requests. Chetap Ops owns execution, preview lifecycle, artifacts, and controlled operations on Chetap infrastructure. The existing Software Factory concept becomes an execution capability within the wider Ops platform.

## Repository layout

- apps/ops-console — Persian, RTL Next.js operations console.
- crates/ops-api — Rust API bootstrap.
- docs/PRODUCT-SCOPE.md — product scope and workflows.
- docs/ARCHITECTURE.md — system architecture and trust boundaries.
- docs/ROADMAP.md — staged implementation plan.
- docs/SECURITY-BOUNDARIES.md — security rules.
- docs/LOCAL-DEVELOPMENT.md — Compose, local ports, and validation instructions.

## Run locally with Docker Compose

```sh
cp .env.example .env
# Change OPS_POSTGRES_PASSWORD in .env before sharing this environment.
docker compose up --build -d
docker compose ps
```

- Console: http://127.0.0.1:13000
- API liveness: http://127.0.0.1:18080/healthz
- API readiness: http://127.0.0.1:18080/readyz
- PostgreSQL: 127.0.0.1:15432

Start optional Redis with:

```sh
docker compose --profile cache up --build -d
```

PostgreSQL and Redis are local development dependencies only; the bootstrap API does not connect to them yet. The API's `/readyz` endpoint intentionally returns HTTP 503 until identity, database, and durable job-store integration is complete. The console still uses clearly labelled demo data.

See [docs/LOCAL-DEVELOPMENT.md](docs/LOCAL-DEVELOPMENT.md) for details and data-volume warnings.

## Manual quality workflow

Run **Actions → Ops Foundation Quality → Run workflow** to execute Rust formatting, tests, Clippy, release compilation, Next.js type-check/build, and Compose configuration validation.

The workflow is intentionally manual-only. Pushes and pull requests do not trigger hosted CI automatically.

## Run individual components without Compose

Console:

```sh
cd apps/ops-console
npm install
npm run dev
```

Rust API:

```sh
cargo run -p chetap-ops-api
```

The API listens on port 8080 by default. Override it with OPS_API_PORT.

## Current status

This is the initial foundation, not a production operations system.

- The console currently uses clearly labelled demonstration data.
- No GitHub App, host agent, runner, database connection, Cloudflare account, or production server is connected.
- PostgreSQL and optional Redis are available in local Compose, but the API does not consume them yet.
- The API exposes liveness and bootstrap integration state only. Readiness intentionally stays unavailable until runtime dependencies are configured.
- No deploy, merge, rollback, host-shell, or destructive action is exposed by this foundation.
- The automated quality workflow has been added but its first manual run and the local Compose smoke test are still pending.

Never interpret demo values as live infrastructure state.
