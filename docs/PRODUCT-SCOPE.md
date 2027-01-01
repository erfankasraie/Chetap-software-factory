# Chetap Ops — Product Scope

## Product goal

Provide one auditable control plane for operating Chetap repositories, build infrastructure, preview environments, releases, and production services. Reduce repetitive manual server work while making every consequential action attributable, scoped, and reversible where possible.

## Product modules

### Overview
- One view of hosts, agents, runners, services, queues, storage, deployments, backups, and active incidents.
- Distinguish live telemetry, delayed telemetry, stale data, demo data, and unavailable integrations.
- Show freshness timestamps and the source of every operational signal.
- Missing telemetry is unknown, never healthy.

### Infrastructure
- One-time host enrollment using short-lived credentials and host-held Ed25519 identity.
- Signed, replay-protected Agent heartbeats and explicit telemetry freshness.
- Authenticated host inventory and role-gated enrollment-token management.
- Register hosts and identify roles, capacity, labels, region, and maintenance state.
- Observe CPU, memory, swap, disk, Docker/container state, network, database, Redis, object storage, and agent heartbeat.
- Track service dependencies and host placement.
- Support maintenance mode, drain, safe restart, and controlled maintenance.
- Keep diagnostics allow-listed and audited.

### Repository and CI
- Connect GitHub through a dedicated least-privilege GitHub App.
- Discover repositories, branches, PRs, commits, changed files, and required checks.
- Maintain component manifests and dependency graph so only affected components are built and tested.
- If impact analysis is uncertain, expand validation rather than silently skipping checks.
- Run builds and tests on isolated self-hosted workers.
- Publish results as GitHub Check Runs/statuses.
- Support Quick, Full, Integration, Release, Regression, and hardware-acceptance profiles.
- Cache dependencies and build layers locally; expose cache hits, downloads, and bandwidth usage.

### Preview & Review Center
- List PRs and pin every run to an immutable commit SHA.
- Let an authorized reviewer request a preview for a selected PR.
- Detect affected components and decide whether frontend-only, backend-only, or combined preview is required.
- Build and test before exposing the preview.
- Create an isolated environment with test-only data, credentials, network, and resource quotas.
- Provision a predictable hostname and route through Cloudflare Tunnel.
- Protect the hostname with a Cloudflare Access application and explicit allow policy.
- Show URL, exact SHA, components, evidence, logs, resource use, creation time, expiry, and owner.
- Rebuild on a new PR commit; invalidate approval for the previous SHA.
- Provide desktop/mobile review, base-vs-PR comparison, optional visual regression, and review notes.
- Sleep or remove environments automatically; clean up when a PR is closed or merged.
- An obscure URL is not authentication. Access must be enforced at the edge.

### Artifacts and releases
- Build immutable artifacts identified by source commit and content digest.
- Store a release manifest containing component versions, image digests, config version, migrations, checks, approvals, and provenance.
- Separate Preview, Staging, and Production.
- Run preflight checks before release and smoke checks afterward.
- Support controlled promotion and release history.
- Roll back stateless services to a previous known-good artifact and configuration.
- Treat database rollback separately: use expand/contract migrations, backups, and explicit compatibility checks.

### Backups and recovery
- Inventory backup policies and last successful backup.
- Report backup age, retention, size, and destination.
- Provide restore drills and recovery evidence.
- Never claim a backup is recoverable until a restore test proves it.

### Operations and audit
- Append-only audit trail for users, agents, hosts, approvals, deployments, and privileged actions.
- RBAC, step-up authentication for sensitive actions, and approval gates.
- Notifications for failures, stale telemetry, expiring previews, backups, and deployments.
- Scheduled maintenance with drain/preflight/execute/verify steps.
- Diagnostic console limited to typed, allow-listed actions; no general-purpose public shell.

## Core workflows

### PR preview
Select repository and PR → pin head SHA → calculate impact → run checks → build artifacts → provision isolated environment → create DNS and Tunnel route → apply Access policy → smoke checks → UI review → approve exact SHA → clean up when PR closes or merges.

### Production release
Select a reviewed artifact → validate release manifest → preflight → required approval → promote to staging/production → verify health and smoke tests → retain rollback target → close release with audit record.

### Host maintenance
Schedule maintenance → verify spare capacity and backups → stop new scheduling → drain workloads → run bounded action → verify host and service health → re-enable scheduling.

## Non-goals for the first milestone
- No general-purpose SSH or shell terminal in the browser.
- No direct Docker socket access from the web application.
- No automatic production deploy from an arbitrary PR.
- No production database or production secrets in PR previews.
- No destructive action without authorization, preconditions, and audit.
- No assumption that every service can be rolled back independently of its database schema.
