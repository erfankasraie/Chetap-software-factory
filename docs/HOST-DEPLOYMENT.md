# Host Deployment

This guide deploys Chetap Ops from the repository's `main` branch using Docker Compose.

## Requirements

- Linux host with Git, Docker Engine, the Docker Compose v2 plugin, curl, OpenSSL, and Python 3.
- The deployment account can access the Docker daemon.
- A clean Git checkout of this repository. The script intentionally refuses non-`main` branches and local Git changes.

## First deployment

Clone the repository on the target host and run:

```sh
git clone https://github.com/erfankasraie/Chetap-software-factory.git
cd Chetap-software-factory
bash scripts/deploy.sh deploy
```

On first run, the script creates a private `.env` file (permissions 0600) from `.env.example`, generates independent random PostgreSQL and one-time Owner bootstrap secrets, validates Compose configuration, builds the Console/API images, starts the services, and waits for API liveness, database readiness, and the Console login page.

The generated `OPS_BOOTSTRAP_TOKEN` is only for creating the first Owner. Use it once with `POST /api/v1/auth/bootstrap`, then remove it from the runtime `.env` and restart the API. Do not use it as the Owner's login password. Store the Owner email/password in your password manager.

## Updating

Run the same script after a release has landed in `main`:

```sh
bash scripts/deploy.sh update
```

The script fetches `origin/main`, performs a fast-forward-only update, validates the Compose configuration, rebuilds changed images, and recreates services as needed. It refuses to deploy a feature branch or overwrite local Git changes.

The existing `.env` is preserved. PostgreSQL and Redis named volumes are preserved. The script never runs `docker compose down -v`, prunes Docker resources, resets the database, or deletes application data.

Optional Redis profile:

```sh
bash scripts/deploy.sh update --with-cache
```

## Operations

```sh
bash scripts/deploy.sh status
bash scripts/deploy.sh logs
```

The Compose ports remain loopback-bound by default (Console 13000, API 18080, PostgreSQL 15432). Put the Console behind a separately managed TLS reverse proxy; do not expose the API or PostgreSQL publicly. When the browser reaches the Console over HTTPS, set `OPS_COOKIE_SECURE=true` in `.env` and rerun the deployment script.

## Safety and recovery

- Keep `.env` and any GitHub App private key outside source control.
- Back up the PostgreSQL volume before database migrations or other consequential upgrades.
- SQLx migrations run automatically when the API starts. This script does not attempt an automatic database rollback.
- If health checks fail, inspect `bash scripts/deploy.sh logs` before retrying.
- The script does not configure DNS, TLS, firewall rules, systemd, or Cloudflare Tunnel/Access. Those remain explicit infrastructure tasks.
