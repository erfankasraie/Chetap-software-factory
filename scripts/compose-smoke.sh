#!/usr/bin/env bash
set -Eeuo pipefail

root_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root_dir"

for command_name in docker curl python3 openssl base64 tail id uname; do
  if ! command -v "$command_name" >/dev/null 2>&1; then
    echo "Required command not found: $command_name" >&2
    exit 1
  fi
done

docker compose version >/dev/null

temp_dir="$(mktemp -d "${TMPDIR:-/tmp}/chetap-ops-smoke.XXXXXX")"
env_file="$temp_dir/.env"
cp "${PWD}/.env" "$env_file" 2>/dev/null || cp .env.example "$env_file"

# Keep this smoke environment deterministic and never inherit live GitHub credentials.
unset OPS_GITHUB_APP_ID OPS_GITHUB_INSTALLATION_ID OPS_GITHUB_PRIVATE_KEY_PATH OPS_GITHUB_PRIVATE_KEY_FILE || true
python3 - "$env_file" <<'PY'
import sys
path = sys.argv[1]
blocked = {"OPS_GITHUB_APP_ID", "OPS_GITHUB_INSTALLATION_ID", "OPS_GITHUB_PRIVATE_KEY_PATH", "OPS_GITHUB_PRIVATE_KEY_FILE"}
with open(path, encoding="utf-8") as handle:
    lines = handle.readlines()
with open(path, "w", encoding="utf-8") as handle:
    for line in lines:
        key = line.partition("=")[0].strip()
        if key not in blocked:
            handle.write(line)
PY
cat >> "$env_file" <<'GITHUB_SMOKE_ENV'
OPS_GITHUB_APP_ID=
OPS_GITHUB_INSTALLATION_ID=
OPS_GITHUB_PRIVATE_KEY_PATH=
GITHUB_SMOKE_ENV

if ! grep -Eq '^OPS_POSTGRES_PASSWORD=.+$' "$env_file"; then
  echo "OPS_POSTGRES_PASSWORD is missing or empty in .env/.env.example." >&2
  rm -rf "$temp_dir"
  exit 1
fi

project_name="chetap-ops-smoke-$(python3 -c 'import os; print(os.getpid())')"
agent_image="${project_name}-host-agent:smoke"
agent_container="${project_name}-host-agent"
compose() {
  docker compose --project-name "$project_name" --env-file "$env_file" "$@"
}
compose_started=false

