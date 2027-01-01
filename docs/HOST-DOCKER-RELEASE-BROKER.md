# Host Docker Release Broker

## Purpose and privilege boundary

The broker is a separate Linux service. Ops API can connect to its Unix socket, but it never receives the Docker socket, Docker group membership, or a general command interface.

**The broker account is in the host `docker` group. On a rootful Docker installation this is effectively host-root access.** Treat broker compromise as host compromise. Keep its executable and configuration root-owned, use a dedicated account, and grant access to the socket only to the Ops API container group.

The broker currently allows only these units:

| Release unit | Compose service | Required dependencies |
|---|---|---|
| `server-api-runtime` | `api` | `db`, `redis`, `object-storage` |
| `customer-portal-runtime` | `customer-portal` | none |
| `mqtt-worker-runtime` | `mqtt-worker` | `db`, `emqx` |

Conversion Worker, Release Builder and Release Signer are deliberately not allow-listed. Do not enable them by copying a manifest entry; review their actual production topology first.

## Host prerequisites

Use a stable, root-controlled checkout of `erfankasraie/Chetap-print-server`. The example path is `/srv/chetap-print-server`; replace it with the actual production checkout path. The broker reads the production `.env` file because Compose needs the same interpolation values as the production deployment script. Its service identity therefore has access to the entire production environment file. It also maintains persistent per-unit Compose overrides under `/var/lib/chetap-ops-deployer/compose-overrides` and a shared advisory lock at `/var/lib/chetap-ops-deployer/production.lock`. The Broker and Chetap Print `deploy/production.sh` acquire the same exclusive lock for Compose operations, preventing component promotion from racing with a full deploy, migration or backup. The normal product script reads these exact override files for status, migration and other Compose operations. A full `deploy` or `update` intentionally clears all three allow-listed overrides before rebuilding the complete production stack, then the Ops Console must reconcile the new live image IDs.

Create a dedicated socket group. Its numeric GID must match `OPS_DEPLOYER_GID` in the Ops Compose environment. The example uses 10001, which is also the API container's group ID:

```bash
getent group 10001 || sudo groupadd --system --gid 10001 chetap-ops
getent group chetap-ops
getent group docker
```

If GID 10001 is already owned by another group, choose an unused GID and set `OPS_DEPLOYER_GID` to that value. Do not add unrelated host users to `chetap-ops`.

Create the dedicated broker account and add it to Docker's group:

```bash
getent passwd chetap-ops-deployer || sudo useradd --system --no-create-home --shell /usr/sbin/nologin --gid chetap-ops --groups docker chetap-ops-deployer
```

Grant the broker account read access to the production Compose environment. This file contains production credentials; the group must remain dedicated:

```bash
sudo chgrp chetap-ops /srv/chetap-print-server/.env
sudo chmod 0640 /srv/chetap-print-server/.env
```

The broker does not need write access to the product checkout, and it does not run Docker builds. The systemd `StateDirectory` at `/var/lib/chetap-ops-deployer` holds the persistent overrides; the broker process owns this directory and only writes the three explicitly configured unit files.

## Install the broker

Build from a reviewed Chetap Ops commit with the repository's pinned toolchain once the lockfile is committed:

```bash
cargo build --release -p chetap-ops-deployer
sudo install -o root -g root -m 0755 target/release/chetap-ops-deployer /usr/local/bin/chetap-ops-deployer
sudo install -d -o root -g chetap-ops -m 0750 /etc/chetap-ops
sudo install -o root -g chetap-ops -m 0640 crates/ops-deployer/deployer.example.toml /etc/chetap-ops/deployer.toml
```

Edit `/etc/chetap-ops/deployer.toml` and set `project_directory` and `env_file` to the exact production checkout paths. Keep all six Compose files in every eligible target. This full overlay set is intentional: the API service receives production configuration from the MQTT, EMQX, conversion, object-storage and release-builder overlays even though each request changes only one service.

Install and start the systemd unit:

```bash
sudo install -o root -g root -m 0644 crates/ops-deployer/chetap-ops-deployer.service.example /etc/systemd/system/chetap-ops-deployer.service
sudo systemctl daemon-reload
sudo systemctl enable --now chetap-ops-deployer
sudo systemctl status chetap-ops-deployer --no-pager
sudo stat -c '%A %U:%G %n' /run/chetap-ops-deployer /run/chetap-ops-deployer/ops.sock
```

Expected socket permissions are group-readable/writable for the dedicated `chetap-ops` group, with no access for other users. The API Compose service mounts only this directory read-only and receives the matching numeric supplemental group. Never mount `/var/run/docker.sock` into Ops API or Console.

## Configure Ops API

In the Chetap Ops `.env` file configure:

```dotenv
OPS_DEPLOYER_SOCKET_DIR=/run/chetap-ops-deployer
OPS_DEPLOYER_GID=10001
OPS_ARTIFACT_ATTESTATION_SECRET=<a long random secret>
```

Generate a secret with `openssl rand -hex 32`. The API and trusted artifact attestor must use the same value. Do not put this value into PR jobs, test jobs, fork workflows, or build steps that execute repository-controlled scripts. Only a trusted post-validation signer may access it. Until that attestor is connected, artifact registration must remain unavailable.

Restart only the Chetap Ops API/Console stack after reviewing its Compose diff. This does not deploy or restart any Chetap Print production service.

## Protocol and operational behavior

The broker accepts a length-prefixed JSON request over the Unix socket with one of four operations:

- `ping`: process availability.
- `verify`: prove that an attested `sha256:...` Docker image ID exists locally.
- `inspect`: validate the selected Compose target and dependencies, then report its current image ID and health.
- `apply`: compare the live image with the expected-current image ID, atomically persist the one-service override under `/var/lib/chetap-ops-deployer/compose-overrides/<release-unit>.yaml`, then run `docker compose up -d --no-deps --no-build --pull never <service>`. Every Broker Compose command includes all persisted release-unit overrides.

The allow-list is read from the root-controlled TOML file; callers cannot supply paths, Compose service names, profiles or Docker arguments. The broker serializes mutations. After apply it waits for the target service to be running and healthy (or running where the service intentionally has no healthcheck). A failed health check triggers an attempt to restore the previous image for that same service. Failed restoration is reported as an unknown state and blocks subsequent operations until an operator reconciles the live service.

The image identity used here is Docker's local image config ID. It is content-addressed on this Docker host but is not an OCI registry manifest digest and is not portable to another host. The current flow assumes the attested image has already been transferred to this host by a future trusted build/attestation pipeline.

## Validation before production enablement

1. Verify the service runs as the dedicated account and can read the exact six production Compose files and `.env`.
2. Verify the API container can connect to the Unix socket and no other service has that mount/group.
3. Inspect each allow-listed target and confirm it reports exactly one running container, the intended Compose project and healthy dependencies.
4. Use a non-production Docker project and test both successful replacement and health-check-triggered restoration.
5. Confirm operations are recorded in PostgreSQL and that a requester cannot approve their own operation.
6. Confirm a broker interruption results in an unknown ledger state and that reconciliation reads the actual running image.
7. Only after those checks, configure the trusted attestor and consider enabling Production operations.

No production deployment should be attempted as part of installation. Database migrations, object storage, queues, EMQX state and external side effects are not reverted by this broker.
