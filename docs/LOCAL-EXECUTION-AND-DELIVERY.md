# Local Execution and Component Delivery

## Current operating decision

The first Chetap Ops execution plane is a resource-aware local executor on the existing host. A full sandbox platform, VM-per-PR, Kubernetes or nested Docker-in-Docker is out of scope for now.

The primary optimization goals are lower network usage, lower peak RAM/CPU, reuse of existing dependencies and build layers, and avoiding redundant component restarts.

## Test and release are separate plans

For a selected PR:
1. Resolve the exact repository identity and immutable PR head SHA.
2. Fetch changed paths for that SHA.
3. Use `trigger_paths` and `exclude_paths` to select directly affected components.
4. Expand downstream dependency consumers for validation only.
5. Add upstream build/test prerequisites.
6. Select each component's reviewed test profile.
7. Select production release units separately, only where a direct change matches `delivery.release_paths`.

A service included because of a shared API contract may need tests without needing a deployment. Do not infer production changes from the downstream test list.

## Local resource policy

- One active heavy job by default; lightweight metadata and API work may continue.
- Dedicated restricted OS identity and one bounded job workspace.
- systemd/cgroup budgets for CPU, memory, PIDs, disk/IO and elapsed time.
- Reuse a local Git mirror and Cargo, npm, Python and BuildKit caches.
- Use locked dependency resolution; don't download dependencies on every test.
- Cancel obsolete work when the selected PR head SHA changes.
- Record cache hit rates, bytes fetched, test time and peak resource use.

This is a constrained host-local process model, not a claim of complete isolation. Only selected, trusted first-party PRs are eligible. Fork PRs are not executed on the host.

## Chetap Print runtime units

| Release unit | Compose target | Artifact | Notes |
|---|---|---|---|
| server-api-runtime | api | server-api-image | Includes embedded Admin UI |
| customer-portal-runtime | customer-portal | customer-portal-image | Independent frontend service |
| conversion-worker-runtime | conversion-worker | server-conversion-image | Conversion Compose profile/overlay |
| mqtt-worker-runtime | mqtt-worker | server-api-image | Shared image, separate process/service |
| release-builder-runtime | release-builder | release-builder-image | Object-storage and release-builder overlays |
| release-signer-runtime | release-signer | release-signer-image | Separate signer service |

Some catalog components are test tools or libraries and do not map to a production Compose service.

## Docker-based promote and rollback control

The implementation adds a separate Rust host broker and API-backed release ledger. The API mounts only the broker's Unix socket; the Docker socket is visible only to the broker process. The broker accepts a typed request for an allow-listed release unit and never accepts an arbitrary command, Compose path or service name.

The initial host allow-list is intentionally limited to `server-api-runtime` (`api`), `customer-portal-runtime` (`customer-portal`) and `mqtt-worker-runtime` (`mqtt-worker`). Conversion Worker, Release Builder and Release Signer remain blocked pending production topology review. The example broker config uses the complete six-file production Compose set (`compose.production.yml` plus MQTT, EMQX, conversion, object-storage and release-builder overlays). This is important: the API service relies on overlay-provided environment, network and volume configuration even when only `api` is being changed.

Promotion requires a trusted HMAC-attested artifact already present on the same Docker host. The broker confirms its image ID, checks required dependencies and the expected current image, then atomically persists a unit-scoped Compose override and runs Compose for exactly one service with `--no-deps --no-build --pull never`. The same persisted override is loaded by subsequent Broker operations and by Chetap Print's regular production script, so later Compose commands preserve the promoted image. It waits for that service's configured health condition and attempts a same-service restore if health fails. Rollback is a separate approved operation targeting the previous known-good local Docker image ID and persists the restored override. A full-stack Chetap Print `deploy`/`update` intentionally clears all three allow-listed component overrides before rebuilding the full stack; the Ops ledger then reports drift until each affected unit is reconciled. After a successful rollback, the one-step rollback pointer is cleared so the failed image cannot immediately become the next rollback target. Every requested/approved/completed/reconciled operation is recorded in PostgreSQL and audit history; the requester cannot approve their own operation.

The current identifier is Docker's local image config ID (`sha256:...`), not an OCI registry manifest digest. This is suitable only for the single production Docker host where the image exists; a registry-backed portable artifact path is still outstanding.

The Broker and the standard Chetap Print production script coordinate through the same exclusive OS advisory lock at `/var/lib/chetap-ops-deployer/production.lock`. This prevents a component operation from overlapping full-stack deploys, updates, migrations, backups or status collection.

## Operational activation status

The broker, API routes, database ledger and Console are implemented in this branch, but the broker has not been installed on redlab and no production change has been executed. Artifact registration remains unavailable until `OPS_ARTIFACT_ATTESTATION_SECRET` is configured and a trusted post-validation attestor is connected. The secret must never be passed into PR builds or test jobs. Installing the host service, verifying its socket permissions/configuration and testing a non-production release unit are mandatory before enabling production promotion.

The manifest is policy metadata, not the executor allow-list. Both must independently approve a target. Database migrations, persistent volumes, MQTT broker state, object storage and external systems are outside application-image rollback.