cleanup() {
  local status=$?
  trap - EXIT
  docker rm -f "$agent_container" >/dev/null 2>&1 || true
  docker image rm "$agent_image" >/dev/null 2>&1 || true
  if [[ "$compose_started" == "true" ]]; then
    if [[ "$status" -ne 0 ]]; then
      echo "Compose smoke test failed; collecting service logs." >&2
      compose --profile cache logs --no-color || true
    fi
    compose --profile cache down --volumes --remove-orphans >/dev/null 2>&1 || true
  fi
  rm -rf "$temp_dir"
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

export OPS_BIND_ADDRESS=127.0.0.1
export OPS_CONSOLE_HOST_PORT="${host_ports[0]}"
export OPS_API_HOST_PORT="${host_ports[1]}"
export OPS_POSTGRES_HOST_PORT="${host_ports[2]}"
export OPS_BOOTSTRAP_TOKEN="$(python3 -c 'import secrets; print(secrets.token_urlsafe(48))')"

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

expect_status() {
  local expected="$1"
  local url="$2"
  local output_file="$3"
  shift 3
  local actual
  actual="$(curl --connect-timeout 2 --max-time 10 --silent --output "$output_file" --write-out '%{http_code}' "$@" "$url")"
  if [[ "$actual" != "$expected" ]]; then
    echo "Expected HTTP $expected from $url; received HTTP $actual." >&2
    cat "$output_file" >&2 || true
    return 1
  fi
}

runner_signed_request() {
  local expected="$1"
  local path="$2"
  local response_file="$3"
  local sequence="$4"
  local request_body="$5"
  local signing_body="$6"
  if [[ -z "$signing_body" ]]; then signing_body="$request_body"; fi
  local signing_input="$temp_dir/runner-signing-$sequence.bin"
  local signature_file="$temp_dir/runner-signature-$sequence.bin"
  {
    printf 'chetap-ops-runner-request-v1\n%s\n%s\n' "$runner_id" "$sequence"
    cat "$signing_body"
  } > "$signing_input"
  openssl pkeyutl -sign -inkey "$temp_dir/runner-private.pem" -rawin \
    -in "$signing_input" -out "$signature_file"
  local signature_base64
  signature_base64="$(base64 -w0 "$signature_file")"
  expect_status "$expected" "$api_url$path" "$response_file" \
    -X POST -H 'content-type: application/json' \
    -H "x-ops-runner-id: $runner_id" \
    -H "x-ops-runner-sequence: $sequence" \
    -H "x-ops-runner-signature: $signature_base64" \
    --data-binary "@$request_body"
}


wait_for_http "$console_url/" "Ops Console redirect" "$temp_dir/console.json"
expect_status 200 "$console_url/login" "$temp_dir/console-login.html"
expect_status 307 "$console_url/" "$temp_dir/console-unauthorized.html"
wait_for_http "$api_url/healthz" "Ops API liveness" "$temp_dir/health.json"
wait_for_http "$api_url/readyz" "Ops API database readiness" "$temp_dir/ready.json"
wait_for_container_command postgres "PostgreSQL" pg_isready -U chetap_ops -d chetap_ops
wait_for_container_command redis "Redis" redis-cli ping

grep -Eq '"status"[[:space:]]*:[[:space:]]*"ok"' "$temp_dir/health.json" || {
  echo "Unexpected /healthz response." >&2
  exit 1
}
grep -Eq '"status"[[:space:]]*:[[:space:]]*"ready"' "$temp_dir/ready.json" || {
  echo "API did not report database/schema readiness." >&2
  exit 1
}

# Private endpoints must reject requests without a session.
expect_status 401 "$api_url/api/v1/system" "$temp_dir/unauthorized.json"
expect_status 401 "$api_url/api/v1/audit" "$temp_dir/unauthorized-audit.json"

bootstrap_payload="$(printf '{"bootstrap_token":"%s","email":"smoke-owner@example.invalid","display_name":"Smoke Owner","password":"Smoke-Owner-Password-2027!"}' "$OPS_BOOTSTRAP_TOKEN")"
expect_status 200 "$api_url/api/v1/auth/bootstrap" "$temp_dir/bootstrap.json" \
  -X POST -H 'content-type: application/json' --data-binary "$bootstrap_payload"

# Bootstrap is strictly one-time, even when the same secret is presented again.
expect_status 409 "$api_url/api/v1/auth/bootstrap" "$temp_dir/bootstrap-again.json" \
  -X POST -H 'content-type: application/json' --data-binary "$bootstrap_payload"

login_payload='{"email":"smoke-owner@example.invalid","password":"Smoke-Owner-Password-2027!"}'
wrong_login_payload='{"email":"smoke-owner@example.invalid","password":"Definitely-Wrong-Password-2027!"}'
# A successful authentication resets earlier failed attempts for that identity.
for attempt in 1 2; do
  expect_status 401 "$api_url/api/v1/auth/login" "$temp_dir/login-preflight-failure-$attempt.json" \
    -X POST -H 'content-type: application/json' --data-binary "$wrong_login_payload"
done
unknown_login_payload='{"email":"missing-operator@example.invalid","password":"Definitely-Wrong-Password-2027!"}'
expect_status 401 "$api_url/api/v1/auth/login" "$temp_dir/login-unknown-user.json" \
  -X POST -H 'content-type: application/json' --data-binary "$unknown_login_payload"
python3 - "$temp_dir/login-preflight-failure-1.json" "$temp_dir/login-unknown-user.json" <<'PY'
import json, sys
known = json.load(open(sys.argv[1], encoding="utf-8"))["error"]
unknown = json.load(open(sys.argv[2], encoding="utf-8"))["error"]
assert known["code"] == unknown["code"] == "invalid_credentials", (known, unknown)
assert known["message"] == unknown["message"], (known, unknown)
PY
expect_status 200 "$api_url/api/v1/auth/login" "$temp_dir/login.json" \
  -X POST -H 'content-type: application/json' --data-binary "$login_payload"

access_token="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["access_token"])' "$temp_dir/login.json")"
if [[ -z "$access_token" ]]; then
  echo "Login response did not include an access token." >&2
  exit 1
fi
auth_header="Authorization: Bearer $access_token"

# Repository inventory is private and remains disconnected without a GitHub App.
expect_status 401 "$api_url/api/v1/repositories" "$temp_dir/repositories-unauthenticated.json"
expect_status 401 "$api_url/api/v1/integrations/github" "$temp_dir/github-status-unauthenticated.json"
expect_status 200 "$api_url/api/v1/repositories" "$temp_dir/repositories-empty.json" -H "$auth_header"
expect_status 200 "$api_url/api/v1/repositories?limit=1000&offset=99999" "$temp_dir/repositories-clamped.json" -H "$auth_header"
expect_status 200 "$api_url/api/v1/integrations/github" "$temp_dir/github-status.json" -H "$auth_header"
python3 - "$temp_dir/repositories-empty.json" "$temp_dir/github-status.json" "$temp_dir/repositories-clamped.json" <<'PY'
import json, sys
repositories = json.load(open(sys.argv[1], encoding="utf-8"))["repositories"]
github = json.load(open(sys.argv[2], encoding="utf-8"))
clamped = json.load(open(sys.argv[3], encoding="utf-8"))
assert repositories == [], repositories
assert clamped["limit"] == 100 and clamped["offset"] == 4900, clamped
assert github["configured"] is False, github
assert github["repository_count"] == 0, github
assert "metadata:read" in github["required_permissions"], github
PY
expect_status 503 "$api_url/api/v1/integrations/github/sync" "$temp_dir/github-sync-unconfigured.json" \
  -X POST -H "$auth_header"

# Component catalog is private and impact analysis requires a synchronized manifest.
expect_status 401 "$api_url/api/v1/components" "$temp_dir/components-unauthenticated.json"
expect_status 401 "$api_url/api/v1/jobs" "$temp_dir/jobs-unauthenticated.json"
expect_status 401 "$api_url/api/v1/runners" "$temp_dir/runners-unauthenticated.json"
runner_unauthenticated_enrollment_payload='{"host_id":"00000000-0000-0000-0000-000000000001","runner_name":"unauthenticated-smoke","allowed_profiles":["quick"],"max_parallel_jobs":1}'
expect_status 401 "$api_url/api/v1/runners/enrollment-tokens" "$temp_dir/runner-enrollment-unauthenticated.json" \
  -X POST -H 'content-type: application/json' --data-binary "$runner_unauthenticated_enrollment_payload"
expect_status 401 "$api_url/api/v1/jobs" "$temp_dir/jobs-create-unauthenticated.json" \
  -X POST -H 'content-type: application/json' -H 'idempotency-key: smoke-job-unauthenticated-1' \
  --data-binary '{"repository_full_name":"erfankasraie/Chetap-print-server","commit_sha":"0123456789012345678901234567890123456789","changed_paths":["app/main.py"]}'
expect_status 401 "$api_url/api/v1/components/sync" "$temp_dir/components-sync-unauthenticated.json" -X POST
expect_status 401 "$api_url/api/v1/components/impact" "$temp_dir/components-impact-unauthenticated.json" \
  -X POST -H 'content-type: application/json' \
  --data-binary '{"repository_full_name":"erfankasraie/Chetap-print-server","changed_paths":["app/main.py"]}'
expect_status 200 "$api_url/api/v1/components" "$temp_dir/components-before-sync.json" -H "$auth_header"
python3 - "$temp_dir/components-before-sync.json" <<'PY'
import json, sys
catalog = json.load(open(sys.argv[1], encoding="utf-8"))
assert catalog["catalog"] is None, catalog
assert catalog["components"] == [], catalog
assert len(catalog["declared_repositories"]) == 2, catalog
PY
pre_sync_impact_payload='{"repository_full_name":"erfankasraie/Chetap-print-server","changed_paths":["app/api/v1/customer_orders.py"]}'
expect_status 409 "$api_url/api/v1/components/impact" "$temp_dir/components-impact-before-sync.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" --data-binary "$pre_sync_impact_payload"
pre_sync_job_payload='{"repository_full_name":"erfankasraie/Chetap-print-server","commit_sha":"0123456789012345678901234567890123456789","changed_paths":["app/api/v1/customer_orders.py"]}'
expect_status 409 "$api_url/api/v1/jobs" "$temp_dir/jobs-before-sync.json" \
  -X POST -H 'content-type: application/json' -H 'idempotency-key: smoke-job-before-sync-0001' \
  -H "$auth_header" --data-binary "$pre_sync_job_payload"
expect_status 200 "$api_url/api/v1/components/sync" "$temp_dir/components-sync.json" \
  -X POST -H "$auth_header"
expect_status 200 "$api_url/api/v1/components" "$temp_dir/components.json" -H "$auth_header"
job_payload='{"repository_full_name":"erfankasraie/Chetap-print-server","commit_sha":"0123456789abcdef0123456789abcdef01234567","changed_paths":["app/api/v1/customer_orders.py"]}'
job_idempotency_key="smoke-job-request-0001"
expect_status 201 "$api_url/api/v1/jobs" "$temp_dir/job-created.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" \
  -H "idempotency-key: $job_idempotency_key" --data-binary "$job_payload"
expect_status 200 "$api_url/api/v1/jobs" "$temp_dir/job-replay.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" \
  -H "idempotency-key: $job_idempotency_key" --data-binary "$job_payload"
different_job_payload='{"repository_full_name":"erfankasraie/Chetap-print-server","commit_sha":"1123456789abcdef0123456789abcdef01234567","changed_paths":["app/api/v1/customer_orders.py"]}'
expect_status 409 "$api_url/api/v1/jobs" "$temp_dir/job-idempotency-conflict.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" \
  -H "idempotency-key: $job_idempotency_key" --data-binary "$different_job_payload"
job_id="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$temp_dir/job-created.json")"
expect_status 200 "$api_url/api/v1/jobs" "$temp_dir/jobs-list.json" -H "$auth_header"
expect_status 200 "$api_url/api/v1/jobs/$job_id" "$temp_dir/job-detail.json" -H "$auth_header"
python3 - "$temp_dir/job-created.json" "$temp_dir/job-replay.json" "$temp_dir/jobs-list.json" "$temp_dir/job-detail.json" <<'PY'
import json, sys
created, replay, listing, detail = [json.load(open(path, encoding="utf-8")) for path in sys.argv[1:]]
assert created["status"] == "queued", created
assert created["idempotent_replay"] is False, created
assert replay["id"] == created["id"] and replay["idempotent_replay"] is True, replay
assert listing["total"] == 1 and len(listing["jobs"]) == 1, listing
assert listing["jobs"][0]["commit_sha"] == "0123456789abcdef0123456789abcdef01234567", listing
assert detail["job"]["status"] == "queued", detail
assert detail["job"]["attempt_count"] == 0, detail
assert detail["job"]["request"]["provider_commit_verification"] == "pending", detail
assert "commands" not in detail and "argv" not in detail, detail
PY
expect_status 200 "$api_url/api/v1/jobs/$job_id/cancel" "$temp_dir/job-cancel.json" \
  -X POST -H "$auth_header"
