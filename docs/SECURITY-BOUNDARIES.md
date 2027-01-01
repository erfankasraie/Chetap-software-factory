# Security Boundaries

## Identity and authorization
- Deny by default.
- Enforce RBAC in the API, not only in the UI.
- Require approval for production promotion, rollback, credential rotation and destructive maintenance.
- Scope every job and token to repository, commit, component, release unit, host, operation and expiry.
- Re-check authorization at execution time; queued approval is not perpetual authority.

## GitHub integration
- Use a dedicated GitHub App installed only on repositories explicitly selected for Chetap Ops.
- Read repository/PR metadata and changed paths; request only the permissions needed for selected PR discovery and commit verification.
- Pin every validation, Preview and release decision to an immutable full commit SHA.
- Never accept a branch name as the identity of code to execute or deploy.
- Do not run fork PRs or repositories outside the explicit trust allow-list on the local host.
- Keep provider tokens in the API/connector boundary; never pass them into test processes.

## Component catalog and impact
- Treat manifests as reviewed, versioned policy inputs. Validate schema, repository identity, path patterns, exclusions, dependency references, cycles, test profile command grammar and release-target metadata.
- Separate test impact from release impact: downstream dependency expansion selects tests only; a release unit is eligible only from a direct source change matching its declared release paths.
- Components sharing a release unit must agree on runtime target metadata. Distinct runtime services may share an artifact but remain separately promotable.
- Unknown changed paths expand validation conservatively and never create an inferred production target.
- Keep printer/scanner acceptance as an explicit operator-confirmed Manual Gate.

## Local executor
- The initial execution model is a resource-bounded local executor, not a full sandbox platform, VM-per-PR or Kubernetes cluster.
- Run it as a dedicated restricted OS identity with bounded workspace access, strict argv/tool allow-lists, no interactive shell endpoint and no API/Console Docker socket mount.
- Apply CPU, memory, disk, process, IO and wall-clock limits using systemd/cgroups; default to one heavy job to avoid host contention.
- Use local caches and a bounded Git mirror, but do not expose production secrets, signing keys, Host Agent keys, production database credentials or production application data to PR jobs.
- Only explicitly trusted first-party repository PRs may run on the host. A manual selection is not proof that arbitrary fork code is safe.
- Docker image builds are a separately reviewed operation because access to a rootful Docker daemon is effectively host-privileged. Do not put the executor in the unrestricted docker group or give the API/Console Docker socket access; use a narrow host-side typed adapter and review its privilege boundary before enabling image builds.
- Manifest command arrays remain non-executable data until the executor, authorization, resource controls and audit path have been reviewed and tested.

## Preview and production safety
- Preview configuration and data are separate from production; never inherit production secrets or application datasets.
- Use only the selected component services and immutable artifacts.
- A preview URL is not authentication; apply an explicit access policy before external exposure.
- Promotion updates only the declared runtime service(s); don't run full-stack Compose for a single component.
- Rollback restores the previous image digest for the chosen release unit only.
- Database migrations are not automatically rolled back. Use expand/contract compatibility, verified backups and explicit recovery approval.

## Host Agent
- Outbound authenticated telemetry only.
- Independent Ed25519 identity; never reuse Runner/executor credentials.
- No shell, Docker, job command or privileged operation endpoint.
- Redact secrets from logs and telemetry.

## Audit
Every privileged event records actor/service identity, selected repository/PR/SHA, component and release unit, operation/approval, preconditions, job/correlation IDs, timestamp, result and redacted evidence. Audit reads are authenticated and restricted to Owner, Admin and Operator.


## Docker release broker
- The API receives access only to the broker's Unix socket directory. It is never mounted into the API or Console.
- The broker is a separate host process with a fixed TOML allow-list of release-unit IDs, one Compose service per unit, exact Compose files, dependency checks and bounded health timeouts. Broker Docker operations and the product's full production script coordinate through the same OS advisory lock at `/var/lib/chetap-ops-deployer/production.lock`. The request protocol accepts no shell command, arbitrary service, Compose path or Docker argument list.
- The broker identity belongs to the Docker group on a rootful host. Docker-group membership is effectively host-root authority; keep the broker binary, configuration, unit account and socket group tightly controlled. Treat broker compromise as host compromise.
- The API socket mount is read-only and group-scoped. Only the API service receives the matching supplemental group. Do not add the Console, Host Agent, Runner or job containers.
- The current host allow-list is limited to `server-api-runtime`, `customer-portal-runtime` and `mqtt-worker-runtime`. Conversion Worker, Release Builder and Release Signer stay blocked until their production topology and data-safety requirements are reviewed.
- Every mutation requires an approved operation, a full local Docker image ID (`sha256:...`) and an expected-current-image precondition. The broker rechecks dependencies and the running image immediately before changing one service with Compose `--no-deps --no-build --pull never`. It atomically persists one Compose override file per release unit under its systemd-managed state directory; all Broker Compose calls include the active overrides, and Chetap Print's normal production script reads the same allow-listed files so later status, migration and deployment commands do not silently discard a component promotion. A full-stack `production.sh deploy` or `update` deliberately clears the three allowed overrides before rebuilding every service; the Ops release ledger must then be reconciled against the new image IDs.
- After replacement, the broker waits for the selected service's health condition. A failed check attempts to restore the prior image for that same service. A successful rollback clears the one-step rollback pointer so the failed image cannot immediately be re-applied by pressing Rollback again. If restoration cannot be verified, the release ledger is marked unknown and an operator must reconcile live state before another operation.
- These IDs are Docker image config IDs on one Docker host, not portable OCI registry manifest digests. Do not treat them as registry provenance or a multi-host artifact solution.
- HMAC artifact attestations are accepted only from a trusted post-validation signer. Never expose `OPS_ARTIFACT_ATTESTATION_SECRET` to PR code, fork jobs, or any test/build process that executes repository-controlled commands.
- Application rollback does not reverse PostgreSQL migrations, object data, queues or external side effects. Database and data recovery remain separate approved workflows.
