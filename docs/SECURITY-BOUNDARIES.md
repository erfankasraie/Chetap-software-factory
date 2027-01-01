# Security Boundaries

## Identity and authorization
- Deny by default.
- Enforce RBAC in the API, not only in the UI.
- Require step-up approval for production promotion, rollback, credential rotation, and destructive maintenance.
- Scope every job and token to repository, commit, host, operation, and expiry.
- Re-check authorization at execution time; queued approval is not perpetual authority.

## PR and preview isolation
- Treat fork PRs and arbitrary PR code as untrusted.
- Never inject production secrets, production database credentials, or host credentials into PR runners.
- Do not share writable host paths or the Docker socket with untrusted workloads.
- Apply CPU, memory, disk, PID, runtime, and concurrency quotas.
- Restrict egress to an explicit allow-list where possible.
- Put Cloudflare Access in front of preview routes before marking them ready.
- Cleanup revokes routes and credentials as well as deleting containers.

## Host Agent
- Outbound authenticated connection only.
- Signed, expiring job envelope and strict operation allow-list.
- Host identity and audience binding.
- No browser-accessible shell, terminal, Docker socket, or arbitrary command endpoint.
- Redact secrets from logs and telemetry.
- Verify integrity of Agent update packages.

## Production safety
- Preview and production use separate networks, credentials, storage, and data.
- Require preflight and human approval for high-impact releases.
- Keep immutable artifact digests and a known rollback target.
- Database changes use expand/contract patterns and tested recovery.
- Maintenance drains workloads and verifies capacity before execution.

## Audit
Every privileged event records actor/service identity, operation and target, authorization scope and approval reference, preconditions and policy decision, job and correlation IDs, timestamps and result, and redacted diagnostic evidence.

Audit records should be append-only from application workflows and exported to protected retention where available.