expect_status 200 "$api_url/api/v1/jobs/$job_id" "$temp_dir/job-cancelled-detail.json" -H "$auth_header"
python3 - "$temp_dir/job-cancelled-detail.json" <<'PY'
import json, sys
detail = json.load(open(sys.argv[1], encoding="utf-8"))["job"]
assert detail["status"] == "cancelled", detail
assert detail["cancel_requested_at"] is not None, detail
PY
expect_status 409 "$api_url/api/v1/jobs/$job_id/retry" "$temp_dir/job-retry-invalid.json" \
  -X POST -H "$auth_header"
curl --connect-timeout 2 --max-time 15 --fail --silent \
  -H "Cookie: chetap_ops_session=$access_token" \
  "$console_url/jobs" -o "$temp_dir/console-jobs.html"
grep -q "درخواست‌های اعتبارسنجی" "$temp_dir/console-jobs.html"
grep -q "$job_id" "$temp_dir/console-jobs.html"

curl --connect-timeout 2 --max-time 15 --fail --silent \
  -H "Cookie: chetap_ops_session=$access_token" \
  "$console_url/components" -o "$temp_dir/console-components-synced.html"
grep -q "کاتالوگ اجزا و وابستگی‌ها" "$temp_dir/console-components-synced.html"
grep -q "server-api" "$temp_dir/console-components-synced.html"
if grep -Eq -- '--locked|--privileged|/var/run/docker.sock' "$temp_dir/console-components-synced.html"; then
  echo "Component Console rendered executable command arguments or privileged runtime details." >&2
  exit 1
fi
python3 - "$temp_dir/components-sync.json" "$temp_dir/components.json" <<'PY'
import json, sys
sync = json.load(open(sys.argv[1], encoding="utf-8"))
catalog = json.load(open(sys.argv[2], encoding="utf-8"))
assert sync["status"] == "synchronized", sync
assert sync["repository_count"] == 2, sync
assert sync["component_count"] == 12, sync
assert catalog["catalog"]["manifest_version"] == sync["manifest_version"], (catalog, sync)
assert catalog["catalog"]["component_count"] == 12, catalog
assert catalog["source_manifest"]["version"] == sync["manifest_version"], (catalog, sync)
assert catalog["source_manifest"]["sha256"] == sync["manifest_sha256"], (catalog, sync)
components = {item["key"]: item for item in catalog["components"]}
assert len(components) == 12, components.keys()
for component in components.values():
    assert "manifest" not in component, component
    assert "argv" not in component, component
    assert "build" not in component, component
    assert "build_step_count" in component, component
assert components["server-api"]["repository"] == "erfankasraie/Chetap-print-server"
assert "server-admin-ui" in components["server-api"]["dependencies"]
assert "server-api" in components["server-customer-portal"]["dependencies"]
assert components["client-hardware-acceptance"]["kind"] == "manual_acceptance"
assert len(components["client-hardware-acceptance"]["manual_gates"]) == 4
assert "quick" not in components["client-hardware-acceptance"]["profiles"]
assert components["server-api"]["build_step_count"] == 1
assert "server-api" in components["server-customer-portal"]["dependencies"]
assert components["server-api"]["repository_available"] is False
PY

api_impact_payload='{"repository_full_name":"erfankasraie/Chetap-print-server","changed_paths":["app/api/v1/customer_orders.py"]}'
expect_status 200 "$api_url/api/v1/components/impact" "$temp_dir/components-impact-api.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" --data-binary "$api_impact_payload"
python3 - "$temp_dir/components-impact-api.json" <<'PY'
import json, sys
impact = json.load(open(sys.argv[1], encoding="utf-8"))
affected = {item["key"] for item in impact["affected_components"]}
assert impact["requires_full_validation"] is False, impact
assert impact["recommended_profile"] == "quick", impact
assert "server-api" in impact["matched_components"], impact
assert {"server-api", "server-customer-portal", "server-conversion-worker", "server-release-builder", "client-legacy-runtime", "client-rust-protocol"}.issubset(affected), affected
required = {item["key"] for item in impact["required_components"]}
assert "server-admin-ui" in required, required
assert "server-admin-ui" not in affected, affected
PY

