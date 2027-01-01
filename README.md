# Chetap Software Factory

**Your Computer. Your Factory. Your Deployment.**

Chetap Software Factory is an open-source, local-first software delivery platform. It helps developers manage repositories, validate changes, build immutable artifacts, review local previews, and deploy verified releases to their own machines or remote servers.

The developer's computer is the default execution environment. A hosted CI service, GitHub Actions Runner, Chetap cloud account, VPS, or always-on control plane is not required.

## Product principles

- **Local-first:** builds, tests, previews, artifacts, and state live on the user's machine by default.
- **No mandatory runners:** native local execution is the baseline; Docker and Podman are optional execution backends.
- **No mandatory cloud:** GitHub, Cloudflare, and other providers are integrations, not prerequisites.
- **One verified artifact:** deploy the exact artifact that passed validation; do not rebuild during promotion.
- **Component-aware:** use the repository-owned `.chetap/factory.yaml` manifest and dependency contracts to validate only affected components, expanding validation when impact is uncertain.
- **Safe by default:** untrusted repository code is not treated as trusted configuration; production actions require explicit authorization and audit.
- **Open and extensible:** keep the core usable without proprietary hosted services and provide documented integration boundaries.

## Product surfaces

- **Desktop:** a Tauri application for project management, build/test runs, previews, releases, and deployment.
- **CLI:** scriptable access to the same Rust core for terminals, automation, and headless machines.
- **Local Web Console:** a loopback-only dashboard served by the local core; it is not a separately hosted control plane.
- **Integrations:** GitHub for repository collaboration; Cloudflare for optional Workers, Pages, DNS, and Tunnel workflows; SSH for remote deployment; Docker/Podman for optional container execution.

Desktop, CLI, and the local web console must share the same Rust domain logic and state model.

## Architecture at a glance

```text
Desktop UI / CLI / Local Web Console
                 |
            Rust Core
                 |
  +--------------+----------------+
  |              |                |
Project       Local           Release &
Registry      Execution       Artifact Store
  |           Build/Test          |
Git &         Preview         Verification
Manifest      Runtime             |
  |              |            Deploy Engine
  +--------------+----------------+
                 |
       Optional Integrations
       GitHub / Cloudflare / SSH
       Docker / Podman
```

## Repository layout

- `apps/desktop` — planned Tauri desktop shell.
- `apps/ops-console` — existing Ops console; transition it into the local web console.
- `apps/factory-console` — standalone local console for GitHub/Cloudflare account linking and confirmed Manifest-driven Build/Test runs.
- `apps/factory-desktop` — Tauri 2 desktop shell embedding the statically exported Console and managing the shared local service lifecycle.
- `crates/factory-core` — shared Rust domain core, SQLite project/provider registry, PKCE primitives, and OS credential-store abstraction.
- `crates/factory-local-service` — loopback-only API for provider connections, project discovery, session bootstrap, and one-time execution plans.
- `crates/factory-provider-github` and `crates/factory-provider-cloudflare` — separate provider adapters.
- `crates/factory-cli` — CLI for project registration and explicit local profile execution.
- `crates/factory-manifest` — existing safe parser, semantic validator, dependency graph, contract registry, workspace path checks, and canonical digest for repository-owned manifests.
- `crates/factory-executor` — shell-free native execution planner/runner for typed Cargo, Node package scripts, pytest, and Ruff steps.
- `crates/ops-api` — existing Rust API foundation; to be refactored into a loopback local service rather than a mandatory remote control plane.
- `crates/ops-agent` — existing Host Agent foundation; retain only where a remote, constrained deployment endpoint is justified.
- `docs/PRODUCT-SCOPE.md` — product scope and workflows.
- `docs/ARCHITECTURE.md` — target architecture and trust boundaries.
- `docs/ROADMAP.md` — implementation milestones.
- `docs/SECURITY-BOUNDARIES.md` — security requirements.
- `docs/PROVIDER-CONNECTIONS.md` — accepted integration architecture and credential model.
- `docs/INTEGRATIONS-DEVELOPER-SETUP.md` — provider app registration and local development setup.
- `docs/DESKTOP-RELEASES.md` — updater key custody, signed release workflow, bootstrap update compatibility, and platform signing requirements.
- `docs/LOCAL-EXECUTION.md` — supported local tools, process limits, and the native execution trust boundary.
- `docs/LOCAL-FIRST-FACTORY-ARCHITECTURE.md` — accepted architectural direction and migration decisions.

