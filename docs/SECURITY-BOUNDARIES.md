# Security Boundaries

Chetap Software Factory runs on a developer-controlled machine but frequently handles untrusted repository content and credentials with deployment privileges. Local-first does not mean trust-everything.

## Local service and UI
- Bind the local service to loopback by default.
- Require an explicit opt-in and authentication before LAN access.
- Protect state-changing local API routes against cross-origin and browser-origin abuse.
- Keep provider credentials out of UI state, URLs, logs, crash reports, and repository files.
- Use OS credential facilities or an encrypted credential store; document fallback behavior.
- Apply least privilege to GitHub Apps, Cloudflare tokens, and SSH accounts.

## Repository and manifest trust
- Treat manifests, scripts, package hooks, build files, and source code as untrusted input.
- A Manifest describes validation intent; it is not an authorization grant.
- Validate schema, paths, symlinks, workspace boundaries, and dependency graph before execution.
- Never evaluate shell command strings assembled from manifest fields.
- Prefer argument-vector execution with explicit working directory and controlled environment.
- Require user approval before running a newly discovered or changed command profile.
- Native execution runs with the user's OS permissions and is not a security sandbox.
- Offer isolated Docker/Podman execution for untrusted code when available; clearly disclose residual host/kernel risks.
- Bound runtime, output, concurrency, CPU, memory, disk, and process count where supported.

## Secrets and provider integrations
- Keep GitHub, Cloudflare, registry, and SSH credentials on the local machine.
- Use provider-specific least-privilege scopes and revocable credentials.
- Never pass provider write credentials into untrusted build/test processes.
- Redact secrets from logs and child-process diagnostics.
- Do not copy SSH private keys to remote targets or store them in Git.

## Artifacts and releases
- Compute a cryptographic digest for every artifact.
- Verify digests after local storage, transfer, and before activation.
- Bind release metadata to source revision, component versions, validation evidence, and configuration references.
- Sign release metadata when signing is configured; distinguish unsigned from verified releases.
- Protect active and rollback-target artifacts from garbage collection.
- Treat database migrations and persistent data recovery separately from application rollback.

## Remote deployment
- Prefer a dedicated unprivileged SSH account and constrained command interface.
- Do not expose a general-purpose public shell or browser terminal.
- Validate target identity, artifact digest, release metadata, allowed operation, and expiry on the destination.
- Require explicit confirmation for production deployment, promotion, rollback, and destructive operations.
- Retain the previous known-good release until post-deploy health checks pass.
- Record actor, target, artifact digest, preconditions, approval, result, and correlation ID.

## Audit and diagnostics
- Record security-sensitive operations with redacted evidence.
- Keep local audit history durable and exportable.
- Diagnostic bundles must exclude credentials, private keys, and secret environment values by default.
- A missing integration, stale status, or failed health check is unknown/unhealthy, never silently healthy.