unknown_impact_payload='{"repository_full_name":"erfankasraie/Chetap-print-server","changed_paths":["unmapped-build-config.yml"]}'
expect_status 200 "$api_url/api/v1/components/impact" "$temp_dir/components-impact-unknown.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" --data-binary "$unknown_impact_payload"
python3 - "$temp_dir/components-impact-unknown.json" <<'PY'
import json, sys
impact = json.load(open(sys.argv[1], encoding="utf-8"))
assert impact["requires_full_validation"] is True, impact
assert impact["recommended_profile"] == "full", impact
assert "unmapped-build-config.yml" in impact["unmatched_paths"], impact
assert "server-api" in {item["key"] for item in impact["affected_components"]}, impact
PY

hardware_impact_payload='{"repository_full_name":"erfankasraie/Chetap-print-client","changed_paths":["epson_scanner.py"]}'
expect_status 200 "$api_url/api/v1/components/impact" "$temp_dir/components-impact-hardware.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" --data-binary "$hardware_impact_payload"
python3 - "$temp_dir/components-impact-hardware.json" <<'PY'
import json, sys
impact = json.load(open(sys.argv[1], encoding="utf-8"))
assert impact["requires_full_validation"] is True, impact
assert "client-hardware-acceptance" in impact["manual_gates"], impact
manual = next(item for item in impact["affected_components"] if item["key"] == "client-hardware-acceptance")
assert manual["manual"] is True, manual
assert len(manual["manual_gates"]) == 4, manual
PY

expect_status 400 "$api_url/api/v1/components/impact" "$temp_dir/components-impact-traversal.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" \
  --data-binary '{"repository_full_name":"erfankasraie/Chetap-print-server","changed_paths":["../secrets.env"]}'

# Synchronizing the same manifest twice must not duplicate repositories, components or edges.
expect_status 200 "$api_url/api/v1/components/sync" "$temp_dir/components-sync-repeat.json" \
  -X POST -H "$auth_header"
expect_status 200 "$api_url/api/v1/components" "$temp_dir/components-repeat.json" -H "$auth_header"
python3 - "$temp_dir/components-repeat.json" <<'PY'
import json, sys
catalog = json.load(open(sys.argv[1], encoding="utf-8"))
assert catalog["catalog"]["repository_count"] == 2, catalog
assert catalog["catalog"]["component_count"] == 12, catalog
assert len(catalog["components"]) == 12, catalog
PY

# The Console must validate the API session server-side and render the
# authenticated operator without exposing the Bearer token to client code.
curl --connect-timeout 2 --max-time 15 --fail --silent \
  -H "Cookie: chetap_ops_session=$access_token" \
  "$console_url/" -o "$temp_dir/console-authenticated.html"
grep -q "Smoke Owner" "$temp_dir/console-authenticated.html" || {
  echo "Authenticated Console did not render the API operator identity." >&2
  exit 1
}
curl --connect-timeout 2 --max-time 15 --fail --silent \
  -H "Cookie: chetap_ops_session=$access_token" \
  "$console_url/components" -o "$temp_dir/console-components.html"
grep -q "کاتالوگ اجزا و وابستگی‌ها" "$temp_dir/console-components.html" || {
  echo "Authenticated Console did not render the component catalog page." >&2
  exit 1
}

curl --connect-timeout 2 --max-time 10 --fail --silent \
  -H "$auth_header" "$api_url/api/v1/auth/me" -o "$temp_dir/me.json"
python3 - "$temp_dir/me.json" <<'PY'
import json, sys
user = json.load(open(sys.argv[1], encoding="utf-8"))
assert user["email"] == "smoke-owner@example.invalid", user
assert "owner" in user["roles"], user
PY

# Only an authenticated operator may mint a one-time Host Agent token.
enrollment_payload='{"host_name":"ops-smoke-agent"}'
expect_status 200 "$api_url/api/v1/hosts/enrollment-tokens" "$temp_dir/enrollment-token.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" --data-binary "$enrollment_payload"
enrollment_token="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["enrollment_token"])' "$temp_dir/enrollment-token.json")"

# Create a disposable Ed25519 identity for the smoke Agent.
openssl genpkey -algorithm ED25519 -out "$temp_dir/agent-private.pem"
openssl pkey -in "$temp_dir/agent-private.pem" -pubout -outform DER -out "$temp_dir/agent-public.der"
public_key_base64="$(tail -c 32 "$temp_dir/agent-public.der" | base64 -w0)"

enroll_payload="$(printf '{"enrollment_token":"%s","host_name":"ops-smoke-agent","hostname":"smoke-host","platform":"linux","architecture":"x86_64","agent_version":"smoke/0.1.0","public_key_base64":"%s"}' "$enrollment_token" "$public_key_base64")"
expect_status 200 "$api_url/api/v1/agents/enroll" "$temp_dir/agent.json" \
  -X POST -H 'content-type: application/json' --data-binary "$enroll_payload"
agent_id="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["agent_id"])' "$temp_dir/agent.json")"

# Sign the exact raw body; the server also enforces a strictly increasing sequence.
printf '%s' '{"sequence":1,"agent_version":"smoke/0.1.0","metrics":{"cpu_percent":1.5,"memory_used_bytes":1024}}' > "$temp_dir/heartbeat.json"
{
  printf 'chetap-ops-agent-heartbeat-v1\n%s\n' "$agent_id"
  cat "$temp_dir/heartbeat.json"
} > "$temp_dir/signing-input.bin"
openssl pkeyutl -sign -inkey "$temp_dir/agent-private.pem" -rawin \
  -in "$temp_dir/signing-input.bin" -out "$temp_dir/heartbeat.sig"
signature_base64="$(base64 -w0 "$temp_dir/heartbeat.sig")"

# A signature must not validate if even one byte of the raw request body changes.
printf '%s' '{"sequence":1,"agent_version":"smoke/0.1.0","metrics":{"cpu_percent":1.6,"memory_used_bytes":1024}}' > "$temp_dir/heartbeat-tampered.json"
expect_status 401 "$api_url/api/v1/agents/heartbeat" "$temp_dir/heartbeat-tampered-response.json" \
  -X POST -H 'content-type: application/json' -H "x-ops-agent-id: $agent_id" \
  -H "x-ops-signature: $signature_base64" --data-binary "@$temp_dir/heartbeat-tampered.json"