## License

The project is licensed under [Apache License 2.0](LICENSE). Third-party dependencies and assets retain their respective licenses; dependency and attribution checks are part of the release process. The Chetap name and logos are not granted under the software license.

## Current implementation status

This repository is an evolving foundation. The local-first product direction is now the target architecture; the existing Ops API, console, Host Agent, PostgreSQL, Redis, and Runner protocol are legacy foundation pieces and must not be mistaken for a completed local-first product.

The initial Core/CLI slice now includes a native execution path driven by the repository-owned Manifest. The first Tauri desktop shell now embeds the same Console UI and starts/stops the same Rust local service within the desktop lifecycle; it does not introduce a second API implementation or a separately installed service binary. Native Linux x86_64, Windows x86_64, macOS Apple Silicon, and macOS Intel installer pipelines are in place. A Tauri signed updater and tag-triggered draft-release workflow are implemented; production publication remains gated on maintainer-managed updater signing keys and a manual draft review. The executor builds fixed argument vectors for Cargo, npm/pnpm/yarn scripts, pytest, and Ruff; validates workspace paths; applies per-step timeouts and bounded output capture; and requires an explicit `--execute` flag after the default dry-run plan. The local Console can list projects, create a five-minute server-held plan, show the exact commands, and execute that one-time plan only after explicit approval. A process-local session secret protects all local API routes except health and the PKCE callback. Container builds remain unavailable until an optional backend is added. Native execution is not a security sandbox and must only run code the local user trusts.

Provider connection foundations include OS-backed credential storage, SQLite connection metadata, OAuth PKCE/state validation, GitHub App Device Flow, a Cloudflare OAuth adapter, a loopback API, and a standalone Integrations Console. Provider registration, end-to-end validation, and automated CI confirmation are still pending. Signed desktop updater integration and native installer CI are implemented. The first public updater-enabled release, Windows Authenticode signing, macOS Developer ID signing/notarization, previews, immutable application artifacts, and remote deployment remain separate release milestones.

No production deployment is enabled by this architecture decision. No existing demo state should be interpreted as live infrastructure state.

## First local CLI slice

The initial Rust Core includes a SQLite-backed local project registry. It registers existing Git working trees without changing their files.

Build and test the core:

```sh
cargo fmt --all --check
cargo test -p chetap-factory-core
cargo clippy -p chetap-factory-core --all-targets -- -D warnings
```

Register this repository as a local project and list registrations:

```sh
cargo run -p chetap-factory-cli -- project add .
cargo run -p chetap-factory-cli -- project list
```

To isolate the local database during development:

```sh
cargo run -p chetap-factory-cli -- --data-dir /tmp/chetap-factory-dev project add .
```

The registry stores metadata only. Removing a registration never deletes or modifies the project directory.

Plan or execute a component profile from its repository-owned Manifest (replace `<project-id>` with an ID from `project list`):

```sh
# Review the resolved commands; nothing is executed.
cargo run -p chetap-factory-cli -- run <project-id> --component api --profile quick

# Explicitly approve and execute the profile.
cargo run -p chetap-factory-cli -- run <project-id> --component api --profile quick --execute
```

See [docs/LOCAL-EXECUTION.md](docs/LOCAL-EXECUTION.md) for supported tools and the local execution trust boundary.

## GitHub and Cloudflare integrations

The standalone local console and API are available as an implementation slice. Follow [docs/INTEGRATIONS-DEVELOPER-SETUP.md](docs/INTEGRATIONS-DEVELOPER-SETUP.md) to register the first-party GitHub App and Cloudflare OAuth client, configure local environment variables, and run both processes. Until the OAuth clients are registered and automated build/test checks pass, treat provider connections as development-only. The local API must remain loopback-only.

## Development

Existing foundation workflows and Compose instructions are documented in [docs/LOCAL-DEVELOPMENT.md](docs/LOCAL-DEVELOPMENT.md). These are transitional development tools, not runtime prerequisites for end users.

See [docs/ROADMAP.md](docs/ROADMAP.md) for the next implementation steps and [docs/LOCAL-EXECUTION.md](docs/LOCAL-EXECUTION.md) for the native process execution boundary.
