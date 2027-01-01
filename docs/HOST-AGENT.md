# Rust Host Agent

The initial `chetap-ops-agent` binary is a deliberately narrow Linux host identity and telemetry client. It can enroll once, keep its Ed25519 private key on the host, and periodically send signed heartbeats. It has **no shell, Docker, job polling, command execution, file transfer, update, or host-mutation capability**.

## Build

From the repository root:

```sh
cargo build --release -p chetap-ops-agent
```

The binary is produced at `target/release/chetap-ops-agent`. A minimal non-root container image can also be built with:

```sh
docker build -f crates/ops-agent/Dockerfile -t chetap-ops-agent:local .
```

## Create an enrollment token

An authenticated Owner, Admin, or Operator calls `POST /api/v1/hosts/enrollment-tokens` with the intended inventory `host_name`. Tokens are single-use and expire after 15 minutes. Keep the plaintext token out of shell history, logs, tickets, and chat.

The API base URL must use HTTPS when accessed remotely. HTTP is accepted only for localhost/loopback development. The Agent disables HTTP redirects so enrollment credentials are never forwarded to a redirect target.

## Enroll a host

Create a dedicated, unprivileged service account and state directory:

```sh
sudo useradd --system --home-dir /var/lib/chetap-ops-agent \
  --create-home --shell /usr/sbin/nologin chetap-ops-agent
sudo install -d -o chetap-ops-agent -g chetap-ops-agent -m 0700 \
  /var/lib/chetap-ops-agent
sudo install -m 0755 target/release/chetap-ops-agent \
  /usr/local/bin/chetap-ops-agent
```

Read the one-time token without echoing it, then pass it only through the process environment:

```sh
read -rsp "Enrollment token: " OPS_AGENT_ENROLLMENT_TOKEN
printf '\n'
export OPS_AGENT_ENROLLMENT_TOKEN
sudo --preserve-env=OPS_AGENT_ENROLLMENT_TOKEN -u chetap-ops-agent \
  /usr/local/bin/chetap-ops-agent enroll \
  --server https://ops.example.com \
  --host-name redlab \
  --hostname "$(hostname)" \
  --platform linux \
  --architecture "$(uname -m)" \
  --version 0.1.0 \
  --state-dir /var/lib/chetap-ops-agent
unset OPS_AGENT_ENROLLMENT_TOKEN
```

Replace the example API URL and inventory name with the values for the host. Do not put the enrollment token in command-line arguments. Enrollment stores a 32-byte Ed25519 private key as `agent-key.bin` with exact mode `0600`; new state directories are created with exact mode `0700`, while an existing directory must already have that exact mode or enrollment stops without changing its permissions. Symlinks (including dangling links) are rejected for the state, key, and lock paths. The state file is written atomically with mode `0600`. Only the public key is sent to Ops.

## Run continuously with systemd

Install the example unit:

```sh
sudo install -m 0644 crates/ops-agent/chetap-ops-agent.service.example \
  /etc/systemd/system/chetap-ops-agent.service
sudo systemctl daemon-reload
sudo systemctl enable --now chetap-ops-agent
sudo systemctl status chetap-ops-agent
```

Logs are available with:

```sh
journalctl -u chetap-ops-agent -f
```

The service runs as `chetap-ops-agent`, has no Linux capabilities, uses a read-only system view, and can write only to its state directory. Its default heartbeat interval is 30 seconds. The interval can be set between 5 and 3600 seconds.

## State and recovery

- `agent-key.bin`: raw Ed25519 seed, owner-only permissions; never copy it into Git or support bundles.
- `agent-state.json`: Agent ID, API base URL, host identity, version, and last reserved heartbeat sequence; contains no private key or enrollment token.
- `agent.lock`: regular file with exact mode `0600`, protected by an exclusive advisory lock so two Agent processes cannot share one state directory or race heartbeat sequence numbers.
- The sequence is persisted before each request. A crash may create a harmless sequence gap, but the Agent will not intentionally reuse a sent sequence.
- Network and server errors are retried on the next interval. Authentication, enrollment, or sequence conflicts stop the process and require operator review.
- Ctrl+C and SIGTERM trigger a clean shutdown; the process releases its exclusive state-directory lock.
- The Agent sends uptime, Linux load average, and memory totals when `/proc` exposes them. Missing metrics are omitted.

This is the first host-side Agent slice. Automatic installation, updates, remote jobs, shell access, Docker integration, and privileged operations are intentionally out of scope.


## Host Agent versus Job Runner

The Host Agent and Job Runner are separate identities and processes. The Host Agent remains a telemetry-only service: it enrolls against one host, stores its own Ed25519 key, and sends signed host heartbeats. It never polls or claims Jobs.

A future Runner process must be provisioned separately on an enrolled host and use its own Ed25519 keypair and one-time Runner enrollment token. The Runner API protocol is documented in [RUNNER-PROTOCOL.md](RUNNER-PROTOCOL.md). It uses signed, sequence-protected heartbeats, atomic claims, short leases and bounded result reports. No Runner executable or command-execution capability is included in the current milestone; do not add shell or Docker access to the Host Agent.
