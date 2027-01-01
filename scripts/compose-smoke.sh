#!/usr/bin/env bash
set -Eeuo pipefail

root_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root_dir"

for command_name in docker curl python3; do
  if ! command -v "$command_name" >/dev/null 2>&1; then
    echo "Required command not found: $command_name" >&2
    exit 1
  fi
done

docker compose version >/dev/null

env_file="$(mktemp "${TMPDIR:-/tmp}/chetap-ops-smoke-env.XXXXXX")"
console_body="$(mktemp "${TMPDIR:-/tmp}/chetap-ops-console.XXXXXX")"
health_body="$(mktemp "${TMPDIR:-/tmp}/chetap-ops-health.XXXXXX")"
ready_body="$(mktemp "${TMPDIR:-/tmp}/chetap-ops-ready.XXXXXX")"
system_body="$(mktemp "${TMPDIR:-/tmp}/chetap-ops-system.XXXXXX")"
if [[ -f .env ]]; then
  cp .env "$env_file"
else
  cp .env.example "$env_file"
fi

if ! grep -Eq '^OPS_POSTGRES_PASSWORD=.+$' "$env_file"; then
  echo "OPS_POSTGRES_PASSWORD is missing or empty in .env/.env.example." >&2
  rm -f "$env_file" "$console_body" "$health_body" "$ready_body" "$system_body"
  exit 1
fi

project_name="chetap-ops-smoke-$$"
compose() {
  docker compose --project-name "$project_name" --env-file "$env_file" "$@"
}
compose_started=false

cleanup() {
  local status=$?
  trap - EXIT
  if [[ "$compose_started" == "true" ]]; then
    if [[ "$status" -ne 0 ]]; then
      echo "Compose smoke test failed; collecting service logs." >&2
      compose --profile cache logs --no-color || true
    fi
    # The unique project name ensures only this smoke test's containers and
    # disposable volumes are removed. No shared/default Compose project is touched.
    compose --profile cache down --volumes --remove-orphans >/dev/null 2>&1 || true
  fi
  rm -f "$env_file" "$console_body" "$health_body" "$ready_body" "$system_body"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

ports_output="$(python3 - <<'PY'
import socket

sockets = []
try:
    for _ in range(3):
        sock = socket.socket()
        sock.bind(("127.0.0.1", 0))
        sockets.append(sock)
    print("\n".join(str(sock.getsockname()[1]) for sock in sockets))
finally:
    for sock in sockets:
        sock.close()
PY
)"
mapfile -t host_ports <<< "$ports_output"
if [[ "${#host_ports[@]}" -ne 3 ]]; then
  echo "Could not allocate three temporary loopback ports." >&2
  exit 1
fi

# The smoke test is loopback-only even when the developer's .env or shell
# exports a different bind address or the standard development ports.
export OPS_BIND_ADDRESS=127.0.0.1
export OPS_CONSOLE_HOST_PORT="${host_ports[0]}"
export OPS_API_HOST_PORT="${host_ports[1]}"
export OPS_POSTGRES_HOST_PORT="${host_ports[2]}"

compose --profile cache config --quiet
compose_started=true
compose --profile cache up --build -d

console_url="http://127.0.0.1:${host_ports[0]}"
api_url="http://127.0.0.1:${host_ports[1]}"

wait_for_http() {
  local url="$1"
  local label="$2"
  local output_file="$3"
  local attempt

  for ((attempt = 1; attempt <= 60; attempt++)); do
    if curl --connect-timeout 2 --max-time 5 --fail --silent "$url" -o "$output_file"; then
      printf 'Ready: %s\n' "$label"
      return 0
    fi
    sleep 2
  done

  echo "Timed out waiting for $label at $url" >&2
  return 1
}

wait_for_container_command() {
  local service="$1"
  local label="$2"
  shift 2
  local attempt

  for ((attempt = 1; attempt <= 60; attempt++)); do
    if compose --profile cache exec -T "$service" "$@" >/dev/null 2>&1; then
      printf 'Ready: %s\n' "$label"
      return 0
    fi
    sleep 2
  done

  echo "Timed out waiting for $label in Compose service $service." >&2
  return 1
}

wait_for_http "$console_url/" "Ops Console" "$console_body"
wait_for_http "$api_url/healthz" "Ops API liveness" "$health_body"
wait_for_container_command postgres "PostgreSQL" pg_isready -U chetap_ops -d chetap_ops
wait_for_container_command redis "Redis" redis-cli ping

grep -Eq '"status"[[:space:]]*:[[:space:]]*"ok"' "$health_body" || {
  echo "Unexpected /healthz response." >&2
  exit 1
}

ready_status="$(curl --connect-timeout 2 --max-time 5 --silent --output "$ready_body" --write-out '%{http_code}' "$api_url/readyz")"
if [[ "$ready_status" != "503" ]] || ! grep -q 'runtime_dependencies_not_configured' "$ready_body"; then
  echo "Expected bootstrap /readyz to return HTTP 503 with runtime_dependencies_not_configured; received HTTP $ready_status." >&2
  exit 1
fi

curl --connect-timeout 2 --max-time 5 --fail --silent "$api_url/api/v1/system" -o "$system_body"
grep -Eq '"mode"[[:space:]]*:[[:space:]]*"bootstrap"' "$system_body" || {
  echo "System overview did not report bootstrap mode." >&2
  exit 1
}

for capability in repository_sync ci_execution preview_provisioning release_promotion rollback host_mutations; do
  if ! grep -Eq "\"$capability\"[[:space:]]*:[[:space:]]*false" "$system_body"; then
    echo "Privileged capability unexpectedly enabled or missing: $capability" >&2
    exit 1
  fi
done

echo "Compose smoke test passed: Console, API, PostgreSQL, Redis, and bootstrap safety invariants."
echo "Temporary Console URL: $console_url"
echo "Temporary API URL: $api_url"
