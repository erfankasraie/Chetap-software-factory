# Local Development

## Docker Compose

Create a local environment file and configure both secrets before starting:

```sh
cp .env.example .env
openssl rand -hex 32
# Set OPS_POSTGRES_PASSWORD and OPS_BOOTSTRAP_TOKEN in .env to separate strong random values.
docker compose up --build -d
docker compose ps
```

The Owner bootstrap secret is used only once, while the first Owner account is created. It is not a login password. Keep it out of source control and rotate/remove it from the runtime environment after successful bootstrap.

The Console server calls the API through the internal Compose address `http://api:8080`; local Next.js development uses `OPS_API_BASE_URL=http://127.0.0.1:18080`. `OPS_COOKIE_SECURE=false` is the local loopback-HTTP default. Set it to `true` whenever the browser reaches the Console over HTTPS (including a TLS reverse proxy).

After bootstrapping the first Owner through the API, open http://127.0.0.1:13000 and sign in with that Owner email and password. The Console validates the session with `GET /api/v1/auth/me`, stores the opaque token only in an `HttpOnly`, `SameSite=Strict` cookie, and validates it again for server-side inventory reads. The browser does not receive the API Bearer token in page data or client-side storage. Signing out calls the API logout endpoint and removes the cookie.

Endpoints are bound to loopback only:

- Console: http://127.0.0.1:13000
- API liveness: http://127.0.0.1:18080/healthz
- API readiness: http://127.0.0.1:18080/readyz
- PostgreSQL: 127.0.0.1:15432

The API receives its PostgreSQL connection string from Compose and applies versioned SQLx migrations at startup. Redis is optional and stays on the Compose network:

```sh
docker compose --profile cache up --build -d
```

Stop containers without deleting the named database volume:

```sh
docker compose down
```

**Data warning:** `docker compose down -v` removes the local PostgreSQL and Redis volumes.

## First Owner setup

The API exposes `POST /api/v1/auth/bootstrap`. It accepts `bootstrap_token`, `email`, `display_name`, and `password`; the password must be at least 12 characters. The configured `OPS_BOOTSTRAP_TOKEN` is compared in constant time. A PostgreSQL advisory lock and an empty-user check make bootstrap one-time and concurrency-safe. The response includes a 12-hour Bearer session; store it securely and never put it in logs.

Subsequent sessions use:

- `POST /api/v1/auth/login` with email and password.
- `GET /api/v1/auth/me` with `Authorization: Bearer <token>`.
- `POST /api/v1/auth/logout` to revoke the current session.

Session tokens are random opaque values. Only SHA-256 digests are persisted. Passwords are hashed with Argon2id. Login attempts are throttled by the SHA-256 digest of the normalized email identity: at most five unsuccessful attempts are accepted in a 15-minute window, and a successful login clears that identity's failure counter. Further attempts receive HTTP 429 until the window expires. This is not source-IP throttling; do not expose the API publicly until a trusted proxy and network-level access policy are configured.

## Host Agent enrollment and heartbeat

An authenticated Owner, Admin, or Operator may create a one-time token with `POST /api/v1/hosts/enrollment-tokens`, supplying a host name. Tokens expire after 15 minutes and are stored only as SHA-256 digests.

The Agent submits the one-time token, host metadata, and a 32-byte Ed25519 public key to `POST /api/v1/agents/enroll`. The private key must remain on the host and must never be uploaded.

For `POST /api/v1/agents/heartbeat`, send:

- `x-ops-agent-id`: Agent UUID returned by enrollment.
- `x-ops-signature`: Base64 Ed25519 signature.
- Request body: JSON containing a positive, strictly increasing `sequence`, optional `agent_version`, and `metrics`.

The Ed25519 signature covers a domain-separated message consisting of `chetap-ops-agent-heartbeat-v1`, the Agent UUID, and the exact raw HTTP request body bytes. This binds the signature to one Agent identity. A repeated or lower sequence number is rejected. The request body is limited to 64 KiB. Authenticated operators can inspect `GET /api/v1/hosts`; each host reports heartbeat freshness separately from its last status and includes the latest accepted heartbeat telemetry. Owner, Admin, and Operator roles can read `GET /api/v1/audit?limit=20`; the endpoint caps results at 50 and returns an allow-list of event fields without actor IDs or arbitrary metadata; target IDs are exposed only for host-targeted events.

## Isolated full-stack smoke test

Run:

```sh
bash scripts/compose-smoke.sh
```

Requirements: Docker Compose, curl, Python 3, OpenSSL, base64, and tail. The script creates a unique Compose project, a temporary environment file, a random ephemeral bootstrap secret, and temporary loopback ports. It builds and starts Console, API, PostgreSQL, and Redis. It verifies:

- Console login page is available; unauthenticated dashboard requests redirect to login.
- After API login, the Console renders the authenticated operator and live host inventory server-side using the HttpOnly session cookie.
- API liveness, PostgreSQL, Redis, and migration-backed readiness.
- Owner bootstrap is one-time; password login and authenticated identity work.
- Failed login attempts are reset by a successful login; the sixth unsuccessful attempt in the same 15-minute identity window is throttled with HTTP 429, including a case/whitespace-normalized identifier. Eight concurrent attempts for a separate identity must yield exactly five HTTP 401 responses and three HTTP 429 responses.
- Private repository inventory, GitHub integration status, and Audit endpoints reject unauthenticated requests.
- With GitHub App settings blank, repository inventory is empty, status is disconnected, and sync is rejected. Repository pagination is clamped to a maximum of 100 records per request and a maximum offset of 4,900.
- The Owner can read the allow-listed Audit event feed; event metadata and actor IDs are not returned.
- The authenticated Console renders live host/Agent telemetry and recent Audit events server-side.
- An authenticated Owner can issue a one-time Agent token.
- An Ed25519 Agent enrolls and signs a heartbeat; a one-byte body change invalidates its signature, and an accepted heartbeat updates host freshness and exposes the latest signed telemetry in the Console.
- Replaying the same heartbeat sequence is rejected.
- Session logout revokes the token.
- CI, preview, release, rollback, and host-mutation capabilities remain disabled.

