# Chetap Ops — Product Scope

## Product goal

Provide one auditable control plane for operating Chetap repositories, local validation, selected-PR previews, component-level releases and production services while minimizing repeated downloads, CPU and memory usage.

## Product modules

### Overview and Infrastructure
- Inventory hosts, agents, service states, queues, caches and active releases.
- Show CPU, memory, swap, disk, Docker/container, network and agent telemetry with freshness.
- Distinguish live, delayed, stale, demo and unavailable data.
- Support maintenance state and workload draining.
- Keep the Host Agent telemetry-only; it is not an execution worker.

### Repository and Local Validation
- Connect GitHub through a dedicated least-privilege App.
- Discover selected repositories, PRs, branches, commits and changed files.
- Pin each selected PR to its immutable head SHA.
- Calculate direct component changes, downstream test impact and upstream test/build prerequisites.
- Detect test profiles from the component manifest and run only impacted profiles.
- Run tests on the Chetap Ops host with one heavy job by default.
- Reuse Cargo, npm, Python, Git mirror and BuildKit caches; expose cache hits, download volume and execution time.
- Apply CPU, memory, disk, process and wall-clock quotas through systemd/cgroups.
- Never run fork PRs or pass production secrets to PR jobs.
- Do not provide a general-purpose shell or browser terminal.

### Preview & Review Center
- Let an authorized operator select a specific PR and exact commit SHA.
- Preview only the requested release units and any required combined components.
- Accept explicit, scoped preview environment values without exposing production secrets.
- Reuse already-built artifacts and caches.
- Display exact SHA, components, URLs, logs, evidence, expiry and resource consumption.
- Rebuild only when the selected PR SHA or relevant component inputs change.
- Clean up preview services and temporary configuration without touching production state.

### Independent Component Releases
- Maintain an explicit runtime release unit for each independently running service.
- Distinguish source components, shared artifacts and runtime services.
- Promote an already-tested immutable artifact by release unit.
- Restart only the target Compose service(s); do not restart unrelated services.
- Keep per-unit release history and a previous known-good artifact digest.
- Roll back one service without changing other services.
- Require migration compatibility checks and approval for database-affecting changes.
- Embedded frontend assets share the release unit of the image in which they are built.

### Operations and Audit
- RBAC, approvals and append-only audit for releases, rollback, maintenance and credential actions.
- Record actor, selected PR/SHA, component, release unit, artifact digest, checks, config identity and outcome.
- Report queue depth, concurrency, CPU/RAM/disk usage, cache effectiveness and bandwidth.

## Core workflows

### Selected PR validation and preview
Select repository + PR → verify and pin exact head SHA → fetch changed paths → calculate test impact and direct release units → run local Quick/Full profiles with resource limits and cache reuse → build only selected artifacts → create requested preview services with preview-only values → show review evidence → expire/clean preview.

### Component promotion
Choose a tested immutable artifact and one release unit → preflight dependency and migration compatibility → approval → update only the target Compose service → health/smoke checks → retain previous artifact for rollback → audit result.

### Component rollback
Select one release unit → verify previous image digest and current compatibility → approval → redeploy that service using the previous digest → service health checks → audit result. Database state is not automatically reverted.

## Non-goals for the current phase
- No full sandbox platform, VM-per-PR, Kubernetes or nested Docker-in-Docker.
- No automatic deployment of every service when one component changes.
- No production secrets or production data in PR validation/preview processes.
- No general-purpose host shell, Docker socket exposure to Console/API or arbitrary public command execution.
- No automatic database downgrade.
