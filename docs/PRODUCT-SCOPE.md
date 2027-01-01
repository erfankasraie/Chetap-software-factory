# Chetap Software Factory — Product Scope

## Product goal

Provide an open-source, local-first software factory that a developer can install on a personal laptop or desktop and use to manage the complete software delivery lifecycle: repository setup, change detection, build, test, preview, immutable release creation, local deployment, and controlled deployment to remote servers.

The user's computer is the default control and execution environment. No hosted CI, GitHub Actions Runner, Chetap-operated service, VPS, PostgreSQL server, or cloud account is required for the core workflows.

## Product principles

1. Local-first execution and local ownership of project state.
2. Desktop, CLI, and local web console share one Rust Core.
3. Native build and test execution works without Docker; Docker and Podman are optional backends.
4. Git providers and cloud platforms are optional integrations.
5. A deployment promotes an already verified immutable artifact; it does not rebuild source.
6. Repository manifests are untrusted input and never grant command-execution authority.
7. Component impact analysis may reduce work only when confidence is sufficient; uncertainty expands validation.
8. Privileged deployment actions are explicit, scoped, auditable, and reversible where technically possible.

## Product surfaces

### Desktop application
- Cross-platform Tauri application for Windows, Linux, and macOS.
- Project and repository onboarding.
- Run history, logs, component status, previews, releases, and deployment management.
- Secure local credential integration using OS-provided facilities where available.
- Start/stop and health management for the local Factory service.

### CLI
- Scriptable interface backed by the same Rust Core.
- Project discovery, manifest validation, status, build, test, preview, release, deploy, promote, and rollback commands as those capabilities become available.
- Stable machine-readable output for automation.
- Headless operation without the desktop UI.

### Local web console
- Served locally and bound to loopback by default.
- Used by the Desktop app and available directly in a browser.
- No public network listener by default.
- Remote LAN access requires an explicit opt-in and authentication.

## Core modules

### Project and repository registry
- Register local Git working trees and their remote identities.
- Detect Git provider, default branch, current branch, worktree status, and commit SHA.
- Support multiple projects and worktrees.
- Never modify user changes without an explicit operation.
- Keep local project metadata in the Factory state store, not in the source repository unless the user opts in.

### Factory Manifest and component graph
- Read `.chetap/factory.yaml` from an exact working-tree or commit snapshot.
- Validate YAML syntax, schema version, paths, profiles, dependencies, and cross-component contracts.
- Treat all manifest content as untrusted declarative data.
- Resolve changed paths to directly affected components and downstream test impact.
- Expand to a safe broader profile when dependency or contract impact is uncertain.
- Preserve the existing canonical manifest digest and approval/history concepts where they remain useful, without requiring a remote approval service for local workflows.

### Local execution engine
- Run build, test, lint, type-check, and user-approved validation profiles on the user's machine.
- Native process execution is the baseline.
- Docker and Podman are optional isolated execution backends.
- Provide process cancellation, timeouts, concurrency limits, resource limits where supported, structured logs, exit status, and run history.
- Reuse local dependency and build caches.
- Report cache hits, downloads, disk usage, and bandwidth where measurable.
- Do not require a daemon or remote Runner for ordinary local work.

### Git and collaboration integration
- Work with local Git first; GitHub is an optional collaboration provider.
- Inspect branches, commits, diffs, and pull requests when credentials are configured.
- Create branches, push, and create PRs only after explicit user action and appropriate provider authorization.
- Associate local validation evidence with the exact commit SHA.
- Never imply that local test evidence is a GitHub-required check unless it has actually been published through a configured provider integration.
- Support other Git providers through adapters rather than coupling the core to GitHub.

### Preview and review center
- Start local previews for a branch, worktree, or selected component.
- Show the exact commit, changed components, build evidence, logs, and preview URL.
- Support combined previews when component contracts require them.
- Stop and clean up previews safely.
- Optional public sharing can use Cloudflare Tunnel or another provider, but must be opt-in and protected by authentication. An obscure URL is not access control.
- Cloudflare Pages/Workers preview deployment is an optional integration, not the definition of local preview.

### Artifact and release manager
- Produce immutable local artifacts identified by content digest.
- Store source commit, component versions, build profile, dependency/provenance metadata, test evidence, and configuration references in a release manifest.
- Sign release metadata where a signing key is configured.
- Protect active and rollback-target artifacts from garbage collection.
- Distinguish source validation from artifact verification.
- Promote the same artifact across environments without rebuilding.

### Local deployment
- Run applications on the same computer using supported process, systemd, Docker Compose, or Podman Compose deployment adapters.
- Show target, version, health, logs, and deployment history.
- Support explicit stop, restart, promote, and rollback operations.
- Never silently replace an existing local service or overwrite user data.

### Remote SSH deployment
- Register user-owned remote servers through SSH.
- Prefer a constrained deployment endpoint or a restricted SSH account over unrestricted shell access.
- Transfer verified artifacts and signed release metadata.
- Verify digest and policy on the destination before activation.
- Support staged activation, health checks, promotion, and rollback to a retained artifact.
- Keep credentials local and use OS key storage or SSH agent forwarding; never copy private keys into the repository or artifact.
- Database migrations and stateful data recovery are separate from application rollback.

### Integrations
- Provide a first-party Settings → Integrations panel with separate GitHub and Cloudflare connection cards, account identity, permission/resource summary, connection test, reconnect, and disconnect.
- GitHub: connect through the Chetap GitHub App Device Flow, then explicitly select installations and repositories. Support repository metadata, branches, pull requests, comments, and optional checks according to granted App permissions.
- Cloudflare: connect through the Chetap public OAuth client using Authorization Code with PKCE; select accounts/zones/projects after consent. Until the product OAuth client is registered and public, offer a clearly marked advanced fallback for a narrowly scoped API token.
- Store provider credentials in the OS credential manager; keep only opaque references and non-secret metadata in SQLite.
- Provider connection never implies permission to publish code, alter DNS, deploy, or expose a preview. Each consequential remote write is separately reviewed and confirmed.
- Cloudflare: Workers, Pages, DNS, Tunnel, and Access where explicitly configured.
- Docker/Podman: optional container build and runtime.
- SSH: remote deployment.
- Additional Git providers, registries, and deployment targets through adapters.

## Core workflows

### Local change validation
Open project → inspect working tree and exact commit → parse and validate Manifest → calculate impact → run required local profiles → save evidence and logs.

### Pull request workflow
Create or select branch → validate locally → review local preview → push branch → create PR through configured provider → attach truthful validation evidence → update evidence when commit changes.

### Verified release
Select exact source revision → build artifact → calculate digest → verify artifact and required tests → create immutable release manifest → optionally sign release → retain rollback candidate.

### Deployment and promotion
Select verified release → validate target compatibility → transfer artifact → verify digest at destination → preflight → require approval for production → activate → health/smoke check → record outcome and rollback target.

### Rollback
Select retained known-good release → verify target compatibility and configuration → reactivate artifact → run health checks → record audit event. Database rollback is never implied.

## Explicit non-goals

- Requiring or operating a hosted CI Runner fleet.
- Requiring a central Chetap cloud service or VPS.
- Requiring Docker for all build/test workflows.
- Requiring PostgreSQL or Redis for a single-user local installation.
- Replacing GitHub or other Git providers as the source of truth for Git history.
- Providing an unrestricted remote shell or browser terminal.
- Automatically deploying arbitrary PR code to production.
- Exposing local previews publicly by default.
- Claiming that application rollback reverses database migrations.
