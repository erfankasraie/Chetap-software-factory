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

## Preview, promote and rollback

- Preview only the requested release units for the selected PR SHA.
- Store preview values separately from production configuration; mask secrets and never copy production secrets.
- Build once and keep an immutable artifact digest.
- Promotion reuses that digest; it must not rebuild the artifact.
- Invoke Compose only for the declared service(s) and overlay/profile set.
- Keep the previous known-good digest per release unit.
- Roll back one release unit at a time; leave unrelated services untouched.
- A database migration is never implicitly reversed by an application rollback. Check compatibility and backups separately.

## Not enabled yet

The manifest now describes release units and the Impact API returns them. This does not mean the local executor, GitHub PR content/commit verification, Preview runtime, artifact registry, Promote or Rollback endpoints are active. Those remain roadmap work. No production mutation should be performed from this metadata alone.
