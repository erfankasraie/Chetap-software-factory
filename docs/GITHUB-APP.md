# GitHub App integration (read-only)

Chetap Ops uses a dedicated GitHub App, not a personal access token. The integration reads installation repository metadata and one repository-owned development configuration file: .chetap/factory.yaml. It does not write to GitHub.

## GitHub App permissions

Configure the App with:

- Repository permissions: **Metadata — Read-only** (required for installation repository inventory).
- Repository permissions: **Contents — Read-only** (required only to read .chetap/factory.yaml from private repositories).
- No organization permissions.
- No webhook events.
- Install it only on the repositories Chetap Ops should inventory; prefer selected repositories over all repositories.

Do not grant Contents: Read & Write, Pull requests, Checks, Actions, Deployments, Administration or any other write permission. Chetap Ops never pushes commits, creates branches, opens PRs, modifies workflows, writes checks or starts GitHub Actions.

After changing the App permissions, update the installation and reinstall the App so the installation token receives the new Contents: Read permission.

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
OPS_GITHUB_PRIVATE_KEY_PATH=/srv/chetap-ops/secrets/github-app.pem
~~~

Do not set the private-key contents in an environment variable. Do not commit the PEM file. The optional Compose overlay mounts the host file read-only:

~~~sh
docker compose -f compose.yaml -f compose.github-app.yaml up -d --build
~~~

The API reads the file at startup, rejects symlinks and group/other-readable key files, and fails startup when only part of the configuration is supplied. With all three settings empty, GitHub remains disconnected and repository inventory synchronization and Manifest discovery are disabled.

## Repository inventory

After the API has restarted, sign in to Chetap Ops and open **مخازن**. An Owner, Admin, or Operator can request an inventory sync. The API:

1. Creates a short-lived RS256 App JWT and exchanges it for an installation token.
2. Reads GET /installation/repositories using the fixed GitHub API host, a 25-second request timeout, redirect suppression, and bounded pagination.
3. Upserts repository metadata in one PostgreSQL transaction.
4. Marks repositories no longer visible to this installation as unavailable without deleting their records.
5. Writes an Audit event; the installation token is never returned to the Console or persisted.

The inventory is limited to 5,000 repositories per installation in this first version. Inventory sync attempts are limited to one per five minutes. A provider error or malformed/incomplete response applies no partial inventory changes; the failure state and Audit event are committed together.

## Manifest discovery and approval

Every repository may declare its development metadata at .chetap/factory.yaml.

Discovery is explicitly per-repository and commit-pinned:

1. Chetap Ops resolves the repository's configured default-branch head through GitHub.
2. It records the full commit SHA.
3. It reads .chetap/factory.yaml using that exact commit SHA as the ref; it never reads a moving branch a second time for file contents.
4. It records the Git blob SHA, parses YAML with the safe Manifest engine, validates semantic rules and computes the RFC 8785 canonical SHA-256 digest.
5. It stores a versioned observation and compares the digest with the last approved baseline.

The Git blob SHA and canonical digest are different identifiers: the blob SHA identifies the exact Git object; the canonical digest identifies normalized Manifest semantics.

A first valid Manifest, or a valid semantic change, becomes **Pending**. A new commit whose canonical digest is identical to the approved baseline inherits the existing approval and advances the versioned catalog without asking for the same approval again. A formatting-only or comment-only change therefore does not require a new approval.

Invalid or missing Manifests are recorded as observations. They block approval of a new version but never delete or replace the last approved component catalog. Provider errors are recorded separately and do not create a fake Manifest snapshot.

Only an Owner or Admin can approve a pending snapshot. Before approval, Chetap Ops resolves the default-branch head again and verifies both the commit SHA and Manifest blob SHA. If the branch moved, approval fails and the Manifest must be discovered again. The candidate is then checked against the connected repositories' currently approved software contracts. Missing providers, conflicting providers or exact-version mismatches block approval.

The approval decision and materialization of the repository-owned component catalog occur in one PostgreSQL transaction. The catalog is versioned by snapshot, and read operations expose only explicitly approved snapshots.

Manifest approval is a human acceptance of repository metadata, not execution permission. It does not authorize any tool, grant Runner access, expose production secrets, select a production Compose service, or enable deployment. Factory tool authorization, repository trust, Runner isolation and production release approval remain independent controls.

Discovery is limited to one repository per request and rate-limited to once per minute per repository. This milestone does not install webhooks, run automatic background scans, clone repositories, or execute build/test profiles.

## API

- GET /api/v1/integrations/github — authenticated integration status and required permissions.
- GET /api/v1/repositories — authenticated repository inventory.
- POST /api/v1/integrations/github/sync — Owner/Admin/Operator; synchronizes repository metadata.
- GET /api/v1/repositories/{repository_id}/manifest — reads latest and approved snapshots plus recent discovery history.
- POST /api/v1/repositories/{repository_id}/manifest/discover — Owner/Admin/Operator; discovers the exact default-branch Manifest.
- POST /api/v1/repositories/{repository_id}/manifest/approve — Owner/Admin only; verifies freshness, validates contracts and approves a pending snapshot.
- GET /api/v1/components/repository-manifests — lists component definitions from approved repository Manifest snapshots.

The existing Factory-owned Chetap Print deployment catalog remains separate. A repository Manifest cannot declare or authorize a production Compose service, host Docker mutation or release approval.