expect_status 200 "$api_url/api/v1/agents/heartbeat" "$temp_dir/heartbeat-response.json" \
  -X POST -H 'content-type: application/json' -H "x-ops-agent-id: $agent_id" \
  -H "x-ops-signature: $signature_base64" --data-binary "@$temp_dir/heartbeat.json"

# The same signed sequence must not be accepted twice.
expect_status 409 "$api_url/api/v1/agents/heartbeat" "$temp_dir/heartbeat-replay.json" \
  -X POST -H 'content-type: application/json' -H "x-ops-agent-id: $agent_id" \
  -H "x-ops-signature: $signature_base64" --data-binary "@$temp_dir/heartbeat.json"

# Build and run the real Rust Host Agent against the same local API.
docker build --tag "$agent_image" --file crates/ops-agent/Dockerfile .
agent_enrollment_payload='{"host_name":"ops-smoke-agent-rust"}'
expect_status 200 "$api_url/api/v1/hosts/enrollment-tokens" "$temp_dir/agent-enrollment-token.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" --data-binary "$agent_enrollment_payload"
agent_enrollment_token="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["enrollment_token"])' "$temp_dir/agent-enrollment-token.json")"
agent_state_dir="$temp_dir/rust-agent-state"
mkdir -m 700 "$agent_state_dir"

docker run --rm --network host --read-only --cap-drop ALL \
  --security-opt no-new-privileges:true --pids-limit 64 --memory 128m --cpus 0.5 \
  --user "$(id -u):$(id -g)" \
  -e "OPS_AGENT_ENROLLMENT_TOKEN=$agent_enrollment_token" \
  -v "$agent_state_dir:/var/lib/chetap-ops-agent" \
  "$agent_image" enroll \
  --server "$api_url" \
  --host-name "ops-smoke-agent-rust" \
  --hostname "smoke-host-rust-agent" \
  --platform "linux" \
  --architecture "$(uname -m)" \
  --version "smoke/0.1.0" \
  --state-dir "/var/lib/chetap-ops-agent"
agent_enrollment_token=""

agent_binary_id="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["agent_id"])' "$agent_state_dir/agent-state.json")"
python3 - "$agent_state_dir" <<'PY'
import json, os, stat, sys
from pathlib import Path
directory = Path(sys.argv[1])
assert stat.S_IMODE(os.stat(directory).st_mode) == 0o700
key_path = directory / "agent-key.bin"
state_path = directory / "agent-state.json"
assert stat.S_IMODE(os.stat(key_path).st_mode) == 0o600
assert stat.S_IMODE(os.stat(state_path).st_mode) == 0o600
lock_path = directory / "agent.lock"
assert stat.S_IMODE(os.stat(lock_path).st_mode) == 0o600
assert key_path.stat().st_size == 32
state = json.loads(state_path.read_text(encoding="utf-8"))
assert state["agent_id"]
assert "private_key" not in state
PY

docker run --detach --name "$agent_container" --network host --read-only --cap-drop ALL \
  --security-opt no-new-privileges:true --pids-limit 64 --memory 128m --cpus 0.5 \
  --user "$(id -u):$(id -g)" \
  -e OPS_AGENT_STATE_DIR=/var/lib/chetap-ops-agent \
  -v "$agent_state_dir:/var/lib/chetap-ops-agent" \
  "$agent_image" run --interval-seconds 5 >/dev/null

agent_seen=false
for attempt in {1..30}; do
  if curl --connect-timeout 2 --max-time 5 --fail --silent \
    -H "$auth_header" "$api_url/api/v1/hosts" -o "$temp_dir/hosts-with-rust-agent.json"; then
    if python3 - "$temp_dir/hosts-with-rust-agent.json" "$agent_binary_id" <<'PY'
import json, sys
hosts = json.load(open(sys.argv[1], encoding="utf-8"))
raise SystemExit(0 if any(
    host["name"] == "ops-smoke-agent-rust"
    and host["freshness"] == "fresh"
    and host["agent_count"] == 1
    for host in hosts
) else 1)
PY
    then
      agent_seen=true
      break
    fi
  fi
  sleep 1
done
if [[ "$agent_seen" != "true" ]]; then
  docker logs "$agent_container" >&2 || true
  echo "Rust Host Agent did not publish a fresh heartbeat." >&2
  exit 1
fi

# Runner identity is independent of the Host Agent identity.
runner_host_id="$(python3 - "$temp_dir/hosts-with-rust-agent.json" <<'PY'
import json, sys
hosts = json.load(open(sys.argv[1], encoding="utf-8"))
print(next(host["id"] for host in hosts if host["name"] == "ops-smoke-agent-rust"))
PY
)"
runner_token_payload="$(printf '{"host_id":"%s","runner_name":"smoke-runner-01","allowed_profiles":["quick","full"],"max_parallel_jobs":1}' "$runner_host_id")"
expect_status 200 "$api_url/api/v1/runners/enrollment-tokens" "$temp_dir/runner-enrollment-token.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" --data-binary "$runner_token_payload"
runner_enrollment_token="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["enrollment_token"])' "$temp_dir/runner-enrollment-token.json")"

openssl genpkey -algorithm ED25519 -out "$temp_dir/runner-private.pem"
openssl pkey -in "$temp_dir/runner-private.pem" -pubout -outform DER -out "$temp_dir/runner-public.der"
runner_public_key_base64="$(tail -c 32 "$temp_dir/runner-public.der" | base64 -w0)"
runner_enroll_payload="$(printf '{"enrollment_token":"%s","public_key_base64":"%s"}' "$runner_enrollment_token" "$runner_public_key_base64")"
expect_status 200 "$api_url/api/v1/runners/enroll" "$temp_dir/runner-enrolled.json" \
  -X POST -H 'content-type: application/json' --data-binary "$runner_enroll_payload"
runner_id="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["runner_id"])' "$temp_dir/runner-enrolled.json")"
expect_status 401 "$api_url/api/v1/runners/enroll" "$temp_dir/runner-enrollment-replay.json" \
  -X POST -H 'content-type: application/json' --data-binary "$runner_enroll_payload"

printf '%s' '{"state":"ready"}' > "$temp_dir/runner-heartbeat.json"
printf '%s' '{"state":"busy"}' > "$temp_dir/runner-heartbeat-tampered.json"
runner_signed_request 401 "/api/v1/runners/heartbeat" "$temp_dir/runner-heartbeat-tampered-response.json" \
  1 "$temp_dir/runner-heartbeat-tampered.json" "$temp_dir/runner-heartbeat.json"
