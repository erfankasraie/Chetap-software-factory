# Chetap Ops

Chetap Ops is the self-hosted operations and software-delivery control plane for Chetap: infrastructure inventory, repository-aware CI, isolated execution, PR preview environments, release management, rollback, backups, and operational audit.

GitHub remains the source of truth for source code, branches, and pull requests. Chetap Ops owns execution, preview lifecycle, artifacts, and controlled operations on Chetap infrastructure. The existing Software Factory concept becomes an execution capability within the wider Ops platform.

## Repository layout

- apps/ops-console — Persian, RTL Next.js operations console.
- crates/ops-api — Rust API, PostgreSQL persistence, operator auth, and Host Agent trust API.
- crates/ops-agent — unprivileged Rust Host Agent for one-time enrollment, local Ed25519 identity, and signed heartbeats.
- docs/PRODUCT-SCOPE.md — product scope and workflows.
- docs/ARCHITECTURE.md — system architecture and trust boundaries.
- docs/ROADMAP.md — staged implementation plan.
- docs/SECURITY-BOUNDARIES.md — security rules.
- docs/HOST-AGENT.md — Host Agent build, enrollment, and restricted systemd service.
- docs/GITHUB-APP.md — least-privilege GitHub App setup and repository inventory sync.
- docs/COMPONENT-CATALOG.md — Chetap Print component map, dependencies, impact analysis and execution boundaries.
- docs/LOCAL-DEVELOPMENT.md — Compose, local ports, and validation instructions.

## Run locally with Docker Compose

```sh
cp .env.example .env
# Set a strong database password and a one-time bootstrap secret before first startup.
openssl rand -hex 32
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

PostgreSQL is connected to the Rust API. Startup applies SQLx migrations; readiness requires the latest auth-security schema. The API supports one-time Owner bootstrap, Argon2id password login, persistent throttling after five failed attempts per normalized email in 15 minutes, hashed 12-hour Bearer sessions, RBAC checks, one-time Agent enrollment, Ed25519-signed heartbeats with raw-body integrity and sequence-based replay protection, and authenticated host inventory. The Console now validates API sessions server-side with an HttpOnly cookie and renders live host/Agent inventory, reported telemetry, and the allow-listed operational Audit feed. GitHub can be connected through an optional App with **Metadata: Read-only** permission. The API reads installation repository metadata into PostgreSQL and the Console shows a paginated inventory; it does not read source code, PR content, Checks, Actions, or write to GitHub. The versioned Component Catalog covers 11 Server/Client components, their dependencies and build/test declarations, and offers conservative changed-path impact analysis. It does not dispatch jobs or run these commands. Physical printer/scanner acceptance stays a manual gate. Preview and release pages remain explicitly demo-only. Redis is provisioned but not yet consumed.

See [docs/LOCAL-DEVELOPMENT.md](docs/LOCAL-DEVELOPMENT.md) for details and data-volume warnings.

## Run the isolated full-stack smoke test

```sh
bash scripts/compose-smoke.sh
```

The script builds and starts an isolated Compose project, verifies the Console, API, PostgreSQL, Redis, and bootstrap safety invariants, then removes only that project's containers and temporary volumes. It uses temporary loopback ports so it does not take over the standard development ports. Requirements: Docker Engine with Compose, curl, Python 3, OpenSSL, base64, tail, `id`, and `uname`.

## Manual quality workflow

Run **Actions → Ops Foundation Quality → Run workflow** to execute Rust formatting, tests, Clippy, release compilation, Next.js type-check/build, and the full Compose build/smoke test.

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

Build the host-side Agent with `cargo build --release -p chetap-ops-agent`. Its enrollment, key-storage, and systemd instructions are in [docs/HOST-AGENT.md](docs/HOST-AGENT.md).

## Current status

This is the initial foundation, not a production operations system.

- The Console login and host inventory are connected to the authenticated API. Preview and release sections remain clearly labelled demonstration data; the Audit feed is sourced from the authenticated, allow-listed Audit API.
- The Rust Host Agent binary and restricted systemd unit template are implemented, including local key protection, single-process locking, graceful SIGTERM handling, and signed heartbeats; no production Host Agent, runner, Cloudflare account, or production server is connected. GitHub App support is implemented but remains disconnected until its metadata-only credentials are configured.
- PostgreSQL is consumed by the API for schema migration, readiness, and initial inventory counts; Redis is provisioned but not yet consumed.
- The API has persistence, password-based operator authentication, persistent failed-login throttling, session revocation, initial RBAC enforcement, one-time Host Agent enrollment, signed heartbeat verification, replay protection, host inventory, GitHub App authentication, a paginated read-only repository inventory API, and a validated versioned Component Catalog with dependency-aware impact analysis, plus a persistent commit-pinned validation request queue with idempotency, cancellation, retry guards, and audit.
- No CI job is executed. There is no deploy, merge, rollback, host-shell, arbitrary command execution, worker claim, or destructive action endpoint in this foundation.
- The expanded isolated Compose smoke test verifies unauthenticated Console redirects, login page availability, authenticated server-side rendering of the operator, live infrastructure/telemetry and Audit-feed rendering, Rust Host Agent enrollment and signed heartbeat, private-key/state permissions, process locking, sequence persistence, graceful SIGTERM shutdown, modified-body signature rejection, replay rejection, login throttling, RBAC, disabled privileged capabilities, GitHub-disconnected authentication/authorization behavior, component catalog synchronization, dependency persistence, impact propagation, conservative Full fallback and manual hardware gates. The Component Catalog expansion still needs validation on redlab.
- The expanded smoke test now also covers Job request authorization, catalog sync gate, commit pinning, Idempotency-Key replay/conflict, list/detail visibility, cancellation, bounded retry rejection, and the Console Jobs page. The exact new revision still needs smoke/hosted validation.
- npm and Cargo lockfiles are still pending, so dependency resolution is not yet fully reproducible.

Never interpret demo values as live infrastructure state.
