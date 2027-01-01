# ADR: Local-First Software Factory

- Status: Accepted
- Date: 2027-01-01
- Scope: Product identity, runtime topology, execution, and deployment direction

## Context

The repository initially described Chetap Ops as a central self-hosted control plane backed by PostgreSQL, Host Agents, remote execution workers, and a Runner protocol. That model introduces infrastructure and operational costs before an individual developer can build and test a project.

The product goal is broader and more accessible: a developer should be able to install Chetap Software Factory on a personal laptop or desktop and use it without operating a CI server, hosted Runner, VPS, or mandatory cloud service.

## Decision

Chetap Software Factory is an independent, open-source, Local-First product with three user surfaces:

1. Desktop application (Tauri).
2. CLI.
3. Local web console.

All surfaces use one shared Rust Core. The user's computer is the default control plane, execution plane, state store, preview host, and artifact store.

GitHub, Cloudflare, Docker, Podman, registries, and SSH targets are optional adapters. Core local workflows must work without provider credentials or network access.

Native process execution is the baseline. Container execution is optional. SQLite is the default single-user local persistence layer. Remote deployment promotes an already verified artifact and must not rebuild source.

## Consequences

### Positive
- No mandatory hosted CI, Runner, VPS, database service, or Chetap-operated infrastructure.
- Lower entry cost for individual developers, students, and small teams.
- Offline local project discovery, manifest validation, build, and test workflows.
- Better user control over source code, artifacts, and credentials.
- One Rust domain model shared by desktop, CLI, and browser interfaces.
- Remote deployment becomes an optional extension of a working local product.

### Trade-offs
- Native execution uses the user's OS permissions and is not a sandbox.
- Local resource availability and battery/power state affect execution.
- Cross-platform packaging and filesystem behavior require deliberate testing.
- The product must clearly distinguish local validation evidence from provider-hosted required checks.
- Remote deployment security and stateful migration recovery require separate protocols and safeguards.

## Migration rules

- Preserve the Factory Manifest parser, semantic validation, dependency graph, contract registry, and canonical digest.
- Reuse existing Rust API, auth, audit, and policy code only where it fits the local Core; do not preserve a mandatory central API topology for compatibility alone.
- Do not require PostgreSQL or Redis for single-user use.
- Do not require Host Agents or Runner leases for local execution.
- Build and validate local execution before implementing remote deployment.
- Keep deployment, promotion, and rollback disabled until immutable artifact and digest verification are implemented.
- Maintain backwards-compatible migration notes where repository users may have existing Compose deployments.

## Licensing direction

The intended project license is Apache License 2.0, subject to a repository-wide dependency and attribution audit before the license is committed. Third-party code and assets retain their own licenses. Chetap trademarks are not granted by the software license.

## Open questions

- Exact minimum supported OS versions and CPU architectures.
- Whether the local service is always-on or started on demand by Desktop/CLI.
- Which OS credential stores are supported in the first release.
- Whether remote SSH deployment can remain SSH-only or needs a constrained destination-side broker.
- Plugin API stability and process isolation model.
