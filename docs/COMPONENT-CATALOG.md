# Chetap Print Component Catalog

## Purpose

The catalog is the reviewed, versioned map of Chetap Print Server and Device Client components. It serves two distinct decisions:

1. **Validation impact:** what must be tested because a source file or contract changed.
2. **Release impact:** which production runtime unit is directly eligible to be promoted or rolled back.

These sets are intentionally different. A change to the API may require Portal and Worker contract tests, but it does not automatically redeploy those services.

Source of truth:
- `manifests/chetap-print.components.json`
- Schema version: `2`
- Manifest version: `2027.01.01.6`

The API persists the complete component specification JSON; this schema change does not require a database migration.

## Component and runtime mapping

| Component | Runtime release unit | Compose target | Artifact |
|---|---|---|---|
| `server-api` | `server-api-runtime` | `api` | `server-api-image` |
| `server-admin-ui` | `server-api-runtime` (embedded) | `api` | `server-api-image` |
| `server-customer-portal` | `customer-portal-runtime` | `customer-portal` | `customer-portal-image` |
| `server-conversion-worker` | `conversion-worker-runtime` | `conversion-worker` | `server-conversion-image` |
| `server-mqtt-worker` | `mqtt-worker-runtime` | `mqtt-worker` | `server-api-image` (shared) |
| `server-release-builder` | `release-builder-runtime` | `release-builder` | `release-builder-image` |
| `server-release-signer` | `release-signer-runtime` | `release-signer` | `release-signer-image` |
| `server-physical-harness` | none | test tool only | none |
| Client libraries and hardware acceptance | none in Compose | no runtime service | none |

The Admin UI is compiled into the API image, so it shares the API release unit. The MQTT Worker runs as a separate Compose service but uses the same source image as the API; rebuilding that artifact does not mean restarting the API service. Conversion Worker, MQTT Worker, Release Builder and Release Signer require their declared Compose overlays/profiles. Their runtime enablement and environment prerequisites must be checked before promotion.

## Manifest semantics

Each component may define:
- `trigger_paths`: path patterns that select validation/test impact.
- `exclude_paths`: explicit exclusions from a broad test trigger.
- `depends_on`: dependency graph. A change propagates downstream for validation impact; upstream dependencies are reported as build/test prerequisites.
- `profiles`: reviewed test command sets such as Quick and Full.
- `delivery`: optional production release metadata:
  - `release_unit`: independently promoted/rolled-back runtime unit.
  - `artifact_key`: immutable artifact identity; multiple runtime units may consume the same image.
  - `compose_files`, `services`, `compose_profiles`: exact Compose deployment target.
  - `release_paths`: paths that make this component eligible for a release, distinct from test triggers.
  - `rollback_mode`: currently `image_digest`.

The API validates component keys, paths, dependency edges, cycles, profile command grammar and consistency of metadata shared by components in the same release unit.

## Impact algorithm

- Changed paths matching component test triggers populate `matched_components`.
- Downstream dependency expansion populates `affected_components`; these are validation consumers, not automatic deployment targets.
- Upstream dependencies populate `required_components` in topological order.
- A release unit is included only when a directly matched component has a `delivery.release_paths` match.
- Components sharing a release unit are grouped into one target. Components sharing an artifact but using separate Compose services remain separate release units.
- Unknown paths and broad compatibility fallbacks still expand validation conservatively; they do not invent a production target.
- Manual hardware gates remain manual and are never dispatched as unattended commands.

## Resource-aware local execution direction

Execution is planned for the Chetap Ops host, using one bounded local executor and a single active heavy job by default. It is not a full sandbox, Kubernetes, VM-per-PR or nested Docker environment.

The executor is expected to:
- checkout only a selected repository/PR and pin the exact head SHA;
- detect tests from the manifest and run only selected component profiles plus required dependencies;
- reuse local Cargo/npm/Python/BuildKit caches and a persistent Git object mirror;
- enforce CPU, memory, process, disk and wall-clock limits through systemd/cgroups;
- serialize memory-intensive builds and report queue/cache/download metrics;
- never receive production application secrets in a PR test process;
- use a restricted OS identity and a narrow typed execution interface, not a browser shell.

The current API and Console still do not execute manifest command arrays. Manifest commands remain reviewed policy data until the local executor is separately implemented and validated.

## Verification

The Rust unit tests cover direct component matching, excluded paths, conservative fallbacks, downstream test propagation, upstream prerequisites, release-unit grouping and the distinction between validation impact and release impact. The host deployment script is available at `scripts/deploy.sh`; it deploys Chetap Ops itself, not the Chetap Print product stack.
