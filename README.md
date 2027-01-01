# Chetap Ops

Chetap Ops is the self-hosted operations and software-delivery control plane for Chetap: infrastructure inventory, repository-aware CI, isolated execution, PR preview environments, release management, rollback, backups, and operational audit.

GitHub remains the source of truth for source code, branches, and pull requests. Chetap Ops owns execution, preview lifecycle, artifacts, and controlled operations on Chetap infrastructure. The existing Software Factory concept becomes an execution capability within the wider Ops platform.

## Repository layout

- apps/ops-console — Persian, RTL Next.js operations console.
- crates/ops-api — Rust API bootstrap.
- docs/PRODUCT-SCOPE.md — product scope and workflows.
- docs/ARCHITECTURE.md — system architecture and trust boundaries.
- docs/ROADMAP.md — staged implementation plan.
- docs/SECURITY-BOUNDARIES.md — security rules.

## Run locally

Console:

    cd apps/ops-console
    npm install
    npm run dev

Rust API:

    cargo run -p chetap-ops-api

The API listens on port 8080 by default. Override it with OPS_API_PORT.

## Current status

This is the initial foundation, not a production operations system.

- The console currently uses clearly labelled demonstration data.
- No GitHub App, host agent, runner, database, Cloudflare account, or production server is connected.
- The API exposes liveness and bootstrap integration state only. Readiness intentionally stays unavailable until runtime dependencies are configured.
- No deploy, merge, rollback, host-shell, or destructive action is exposed by this foundation.

Never interpret demo values as live infrastructure state.