runner_signed_request 200 "/api/v1/runners/heartbeat" "$temp_dir/runner-heartbeat-response.json" \
  1 "$temp_dir/runner-heartbeat.json" ""
runner_signed_request 409 "/api/v1/runners/heartbeat" "$temp_dir/runner-heartbeat-replay.json" \
  1 "$temp_dir/runner-heartbeat.json" ""

printf '%s' '{}' > "$temp_dir/runner-claim.json"
runner_signed_request 200 "/api/v1/runners/claim" "$temp_dir/runner-claim-disabled.json" \
  2 "$temp_dir/runner-claim.json" ""
python3 - "$temp_dir/runner-claim-disabled.json" <<'PY'
import json, sys
claim = json.load(open(sys.argv[1], encoding="utf-8"))
assert claim["job"] is None, claim
assert claim["reason"] == "no_eligible_jobs", claim
assert claim["execution_enabled"] is False, claim
PY

# Enable only an isolated smoke fixture; normal API-created Jobs remain non-claimable.
runner_job_payload='{"repository_full_name":"erfankasraie/Chetap-print-server","commit_sha":"2123456789abcdef0123456789abcdef01234567","changed_paths":["app/api/v1/customer_orders.py"]}'
expect_status 201 "$api_url/api/v1/jobs" "$temp_dir/runner-job-created.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" \
  -H 'idempotency-key: smoke-runner-job-0001' --data-binary "$runner_job_payload"
runner_job_id="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$temp_dir/runner-job-created.json")"
compose exec -T postgres psql -v ON_ERROR_STOP=1 -U chetap_ops -d chetap_ops \
  -c "UPDATE ops_jobs SET payload = jsonb_set(jsonb_set(payload, '{execution_enabled}', 'true'::jsonb, true), '{provider_commit_verification}', '\"verified\"'::jsonb, true) WHERE id = '$runner_job_id' AND status = 'queued';" >/dev/null

printf '%s' '{}' > "$temp_dir/runner-claim.json"
runner_signed_request 200 "/api/v1/runners/claim" "$temp_dir/runner-claim-response.json" \
  3 "$temp_dir/runner-claim.json" ""
python3 - "$temp_dir/runner-claim-response.json" "$runner_job_id" <<'PY'
import json, sys
response = json.load(open(sys.argv[1], encoding="utf-8"))
job = response["job"]
assert job["id"] == sys.argv[2], response
assert job["profile"] == "quick", job
assert job["execution_enabled"] is True, job
assert job["commands_included"] is False, job
assert job["lease_token"], job
assert job["attempt_number"] == 1, job
assert job["validation_plan"]["affected_component_keys"], job
assert "argv" not in job and "commands" not in job, job
PY
runner_attempt_id="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["job"]["attempt_id"])' "$temp_dir/runner-claim-response.json")"
runner_lease_token="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["job"]["lease_token"])' "$temp_dir/runner-claim-response.json")"

# The enrolled concurrency limit is one active attempt.
runner_signed_request 200 "/api/v1/runners/claim" "$temp_dir/runner-capacity-claim.json" \
  4 "$temp_dir/runner-claim.json" ""
python3 - "$temp_dir/runner-capacity-claim.json" <<'PY'
import json, sys
response = json.load(open(sys.argv[1], encoding="utf-8"))
assert response["job"] is None, response
assert response["reason"] == "capacity_reached", response
PY

expect_status 200 "$api_url/api/v1/runners" "$temp_dir/runners-busy.json" -H "$auth_header"
python3 - "$temp_dir/runners-busy.json" "$runner_id" <<'PY'
import json, sys
items = json.load(open(sys.argv[1], encoding="utf-8"))["runners"]
runner = next(item for item in items if item["id"] == sys.argv[2])
assert runner["runner_state"] == "busy", runner
assert runner["active_attempts"] == 1, runner
PY

printf '{"attempt_id":"%s","lease_token":"%s"}' "$runner_attempt_id" "$runner_lease_token" > "$temp_dir/runner-renew.json"
runner_signed_request 200 "/api/v1/runners/lease/renew" "$temp_dir/runner-renew-response.json" \
  5 "$temp_dir/runner-renew.json" ""
python3 - "$temp_dir/runner-renew-response.json" <<'PY'
import json, sys
response = json.load(open(sys.argv[1], encoding="utf-8"))
assert response["status"] == "renewed", response
assert response["cancel_requested"] is False, response
assert response["lease_expires_at"], response
PY

printf '{"attempt_id":"%s","lease_token":"%s","outcome":"succeeded","exit_code":0,"summary":"smoke runner completed a verified fixture"}' \
  "$runner_attempt_id" "$runner_lease_token" > "$temp_dir/runner-complete.json"
runner_signed_request 200 "/api/v1/runners/complete" "$temp_dir/runner-complete-response.json" \
  6 "$temp_dir/runner-complete.json" ""
expect_status 200 "$api_url/api/v1/jobs/$runner_job_id" "$temp_dir/runner-job-detail.json" -H "$auth_header"
python3 - "$temp_dir/runner-job-detail.json" <<'PY'
import json, sys
detail = json.load(open(sys.argv[1], encoding="utf-8"))
assert detail["job"]["status"] == "succeeded", detail
assert detail["attempts"][0]["status"] == "succeeded", detail
assert detail["attempts"][0]["exit_code"] == 0, detail
PY

expect_status 200 "$api_url/api/v1/runners" "$temp_dir/runners-ready.json" -H "$auth_header"
python3 - "$temp_dir/runners-ready.json" "$runner_id" <<'PY'
import json, sys
items = json.load(open(sys.argv[1], encoding="utf-8"))["runners"]
runner = next(item for item in items if item["id"] == sys.argv[2])
assert runner["runner_state"] == "ready", runner
assert runner["active_attempts"] == 0, runner
PY

# Expired leases are reaped transactionally and their old token cannot renew.
expiry_job_payload='{"repository_full_name":"erfankasraie/Chetap-print-server","commit_sha":"3123456789abcdef0123456789abcdef01234567","changed_paths":["app/api/v1/customer_orders.py"]}'
expect_status 201 "$api_url/api/v1/jobs" "$temp_dir/runner-expiry-job-created.json" \
  -X POST -H 'content-type: application/json' -H "$auth_header" \
  -H 'idempotency-key: smoke-runner-expiry-0001' --data-binary "$expiry_job_payload"
