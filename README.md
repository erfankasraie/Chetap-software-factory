# Chetap Ops

Chetap Ops is the self-hosted operations and software-delivery control plane for Chetap: infrastructure inventory, resource-aware local validation, selected-PR previews, independent component releases, rollback, backups, and operational audit. The execution model is a bounded local executor, not a full sandbox platform.

GitHub remains the source of truth for source code, branches, and pull requests. Chetap Ops owns execution, preview lifecycle, artifacts, and controlled operations on Chetap infrastructure. The existing Software Factory concept becomes an execution capability within the wider Ops platform.

## Repository layout

- apps/ops-console — Persian, RTL Next.js operations console.
- crates/ops-api — Rust API, PostgreSQL persistence, operator auth, and Host Agent trust API.
- crates/ops-agent — unprivileged Rust Host Agent for one-time enrollment, local Ed25519 identity, and signed heartbeats.
- crates/factory-manifest — safe parser, semantic validator, dependency graph, contract registry, workspace path checks and canonical digest for repository-owned `.chetap/factory.yaml` manifests.
- crates/ops-api/src/repository_manifests.rs — exact-commit Manifest discovery, immutable history, Owner/Admin approval and an approved-only repository component catalog.
- docs/PRODUCT-SCOPE.md — product scope and workflows.
- docs/ARCHITECTURE.md — system architecture and trust boundaries.
- docs/ROADMAP.md — staged implementation plan.
- docs/SECURITY-BOUNDARIES.md — security rules.
- docs/HOST-AGENT.md — Host Agent build, enrollment, and restricted systemd service.
- docs/GITHUB-APP.md — least-privilege GitHub App setup, repository inventory, and commit-pinned Manifest discovery.
- docs/REPOSITORY-MANIFEST-DISCOVERY.md — snapshot history, approval semantics and repository-owned component catalog.
- docs/COMPONENT-CATALOG.md — Chetap Print component map, test impact and independent runtime release units.
- docs/LOCAL-EXECUTION-AND-DELIVERY.md — resource-aware local validation and component delivery policy.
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

PostgreSQL is connected to the Rust API. Startup applies SQLx migrations; readiness requires the latest auth-security schema. The API supports one-time Owner bootstrap, Argon2id password login, persistent throttling after five failed attempts per normalized email in 15 minutes, hashed 12-hour Bearer sessions, RBAC checks, one-time Agent enrollment, Ed25519-signed heartbeats with raw-body integrity and sequence-based replay protection, and authenticated host inventory. The Console now validates API sessions server-side with an HttpOnly cookie and renders live host/Agent inventory, reported telemetry, and the allow-listed operational Audit feed. GitHub can be connected through an optional App with **Metadata: Read-only** and **Contents: Read-only** permissions. The API reads installation repository metadata and only the canonical .chetap/factory.yaml file from an exact commit SHA; it never clones repositories, reads arbitrary source files, accesses PR content, Checks or Actions, or writes to GitHub. Valid repository Manifests are versioned and require Owner/Admin approval before their components enter the repository-owned catalog. This catalog remains separate from the Factory-owned Chetap Print deployment catalog. The versioned Component Catalog covers 12 Server/Client components, their dependencies, test profiles and independent runtime release units. Changed-path analysis separates downstream test impact from the directly selected services eligible for release. It does not dispatch jobs or run these commands. Physical printer/scanner acceptance stays a manual gate. Preview and release pages remain explicitly demo-only. Redis is provisioned but not yet consumed.

See [docs/LOCAL-DEVELOPMENT.md](docs/LOCAL-DEVELOPMENT.md) for details and data-volume warnings.

## Deploy and update on a host

On a Linux host with Docker Compose, Git, curl, OpenSSL and Python 3:

```sh
git clone https://github.com/erfankasraie/Chetap-software-factory.git
cd Chetap-software-factory
bash scripts/deploy.sh deploy
```

For later updates run `bash scripts/deploy.sh update`. The script fast-forwards `main`, validates Compose, rebuilds/starts services and waits for readiness. It preserves `.env` and named database volumes. See [docs/HOST-DEPLOYMENT.md](docs/HOST-DEPLOYMENT.md) for the host procedure and safety boundaries.

## Run the local full-stack smoke test

```sh
bash scripts/compose-smoke.sh
```

The script builds and starts a temporary Compose project for validation, verifies the Console, API, PostgreSQL, Redis, and bootstrap safety invariants, then removes only that project's containers and temporary volumes. This smoke fixture is not the production execution architecture. It uses temporary loopback ports so it does not take over the standard development ports. Requirements: Docker Engine with Compose, curl, Python 3, OpenSSL, base64, tail, `id`, and `uname`.

## Manual quality workflow

Run **Actions → Ops Foundation Quality → Run workflow** to execute Rust formatting, tests, Clippy, release compilation, Next.js type-check/build, and the full Compose build/smoke test.

The workflow runs for pull requests targeting main and can also be started manually from Actions. It formats Rust, runs tests and Clippy, builds Rust and Console, validates Compose, and runs the temporary Compose smoke test.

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
- The Rust Host Agent binary and restricted systemd unit template are implemented, including local key protection, single-process locking, graceful SIGTERM handling, and signed heartbeats; no production Host Agent, runner, Cloudflare account, or production server is connected. GitHub App support remains disconnected until Metadata: Read and Contents: Read credentials are configured and the App installation is updated.
- PostgreSQL is consumed by the API for schema migration, readiness, and initial inventory counts; Redis is provisioned but not yet consumed.
- The API has persistence, password-based operator authentication, persistent failed-login throttling, session revocation, initial RBAC enforcement, one-time Host Agent enrollment, signed heartbeat verification, replay protection, host inventory, GitHub App authentication, a paginated read-only repository inventory API, and a validated versioned Component Catalog with dependency-aware impact analysis, plus a persistent commit-pinned validation request queue and an independent Ed25519 Runner identity/claim/lease protocol with bounded concurrency and lease recovery.
- Runner identities and the signed Claim/Lease API are present, but no local Executor or job command is enabled. Normal jobs remain non-claimable until provider commit verification and an explicit local-execution policy are approved. The Component Catalog now describes service-scoped release units, but there is still no active Preview, Promote, Rollback, host-shell or production mutation endpoint.
- The user reported that the integrated Compose smoke test passed on redlab after the API Dockerfile manifest-copy fix. The user confirmed that the Runner protocol smoke test passed on redlab at commit `741c7f3`. The post-review hardening adds drain-state and lease-derived inventory assertions and still requires one final redlab run.
- The expanded smoke test now also covers Job request authorization, idempotency, cancellation, Runner enrollment/signatures/replay protection, atomic claim, per-Runner capacity, lease renewal/completion, lease-expiry recovery, revocation and the Runner Console. The Runner revision still needs smoke/hosted validation.
- The Host Agent remains telemetry-only; its identity and permissions are not reused by the Runner.
- npm and Cargo lockfiles are still pending, so dependency resolution is not yet fully reproducible.

Never interpret demo values as live infrastructure state.