The script removes only its unique Compose project, including its disposable named volumes, even after a failed run. It does not stop or remove the normal `chetap-ops` Compose project.

## Rust Host Agent

Build the unprivileged Host Agent with:

```sh
cargo build --release -p chetap-ops-agent
```

The binary supports one-time enrollment and a continuous heartbeat loop. It generates an Ed25519 key locally, stores the private key with owner-only permissions, refuses existing state directories with broad permissions rather than changing an arbitrary directory, sends only the public key to the API, persists the next heartbeat sequence before sending, and signs the exact serialized request body. Remote API URLs must use HTTPS; plain HTTP is accepted only for localhost/loopback development.

The isolated smoke test builds the Agent image and runs an actual enrollment + heartbeat cycle against the test API. It also checks the local key/state directory permissions. See [HOST-AGENT.md](HOST-AGENT.md) for host installation, environment setup, and the restricted systemd unit.

The Agent has no shell, Docker, remote job, command execution, update, file transfer, or host-mutation capability.

## GitHub App repository inventory

GitHub support is optional and remains disconnected until explicitly configured. Follow [GITHUB-APP.md](GITHUB-APP.md) to create a dedicated App with only Repository Metadata: Read-only permission, install it on selected repositories, and mount its private key read-only into the API container.

The connected routes are authenticated:

- GET /api/v1/integrations/github — configuration and last-sync status.
- GET /api/v1/repositories?limit=100&offset=0 — paginated metadata inventory.
- POST /api/v1/integrations/github/sync — Owner/Admin/Operator only.

The sync is limited to one attempt every five minutes. It fetches the complete bounded installation inventory before opening the inventory transaction. A failed or incomplete provider response does not change the previous inventory, and its error state plus Audit event are written transactionally. Repositories removed from the App installation are marked unavailable, not deleted. The API does not fetch repository contents, PRs, checks, Actions, or make GitHub writes.

## Component Catalog and impact analysis

The Chetap Print Server and Device Client component map is defined in [COMPONENT-CATALOG.md](COMPONENT-CATALOG.md) and `manifests/chetap-print.components.json`. The current manifest defines 11 components, their source-path triggers, dependency edges, Quick/Full profile declarations, build targets and explicit manual hardware gates.

Use **کنسول عملیات → اجزا و وابستگی‌ها** to synchronize the built-in manifest into PostgreSQL. The route is Owner/Admin/Operator-only and writes the repository/component rows, dependency graph, manifest version/digest and Audit event in one transaction. Repeating the sync is idempotent.

Impact analysis uses `POST /api/v1/components/impact`. It validates relative paths, finds direct component matches, expands downstream dependency consumers and forces Full validation when any changed path is unknown or hits a broad fallback. The API returns HTTP 409 until the persisted catalog version and SHA-256 digest match the current built-in manifest. The Console displays that version mismatch and keeps the Impact form disabled until a fresh sync.

The manifest command arrays are declarative only. The API does not execute them or create Jobs. The physical printer/scanner component is a manual acceptance gate and is never run by generic CI. Job lifecycle and the signed Runner API protocol are implemented. The API stores Runner identities and enforces atomic claims, concurrency, leases and completion, but no Runner process or commands are executed.

## Current integration boundary

The Console uses API-validated HttpOnly sessions and renders live PostgreSQL host/Agent inventory with the last heartbeat telemetry available from the Agent. It also renders the optional read-only GitHub repository inventory. Preview and release sections remain demo-only. The user confirmed that the Compose smoke test passed on redlab after the API Dockerfile began copying the versioned manifest (commit `21a9adab`). The newer Runner identity/Claim/Lease expansion is a subsequent change and still requires its own redlab smoke run and hosted validation. The manual hosted quality workflow has not yet been dispatched for that Runner revision.

No normal CI job is claimable: newly requested Jobs remain `execution_enabled=false` and Provider verification remains pending. No Runner executable, command dispatch, Docker operation or privileged host action is enabled.

## Manual quality workflow

The `Ops Foundation Quality` GitHub Actions workflow is available through **Actions → Ops Foundation Quality → Run workflow**. It checks Rust formatting, tests, Clippy, and release compilation; type-checks and builds the Next.js console; and builds and smoke-tests the full Compose topology.

The workflow is intentionally `workflow_dispatch`-only. A push or pull-request update does not start a hosted CI run automatically.

The npm and Cargo lockfiles are still pending. Dependency resolution is not yet fully reproducible; add and review both lockfiles before making this workflow a required release gate.


## Runner identity and Claim/Lease protocol

See [RUNNER-PROTOCOL.md](RUNNER-PROTOCOL.md) for enrollment, signed request headers, sequence rules, claim, lease renewal, completion, expiry recovery and revocation.

The Runner Console is available at `/runners`. Owner/Admin/Operator can issue a 15-minute single-use token for a Host whose Host Agent heartbeat is fresh, choose Quick/Full profiles and concurrency, then view/revoke the Runner identity. Runner keys are independent from Host Agent keys.

This milestone adds the API contract only. There is no Runner binary/service yet, and the API never returns command arrays. Default Job requests remain non-claimable until a separate Provider commit-verification and execution-approval path is implemented.
