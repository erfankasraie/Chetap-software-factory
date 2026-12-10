from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
POSTGRES_PASSWORD = "local-quality-only-postgres-password"
SECRET_PATTERNS = [
    re.compile(r"(?i)(bearer\\s+)[A-Za-z0-9._~+/-]+=*"),
    re.compile(r"(?i)(github_pat_|gh[pousr]_)\\S+"),
    re.compile(r"(?i)(token|secret|password)(\\s*[=:]\\s*)\\S+"),
]


def redact(value: str) -> str:
    for pattern in SECRET_PATTERNS:
        value = pattern.sub(
            lambda match: (match.group(1) if match.lastindex else "") + "[REDACTED]",
            value,
        )
    return value[-2_000:]


def run_check(name: str, command: list[str], env: dict[str, str], timeout: int = 900) -> dict:
    started = time.monotonic()
    try:
        result = subprocess.run(
            command, cwd=ROOT, env=env, text=True, capture_output=True,
            timeout=timeout, check=False,
        )
        output = (result.stdout or "") + (result.stderr or "")
        code = result.returncode
    except FileNotFoundError as exc:
        output = str(exc)
        code = 127
    except subprocess.TimeoutExpired as exc:
        output = (exc.stdout or "") + (exc.stderr or "")
        if isinstance(output, bytes):
            output = output.decode("utf-8", errors="replace")
        output = f"Timed out after {timeout}s. {output}"
        code = 124
    return {
        "name": name,
        "command": " ".join(command),
        "exit_code": code,
        "duration_seconds": round(time.monotonic() - started, 3),
        "output_tail": redact(output),
    }


def start_local_postgres() -> tuple[str, str]:
    container_name = f"chetap-factory-local-pg-{os.getpid()}"
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    command = [
        "docker", "run", "--detach", "--rm", "--name", container_name,
        "--env", "POSTGRES_DB=factory_test",
        "--env", "POSTGRES_USER=factory",
        "--env", f"POSTGRES_PASSWORD={POSTGRES_PASSWORD}",
        "--publish", f"127.0.0.1:{port}:5432",
        "postgres:16-alpine",
    ]
    subprocess.run(command, cwd=ROOT, check=True, capture_output=True, text=True, timeout=1_800)
    for _ in range(60):
        ready = subprocess.run(
            ["docker", "exec", container_name, "pg_isready", "-U", "factory", "-d", "factory_test"],
            capture_output=True, text=True, check=False, timeout=10,
        )
        if ready.returncode == 0:
            return f"postgresql+psycopg://factory:{POSTGRES_PASSWORD}@127.0.0.1:{port}/factory_test", container_name
        time.sleep(1)
    subprocess.run(["docker", "rm", "-f", container_name], capture_output=True, check=False, timeout=30)
    raise RuntimeError("Temporary PostgreSQL container did not become ready within 60 seconds")


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Run local Factory checks. This script never contacts GitHub or triggers GitHub Actions."
    )
    parser.add_argument("--postgres-url", default=os.getenv("FACTORY_TEST_POSTGRES_URL"))
    parser.add_argument(
        "--docker", action="store_true",
        help="Start a temporary local PostgreSQL container (unless --postgres-url is set), validate Compose and build the image",
    )
    args = parser.parse_args()
    env = os.environ.copy()
    checks: list[dict] = []
    postgres_url = args.postgres_url
    postgres_container = None

    try:
        if args.docker:
            if not shutil.which("docker"):
                checks.append({
                    "name": "docker", "command": "docker", "exit_code": 127,
                    "duration_seconds": 0, "output_tail": "Docker CLI is not installed.",
                })
            elif not postgres_url:
                started = time.monotonic()
                try:
                    postgres_url, postgres_container = start_local_postgres()
                    checks.append({
                        "name": "postgres-container-start", "command": "docker run postgres:16-alpine",
                        "exit_code": 0, "duration_seconds": round(time.monotonic() - started, 3),
                        "output_tail": "Temporary PostgreSQL container is ready on loopback.",
                    })
                except (OSError, subprocess.SubprocessError, RuntimeError) as exc:
                    checks.append({
                        "name": "postgres-container-start", "command": "docker run postgres:16-alpine",
                        "exit_code": 1, "duration_seconds": round(time.monotonic() - started, 3),
                        "output_tail": redact(str(exc)),
                    })

        with tempfile.TemporaryDirectory(prefix="chetap-factory-quality-") as temp_dir:
            env["DATABASE_URL"] = f"sqlite:///{Path(temp_dir) / 'factory-test.db'}"
            env["ENVIRONMENT"] = "production"
            checks.append(run_check("ruff", ["ruff", "check", "."], env))
            checks.append(run_check("sqlite-migration", ["alembic", "upgrade", "head"], env))
            env["ENVIRONMENT"] = "development"
            checks.append(run_check("sqlite-pytest", ["pytest"], env))

            if postgres_url:
                pg_env = env.copy()
                pg_env["DATABASE_URL"] = postgres_url
                pg_env["ENVIRONMENT"] = "production"
                checks.append(run_check("postgres-migration", ["alembic", "upgrade", "head"], pg_env))
                pg_env["ENVIRONMENT"] = "development"
                checks.append(run_check("postgres-pytest", ["pytest"], pg_env))

        if args.docker and shutil.which("docker"):
            docker_env = env.copy()
            docker_env["POSTGRES_PASSWORD"] = "local-quality-only-password"
            docker_env["FACTORY_API_KEY"] = "local-quality-only-api-key"
            docker_env["FACTORY_APPROVAL_KEY"] = "local-quality-only-approval-secret"
            checks.append(run_check("compose-config", ["docker", "compose", "config", "--quiet"], docker_env))
            checks.append(run_check(
                "docker-build", ["docker", "build", "--tag", "chetap-factory-local-quality:check", "."],
                docker_env, timeout=1_800,
            ))
    finally:
        if postgres_container:
            subprocess.run(
                ["docker", "rm", "-f", postgres_container],
                cwd=ROOT, capture_output=True, text=True, check=False, timeout=30,
            )

    passed = all(check["exit_code"] == 0 for check in checks)
    report = {
        "status": "passed" if passed else "failed",
        "execution": "local-only",
        "github_actions_triggered": False,
        "checks": checks,
    }
    output_dir = ROOT / ".factory-local"
    output_dir.mkdir(mode=0o700, exist_ok=True)
    os.chmod(output_dir, 0o700)
    report_path = output_dir / "quality-report.json"
    report_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    os.chmod(report_path, 0o600)
    print(json.dumps({key: value for key, value in report.items() if key != "checks"}, indent=2))
    for check in checks:
        status = "PASS" if check["exit_code"] == 0 else "FAIL"
        print(f"{status} {check['name']} ({check['duration_seconds']}s)")
    print(f"Local report: {report_path}")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
