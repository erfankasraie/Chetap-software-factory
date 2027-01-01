# Security Boundaries

Chetap Software Factory runs on a developer-controlled machine but frequently handles untrusted repository content and credentials with deployment privileges. Local-first does not mean trust-everything.

## Local service and UI
- Bind the local service to IPv4 loopback by default and reject unexpected Host values or ports.
- Create a fresh per-process session secret at startup; keep it in memory only and never persist it.
- Return the session secret only from a no-store bootstrap endpoint after exact trusted-Origin validation; require it in a dedicated header on every local API route except health and the one-time OAuth callback.
- Compare session tokens in constant time and invalidate them whenever the service restarts.
- Protect state-changing local API routes against cross-origin and browser-origin abuse; CORS is an additional browser control, not the authentication mechanism.
- Never expose the local API through a LAN, reverse proxy, public tunnel, or port-forward in the current MVP.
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
- Use GitHub App Device Flow and Cloudflare OAuth Authorization Code with PKCE for first-party account linking.
- Never embed an OAuth client secret, GitHub App private key, or Cloudflare signing secret in desktop binaries or source repositories.
- Store tokens in the OS credential manager/keychain; SQLite may contain only opaque credential references and non-secret connection metadata.
- Never put credentials in browser storage, URLs, repository files, environment dumps, process arguments, build/test child-process environments, logs, crash reports, or diagnostic bundles.
- The local service owns OAuth callbacks, token exchange, refresh, revocation, and provider API calls; the UI receives only safe connection metadata.
- Validate OAuth state and PKCE; bind callback handling to the exact pre-registered loopback host, fixed port, and path, and reject unexpected Host values. Use one-time, short-lived transactions. Cloudflare HTTP loopback compatibility remains a release gate; do not weaken callback validation if the provider rejects it.
- Use least-privilege scopes and explicit resource selection. Do not request broad permissions by default.
- Redact authorization headers and token-shaped values at every logging boundary.
- Disconnect deletes local credential material and metadata and offers provider-side revocation where supported.
- Provider credentials must never be inherited by untrusted build/test processes.
- A missing, expired, or revoked integration is disconnected/needs-attention, never silently treated as healthy.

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
