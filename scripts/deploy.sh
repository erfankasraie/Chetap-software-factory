#!/usr/bin/env bash
set -Eeuo pipefail

# Safe, repeatable Chetap Ops deployment/update for a Docker Compose host.
# Run from any directory: bash scripts/deploy.sh [deploy|update|status|logs] [--with-cache]

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

ACTION="deploy"
WITH_CACHE=false
for arg in "$@"; do
  case "$arg" in
    deploy|update|status|logs)
      ACTION="$arg"
      ;;
    --with-cache)
      WITH_CACHE=true
      ;;
    -h|--help)
      cat <<'USAGE'
Usage: bash scripts/deploy.sh [deploy|update|status|logs] [--with-cache]

  deploy       Fetch origin/main, fast-forward the checkout, build and start Ops.
  update       Alias of deploy; preserves .env and named database volumes.
  status       Show Compose service status and API readiness.
  logs         Follow Compose service logs.
  --with-cache Also start the optional Redis cache profile.

Run from a clone of erfankasraie/Chetap-software-factory on the target host.
The script never runs 'down -v' and never deletes PostgreSQL/Redis volumes.
USAGE
      exit 0
      ;;
    *)
      echo "Unknown argument: $arg" >&2
      exit 2
      ;;
  esac
done

compose() {
  if [[ "$WITH_CACHE" == "true" ]]; then
    docker compose --profile cache "$@"
  else
    docker compose "$@"
  fi
}

require_command() {
  command -v "$1" >/dev/null 2>&1 || {
    echo "Required command not found: $1" >&2
    exit 1
  }
}

for command_name in git docker curl openssl python3; do
  require_command "$command_name"
done
docker compose version >/dev/null

if [[ "$ACTION" == "status" ]]; then
  compose ps
  echo
  api_port="$(compose port api 8080 2>/dev/null || true)"
  if [[ -n "$api_port" ]]; then
    api_url="http://${api_port%:*}:${api_port##*:}"
    curl --connect-timeout 3 --max-time 8 --fail --silent "$api_url/readyz" || true
    echo
  fi
  exit 0
fi

if [[ "$ACTION" == "logs" ]]; then
  compose logs --tail=200 -f
  exit 0
fi

if [[ ! -d .git ]]; then
  echo "This directory is not a Git checkout: $ROOT_DIR" >&2
  exit 1
fi

current_branch="$(git branch --show-current)"
if [[ "$current_branch" != "main" ]]; then
  echo "Refusing deployment from branch '$current_branch'. Deployments must use main." >&2
  echo "Switch to main and rerun: git switch main" >&2
  exit 1
fi

if [[ -n "$(git status --porcelain)" ]]; then
  echo "Refusing to update a checkout with local changes." >&2
  git status --short >&2
  exit 1
fi

if [[ ! -f .env ]]; then
  echo "Creating first-run .env with fresh local secrets..."
  cp .env.example .env
  postgres_password="$(openssl rand -hex 32)"
  bootstrap_token="$(openssl rand -hex 32)"
  python3 - "$postgres_password" "$bootstrap_token" <<'PY'
from pathlib import Path
import sys

path = Path(".env")
postgres_password, bootstrap_token = sys.argv[1:3]
lines = path.read_text(encoding="utf-8").splitlines()
values = {
    "OPS_POSTGRES_PASSWORD": postgres_password,
    "OPS_BOOTSTRAP_TOKEN": bootstrap_token,
}
written = set()
result = []
for line in lines:
    key = line.partition("=")[0].strip()
    if key in values:
        result.append(f"{key}={values[key]}")
        written.add(key)
    else:
        result.append(line)
for key, value in values.items():
    if key not in written:
        result.append(f"{key}={value}")
path.write_text("\n".join(result) + "\n", encoding="utf-8")
PY
  chmod 600 .env
  echo "Created .env (mode 0600). Keep it private; do not commit it."
fi

if grep -Eq '^OPS_POSTGRES_PASSWORD=(local-dev-only-change-me)?$' .env; then
  echo "OPS_POSTGRES_PASSWORD is missing or still uses the example value in .env." >&2
  exit 1
fi
if ! grep -Eq '^OPS_POSTGRES_PASSWORD=.+$' .env; then
  echo "OPS_POSTGRES_PASSWORD is required in .env." >&2
  exit 1
fi

echo "Fetching latest main..."
git fetch --prune origin
git pull --ff-only origin main

echo "Validating Compose configuration..."
compose config --quiet

echo "Building and starting Chetap Ops..."
compose up --build -d --remove-orphans

resolve_url() {
  local service="$1"
  local container_port="$2"
  local binding
  binding="$(compose port "$service" "$container_port")"
  python3 - "$binding" <<'PY'
import sys
value = sys.argv[1].strip()
host, separator, port = value.rpartition(":")
if not separator or not host or not port:
    raise SystemExit(f"Cannot parse Compose port binding: {value}")
host = host.strip("[]")
if host in ("0.0.0.0", "::", ""):
    raise SystemExit(f"Refusing a non-loopback Ops binding: {value}")
print(f"http://{host}:{port}")
PY
}

api_url="$(resolve_url api 8080)"
console_url="$(resolve_url console 3000)"

wait_for_http() {
  local url="$1"
  local label="$2"
  local attempt
  for ((attempt = 1; attempt <= 60; attempt++)); do
    if curl --connect-timeout 2 --max-time 5 --fail --silent "$url" >/dev/null; then
      echo "Ready: $label ($url)"
      return 0
    fi
    sleep 2
  done
  echo "Timed out waiting for $label at $url" >&2
  compose ps >&2 || true
  compose logs --tail=120 api console postgres >&2 || true
  return 1
}

wait_for_http "$api_url/healthz" "API liveness"
wait_for_http "$api_url/readyz" "API/database readiness"
wait_for_http "$console_url/login" "Ops Console login"

echo
echo "Chetap Ops deployment completed."
echo "Compose project: chetap-ops"
echo "API readiness:   $api_url/readyz"
echo "Console login:   $console_url/login"
echo "Database volumes were preserved."
echo "If the Console is behind an HTTPS reverse proxy, set OPS_COOKIE_SECURE=true in .env and rerun this script."