expiry_job_id="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$temp_dir/runner-expiry-job-created.json")"
compose exec -T postgres psql -v ON_ERROR_STOP=1 -U chetap_ops -d chetap_ops \
  -c "UPDATE ops_jobs SET payload = jsonb_set(jsonb_set(payload, '{execution_enabled}', 'true'::jsonb, true), '{provider_commit_verification}', '\"verified\"'::jsonb, true) WHERE id = '$expiry_job_id' AND status = 'queued';" >/dev/null
runner_signed_request 200 "/api/v1/runners/claim" "$temp_dir/runner-expiry-claim.json" \
  7 "$temp_dir/runner-claim.json" ""
expiry_attempt_id="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["job"]["attempt_id"])' "$temp_dir/runner-expiry-claim.json")"
expiry_lease_token="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["job"]["lease_token"])' "$temp_dir/runner-expiry-claim.json")"
compose exec -T postgres psql -v ON_ERROR_STOP=1 -U chetap_ops -d chetap_ops \
  -c "UPDATE ops_job_attempts SET lease_expires_at = now() - interval '1 second' WHERE id = '$expiry_attempt_id' AND status = 'running';" >/dev/null
runner_signed_request 200 "/api/v1/runners/claim" "$temp_dir/runner-after-expiry-claim.json" \
  8 "$temp_dir/runner-claim.json" ""
expect_status 200 "$api_url/api/v1/jobs/$expiry_job_id" "$temp_dir/runner-expiry-job-detail.json" -H "$auth_header"
python3 - "$temp_dir/runner-after-expiry-claim.json" "$temp_dir/runner-expiry-job-detail.json" <<'PY'
import json, sys
claim, detail = [json.load(open(path, encoding="utf-8")) for path in sys.argv[1:]]
assert claim["job"] is None, claim
assert claim["reaped_attempts"] == 1, claim
assert detail["job"]["status"] == "queued", detail
assert detail["job"]["retry_count"] == 1, detail
assert detail["attempts"][0]["status"] == "expired", detail
assert detail["attempts"][0]["failure_code"] == "lease_expired", detail
PY
expect_status 200 "$api_url/api/v1/runners" "$temp_dir/runners-after-expiry.json" -H "$auth_header"
python3 - "$temp_dir/runners-after-expiry.json" "$runner_id" <<'PY'
import json, sys
items = json.load(open(sys.argv[1], encoding="utf-8"))["runners"]
runner = next(item for item in items if item["id"] == sys.argv[2])
assert runner["runner_state"] == "ready", runner
assert runner["active_attempts"] == 0, runner
PY

printf '%s' '{"state":"draining"}' > "$temp_dir/runner-draining.json"
runner_signed_request 200 "/api/v1/runners/heartbeat" "$temp_dir/runner-draining-response.json" \
  9 "$temp_dir/runner-draining.json" ""
expect_status 200 "$api_url/api/v1/runners" "$temp_dir/runners-draining.json" -H "$auth_header"
python3 - "$temp_dir/runners-draining.json" "$runner_id" <<'PY'
import json, sys
items = json.load(open(sys.argv[1], encoding="utf-8"))["runners"]
runner = next(item for item in items if item["id"] == sys.argv[2])
assert runner["runner_state"] == "draining", runner
PY
runner_signed_request 200 "/api/v1/runners/claim" "$temp_dir/runner-draining-claim.json" \
  10 "$temp_dir/runner-claim.json" ""
python3 - "$temp_dir/runner-draining-claim.json" <<'PY'
import json, sys
claim = json.load(open(sys.argv[1], encoding="utf-8"))
assert claim["job"] is None, claim
assert claim["reason"] == "runner_draining", claim
PY
printf '{"attempt_id":"%s","lease_token":"%s"}' "$expiry_attempt_id" "$expiry_lease_token" > "$temp_dir/runner-expired-renew.json"
runner_signed_request 409 "/api/v1/runners/lease/renew" "$temp_dir/runner-expired-renew-response.json" \
  9 "$temp_dir/runner-expired-renew.json" ""

expect_status 200 "$api_url/api/v1/runners/$runner_id/revoke" "$temp_dir/runner-revoke.json" \
  -X POST -H "$auth_header"
runner_signed_request 401 "/api/v1/runners/heartbeat" "$temp_dir/runner-revoked-heartbeat.json" \
  11 "$temp_dir/runner-heartbeat.json" ""
expect_status 200 "$api_url/api/v1/runners" "$temp_dir/runners.json" -H "$auth_header"
python3 - "$temp_dir/runners.json" "$runner_id" <<'PY'
import json, sys
runners = json.load(open(sys.argv[1], encoding="utf-8"))["runners"]
runner = next(item for item in runners if item["id"] == sys.argv[2])
assert runner["status"] == "revoked", runner
assert runner["last_sequence"] == 10, runner
assert runner["last_seen_at"], runner
assert "public_key" not in runner, runner
PY
curl --connect-timeout 2 --max-time 15 --fail --silent \
  -H "Cookie: chetap_ops_session=$access_token" \
  "$console_url/runners" -o "$temp_dir/console-runners.html"
grep -q "Runnerها" "$temp_dir/console-runners.html"
grep -q "smoke-runner-01" "$temp_dir/console-runners.html"

docker stop --time 3 "$agent_container" >/dev/null
agent_logs="$(docker logs "$agent_container" 2>&1)"
if ! grep -q "Heartbeat accepted: agent=$agent_binary_id sequence=1" <<< "$agent_logs"; then
  printf '%s\n' "$agent_logs" >&2
  echo "Rust Host Agent did not report its first accepted heartbeat." >&2
  exit 1
fi
if ! grep -q "Host Agent received SIGTERM and stopped." <<< "$agent_logs"; then
  printf '%s\n' "$agent_logs" >&2
  echo "Rust Host Agent did not shut down cleanly on SIGTERM." >&2
  exit 1
fi
docker rm "$agent_container" >/dev/null
python3 - "$agent_state_dir/agent-state.json" <<'PY'
import json, sys
state = json.load(open(sys.argv[1], encoding="utf-8"))
assert state["sequence"] == 1, state
PY
printf 'Ready: Rust Host Agent enrollment, private-key storage, and signed heartbeat\n'

curl --connect-timeout 2 --max-time 10 --fail --silent \
  -H "$auth_header" "$api_url/api/v1/hosts" -o "$temp_dir/hosts.json"
