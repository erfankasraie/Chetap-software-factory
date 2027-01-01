# GitHub App integration (read-only)

Chetap Ops uses a dedicated GitHub App, not a personal access token. The first integration milestone only reads installation repository metadata. It does not request repository contents, pull-request write, Checks, Actions, deployments, webhooks, or organization administration permissions.

## GitHub App permissions

Create a GitHub App with:

- Repository permissions: **Metadata — Read-only** (GitHub requires this permission for repository inventory).
- No organization permissions.
- No webhook events.
- Install it only on the repositories Chetap Ops should inventory; prefer selected repositories over all repositories.

Record the App ID and the Installation ID for the installation. Download a new private key and store it outside the Git repository and outside the .env file.

## Secret file

The API process runs as UID/GID 10001. Make the PEM file readable only by that account:

~~~sh
sudo install -o 10001 -g 10001 -m 0400 /path/to/downloaded-private-key.pem /srv/chetap-ops/secrets/github-app.pem
~~~

Put the following values in the private .env file:

~~~dotenv
OPS_GITHUB_APP_ID=123456
OPS_GITHUB_INSTALLATION_ID=12345678
OPS_GITHUB_PRIVATE_KEY_FILE=/srv/chetap-ops/secrets/github-app.pem
~~~

Do not set the private-key contents in an environment variable. Do not commit the PEM file. The optional Compose overlay mounts the host file read-only:

~~~sh
docker compose -f compose.yaml -f compose.github-app.yaml up -d --build
~~~

The API reads the file at startup, rejects symlinks and group/other-readable key files, and fails startup when only part of the configuration is supplied. With all three settings empty, GitHub remains disconnected and repository sync is disabled.

## Synchronize and inspect

After the API has restarted, sign in to Chetap Ops and open **مخازن**. An Owner, Admin, or Operator can request a sync. The API:

1. Creates a short-lived RS256 App JWT and exchanges it for an installation token.
2. Reads GET /installation/repositories using the fixed GitHub API host, a 25-second request timeout, redirect suppression, and bounded pagination.
3. Upserts repository metadata in one PostgreSQL transaction.
4. Marks repositories no longer visible to this installation as unavailable without deleting their records.
5. Writes an Audit event; the installation token is never returned to the Console or persisted.

The inventory is limited to 5,000 repositories per installation in this first version. Sync attempts are limited to one per five minutes. A provider error or malformed/incomplete response applies no partial inventory changes; the failure state and Audit event are committed together. The UI shows no demo repositories when the App is disconnected.

## API

- GET /api/v1/integrations/github — authenticated integration status.
- GET /api/v1/repositories — authenticated, read-only repository inventory.
- POST /api/v1/integrations/github/sync — Owner/Admin/Operator only; reads GitHub metadata and updates local inventory.

This integration does not clone repositories, read source files, create webhooks, run Actions, change GitHub settings, open PRs, write checks, or trigger builds.
