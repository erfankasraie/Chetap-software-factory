# Chetap Software Factory — Implementation Roadmap

The roadmap follows the Local-First target architecture in [ARCHITECTURE.md](ARCHITECTURE.md). The user's computer is the default execution environment. Hosted runners and a central Chetap service are not prerequisites.

## Milestone 0 — Architecture and repository transition
- [x] Approve Local-First, Desktop + CLI + local web console product direction.
- [x] Define shared Rust Core and optional provider adapters.
- [x] Preserve the existing Factory Manifest and dependency-aware component model.
- [x] Define GitHub and Cloudflare first-party connection flows and credential boundaries.
- [ ] Audit the current workspace and identify reusable versus transitional Ops code.
- [ ] Establish the Apache-2.0 licensing and third-party attribution review.
- [ ] Define supported OS and minimum runtime requirements.
- [ ] Add architecture decision records for persistence, execution, packaging, and remote deployment.

## Milestone 1 — Local Core Foundation
- [x] Introduce the initial shared Rust Core crate and project-registry API (broader service interfaces remain in progress).
- [x] Introduce the first SQLite schema migration and local database path support (OS data-directory integration is in the CLI).
- [ ] Complete project/repository registration and local Git status discovery.
- [x] Add initial local Git working-tree registration and list/unregister operations.
- [ ] Integrate the existing Manifest crate with exact-commit and working-tree validation.
- [x] Add an initial CLI backed by the shared Core (project add/list/remove).
- [x] Add provider-neutral connection metadata, typed capabilities, SQLite persistence, and an OS credential-store abstraction.
- [ ] Provide structured events, logs, cancellation, and operation history.
- [ ] Run local formatting, tests, and Clippy for the first Core/CLI slice.
- [ ] Prove offline project discovery and manifest validation.

## Milestone 2 — Native Local Execution
- [ ] Implement process-based build/test/lint profiles without Docker.
- [ ] Add safe argument-vector command execution and explicit user approval.
- [ ] Add timeout, cancellation, output bounds, and concurrency controls.
- [ ] Add component impact analysis and conservative fallback behavior.
- [ ] Add dependency/build cache accounting and cleanup.
- [ ] Add optional Docker/Podman execution backend.

## Milestone 3 — Desktop and Local Web Console
- [ ] Add Tauri desktop shell for Windows, Linux, and macOS.
- [ ] Convert existing Next.js Console into a loopback local-service client.
- [ ] Add project dashboard, execution history, logs, and settings.
- [x] Add secure local credential references and integration connection status.
- [ ] Ensure all clients use shared Rust Core contracts.

## Milestone 4 — Preview and Git Collaboration
- [x] Add first-pass GitHub/Cloudflare account linking foundations, credential storage, and resource selection UI (provider app registration and end-to-end validation remain open).
- [ ] Implement local preview lifecycle and port management.
- [ ] Add branch/worktree and exact-commit preview metadata.
- [x] Add the initial GitHub App Device Flow and repository/installation discovery adapter.
- [ ] Extend GitHub integration to branches, PR, commit metadata, and write workflows.
- [ ] Add explicit push and PR creation actions.
- [ ] Add optional authenticated preview sharing through Cloudflare Tunnel/Access.
- [ ] Ensure preview credentials and data are isolated from production.

## Milestone 5 — Immutable Artifacts and Releases
- [ ] Add content-addressed local artifact storage.
- [ ] Add release manifests with source SHA, artifact digest, component versions, config references, and validation evidence.
- [ ] Add optional Ed25519 signing and verification.
- [ ] Add artifact retention and rollback-target protection.
- [ ] Add reproducibility and tamper-detection tests.

## Milestone 6 — Local and Remote Deployment
- [ ] Add local process, systemd, Docker Compose, and Podman Compose target adapters.
- [ ] Add SSH target registration and connectivity preflight.
- [ ] Define constrained remote deployment protocol or broker.
- [ ] Transfer and verify immutable artifacts.
- [ ] Add staged activation, health checks, promotion, and application rollback.
- [ ] Keep database migration recovery separate and explicit.
- [ ] Add audit records and human approval for production changes.

## Milestone 7 — Ecosystem and Distribution
- [ ] Add Windows, Linux, and macOS packaging and update channels.
- [ ] Publish CLI installation packages.
- [ ] Document plugin/provider adapter SDK.
- [ ] Add GitLab and additional provider adapters.
- [ ] Publish contributor, security, governance, and release policies.
- [ ] Establish community issue templates and reproducible bug-report bundles.

## Release gates
- No mandatory hosted runner, cloud account, or VPS.
- No public listener by default.
- No manifest-driven arbitrary shell execution.
- No deployment without digest verification.
- No implicit rebuild during promotion.
- No production mutation without explicit approval, preflight, and audit.
- No claim of rollback safety without retained artifacts and compatibility evidence.
- No fake live telemetry or demo values presented as real.
