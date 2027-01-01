# Chetap Ops — Architecture

## System shape

Chetap Ops is a control plane with a deliberately separate execution plane.

    Browser
      |
    Ops Console (Next.js, RTL)
      |
    Ops API (Rust modular service)
      |                 \
    PostgreSQL         Event / job queue
      |                  |
    Audit + state     Scheduler
                         |
                  signed, scoped jobs
                         |
                   Rust Host Agents
                         |
                 Isolated job runtime
                   /      |       \
              GitHub   OCI cache   Preview runtime
                                      |
                                Cloudflare Tunnel
                                      |
                                Cloudflare Access

## Components

### Ops Console
- Next.js App Router, TypeScript, responsive RTL Persian interface.
- Calls the Ops API; it never holds infrastructure credentials.
- Distinguishes live, stale, demo, and disconnected data.
- Uses role-aware navigation and hides unavailable actions rather than presenting fake success states.

### Ops API
- Rust service; owns authentication integration, authorization, validation, orchestration, audit, and read models.
- Exposes typed operations, not arbitrary shell or Docker commands.
- Applies idempotency keys to retryable mutations.
- Records actor, target, scope, preconditions, approval, outcome, and correlation ID.
- Readiness stays false until dependencies and migrations are confirmed.

### Scheduler and job queue
- Persists requested work before dispatch.
- Enforces concurrency, per-host quotas, expiry, cancellation, and retry policy.
- Produces short-lived signed job envelopes with target host, allowed operation, commit SHA, resource limits, and expiry.
- Never forwards GitHub write tokens or production secrets to untrusted job containers.

### Rust Host Agent
- Outbound authenticated connection; no public inbound management port is required.
- Reports heartbeat and host telemetry.
- Accepts only signed, scoped jobs and validates expiry, host binding, operation allow-list, and resource limits.
- Does not expose Docker socket or host shell to the browser or API users.
- Runs untrusted PR code in disposable isolated environments with restricted credentials and network egress.

### GitHub Connector
- Prefer a dedicated GitHub App over a long-lived personal token.
- Read repository/PR metadata and changed files; request only required write permissions for Check Runs and comments.
- Pin every operation to a repository identity and commit SHA.
- Return build/test status to GitHub without using GitHub Actions as the execution host.

### Artifact and cache layer
- Local OCI registry for container images.
- BuildKit cache and dependency mirrors where practical.
- Artifacts are immutable and addressed by digest.
- Retention protects active releases and rollback targets from garbage collection.
- Record download volume and cache effectiveness to control bandwidth.

### Preview networking
- Use a managed Cloudflare Tunnel per environment or trust boundary where practical; route multiple short-lived hostnames through controlled ingress.
- Create preview DNS records and Cloudflare Access applications/policies through the Cloudflare API.
- Access policy is deny-by-default and allow-lists approved team identities.
- Preview services have no open public ports.
- Remove routes, DNS, Access objects, tokens, containers, volumes, and test data during cleanup.
- Use a stable API only when impact analysis proves contract compatibility. Otherwise create a combined preview.

## State boundaries

PostgreSQL is the durable source of truth for hosts, agents, repositories, components, dependencies, jobs, attempts, previews, artifacts, release manifests, approvals, users, roles, audit events, backup policies, and restore evidence.

Redis may be used for ephemeral coordination, caching, and rate limits. It is not the only copy of durable job or release state.

Large logs and artifacts live in object or OCI storage; PostgreSQL stores metadata and integrity digests.

## Domain invariants

1. Every build, preview, approval, and release is bound to an immutable commit SHA.
2. A new PR commit invalidates approval for the previous SHA.
3. A preview is not reviewable until isolated, Access-protected, and smoke-checked.
4. Missing heartbeat or metrics mean unknown, never healthy.
5. Production and preview credentials, databases, storage, and networks are separate.
6. A release references immutable artifact digests, not mutable tags alone.
7. Rollback never implies database rollback; migration compatibility is assessed independently.
8. Every privileged operation has actor, scope, preflight, audit event, and reported outcome.

## Initial deployment topology

Start with one Ops Console, one Rust Ops API, PostgreSQL, optional Redis, and Rust Host Agents on selected hosts. Keep the control plane outside the trust boundary of arbitrary PR build containers. Production hosts must not be reachable from PR job networks.