python3 - "$temp_dir/hosts.json" <<'PY'
import json, sys
hosts = json.load(open(sys.argv[1], encoding="utf-8"))
assert len(hosts) == 2, hosts
by_name = {host["name"]: host for host in hosts}
assert set(by_name) == {"ops-smoke-agent", "ops-smoke-agent-rust"}, by_name
assert by_name["ops-smoke-agent-rust"]["freshness"] == "fresh", by_name["ops-smoke-agent-rust"]
assert by_name["ops-smoke-agent"]["freshness"] in ("fresh", "delayed", "stale"), by_name["ops-smoke-agent"]
for host in by_name.values():
    assert host["agent_count"] == 1, host
    assert host["last_heartbeat"]["sequence"] == 1, host
    assert isinstance(host["last_heartbeat"]["metrics"], dict), host
rust_metrics = by_name["ops-smoke-agent-rust"]["last_heartbeat"]["metrics"]
assert len(rust_metrics["load_average"]) == 3, rust_metrics
assert rust_metrics["memory"]["total_bytes"] > 0, rust_metrics
assert rust_metrics["memory"]["available_bytes"] >= 0, rust_metrics
assert rust_metrics["uptime_seconds"] >= 0, rust_metrics
PY

curl --connect-timeout 2 --max-time 15 --fail --silent \
  -H "Cookie: chetap_ops_session=$access_token" \
  "$console_url/infrastructure" -o "$temp_dir/console-infrastructure.html"
grep -q "ops-smoke-agent-rust" "$temp_dir/console-infrastructure.html" || {
  echo "Console infrastructure page did not render the enrolled Rust Host Agent." >&2
  exit 1
}
grep -q "Load average" "$temp_dir/console-infrastructure.html" || {
  echo "Console infrastructure page did not render reported Agent telemetry." >&2
  exit 1
}

curl --connect-timeout 2 --max-time 10 --fail --silent \
  -H "$auth_header" "$api_url/api/v1/audit?limit=50" -o "$temp_dir/audit.json"
python3 - "$temp_dir/audit.json" <<'PY'
import json, sys
payload = json.load(open(sys.argv[1], encoding="utf-8"))
events = payload["events"]
actions = {event["action"] for event in events}
assert {"auth.bootstrap", "auth.login", "agent.enrollment_token.create", "agent.enroll", "runner.enrollment_token.create", "runner.enroll", "runner.revoke", "job.request", "job.cancel", "job.claim", "job.complete", "job.lease.expired"} <= actions, actions
for event in events:
    assert "actor_id" not in event, event
    assert "metadata" not in event, event
    if event["target_type"] != "host":
        assert event["target_id"] is None, event
PY

curl --connect-timeout 2 --max-time 15 --fail --silent \
  -H "Cookie: chetap_ops_session=$access_token" \
  "$console_url/" -o "$temp_dir/console-with-audit.html"
grep -q "Host Agent ثبت شد" "$temp_dir/console-with-audit.html" || {
  echo "Console overview did not render recent Agent audit events." >&2
  exit 1
}

curl --connect-timeout 2 --max-time 10 --fail --silent \
  -H "$auth_header" "$api_url/api/v1/system" -o "$temp_dir/system.json"
python3 - "$temp_dir/system.json" <<'PY'
import json, sys
system = json.load(open(sys.argv[1], encoding="utf-8"))
assert system["mode"] == "runtime", system
assert system["data_source"] == "postgresql", system
assert system["inventory"]["hosts"] == 2, system
assert system["inventory"]["agents"] == 2, system
assert system["inventory"]["jobs"] == 3, system
assert system["inventory"]["runners"] == 0, system
assert system["inventory"]["components"] == 11, system
for capability, enabled in system["capabilities"].items():
    assert enabled is False, (capability, enabled)
PY

# Logout revokes the persisted session immediately.
expect_status 200 "$api_url/api/v1/auth/logout" "$temp_dir/logout.json" \
  -X POST -H "$auth_header"
expect_status 401 "$api_url/api/v1/auth/me" "$temp_dir/revoked-session.json" \
  -H "$auth_header"
expect_status 307 "$console_url/" "$temp_dir/console-revoked-session.html" \
  -H "Cookie: chetap_ops_session=$access_token"

# Five failed attempts are allowed in a fixed 15-minute window beginning
# with the first attempt; the next login is throttled, even with a valid password.
for attempt in 1 2 3 4 5; do
  expect_status 401 "$api_url/api/v1/auth/login" "$temp_dir/login-failure-$attempt.json" \
    -X POST -H 'content-type: application/json' --data-binary "$wrong_login_payload"
done
normalized_login_payload='{"email":"  SMOKE-OWNER@example.invalid  ","password":"Smoke-Owner-Password-2027!"}'
expect_status 429 "$api_url/api/v1/auth/login" "$temp_dir/login-rate-limited.json" \
  -X POST -H 'content-type: application/json' --data-binary "$normalized_login_payload"

# Concurrent attempts for a separate unknown identity must still reserve
# exactly five slots; all additional requests should receive HTTP 429.
parallel_login_payload='{"email":"parallel-operator@example.invalid","password":"Parallel-Wrong-Password-2027!"}'
for attempt in {1..8}; do
  (
    status="$(curl --connect-timeout 2 --max-time 60 --silent \
      --output "$temp_dir/parallel-login-$attempt.json" --write-out '%{http_code}' \
      -X POST -H 'content-type: application/json' \
      --data-binary "$parallel_login_payload" "$api_url/api/v1/auth/login")"
    printf '%s\n' "$status" > "$temp_dir/parallel-login-$attempt.status"
  ) &
done
wait
python3 - "$temp_dir" <<'PY'
from pathlib import Path
import sys
directory = Path(sys.argv[1])
statuses = sorted(
    path.read_text(encoding="utf-8").strip()
    for path in directory.glob("parallel-login-*.status")
)
assert len(statuses) == 8, statuses
assert statuses.count("401") == 5, statuses
assert statuses.count("429") == 3, statuses
PY

echo "Compose smoke test passed: Console login/protected SSR/live host and audit rendering, authenticated read-only audit API, API/PostgreSQL, Owner bootstrap/RBAC, sequential and concurrent login throttling, API Agent enrolment, signed/tamper-resistant/replay-protected heartbeat, Rust Host Agent key storage/locking/sequence/SIGTERM, independent Ed25519 Runner enrollment/signatures/replay protection, atomic claim/capacity/lease renewal/completion/expiry reaping/revocation, durable Job lifecycle, Redis, and disabled default CI execution."
echo "Temporary Console URL: $console_url"
echo "Temporary API URL: $api_url"
