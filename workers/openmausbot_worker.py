from __future__ import annotations

import argparse
import json
import logging
import os
import signal
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any
from urllib.parse import urlparse
from uuid import UUID

import httpx


LOG = logging.getLogger("chetap_factory.worker")


@dataclass(frozen=True)
class WorkerConfig:
    api_url: str
    api_key: str
    worker_id: str
    openmausbot_bin: str
    openmausbot_target: str
    export_root: Path
    poll_seconds: float
    lease_seconds: int
    heartbeat_seconds: int
    run_timeout: str

    @classmethod
    def from_env(cls) -> "WorkerConfig":
        required = ("FACTORY_API_KEY", "OPENMAUSBOT_TARGET")
        missing = [key for key in required if not os.getenv(key)]
        if missing:
            raise RuntimeError(f"Missing required environment variables: {', '.join(missing)}")
        api_url = os.getenv("FACTORY_API_URL", "http://127.0.0.1:8780").rstrip("/")
        parsed_url = urlparse(api_url)
        if parsed_url.scheme not in {"http", "https"} or not parsed_url.netloc:
            raise RuntimeError("FACTORY_API_URL must be an absolute HTTP(S) URL")
        poll_seconds = float(os.getenv("FACTORY_POLL_SECONDS", "10"))
        if poll_seconds < 1:
            raise RuntimeError("FACTORY_POLL_SECONDS must be at least 1")
        lease_seconds = int(os.getenv("FACTORY_LEASE_SECONDS", "300"))
        heartbeat_seconds = int(os.getenv("FACTORY_HEARTBEAT_SECONDS", "60"))
        if not 60 <= lease_seconds <= 3600:
            raise RuntimeError("FACTORY_LEASE_SECONDS must be between 60 and 3600")
        if not 5 <= heartbeat_seconds < lease_seconds:
            raise RuntimeError("FACTORY_HEARTBEAT_SECONDS must be >= 5 and less than the lease")
        worker_id = os.getenv("FACTORY_WORKER_ID", "openmausbot-worker-1")
        if not 2 <= len(worker_id) <= 120:
            raise RuntimeError("FACTORY_WORKER_ID must be between 2 and 120 characters")
        run_timeout = os.getenv("OPENMAUSBOT_TIMEOUT", "45m").strip()
        if not run_timeout:
            raise RuntimeError("OPENMAUSBOT_TIMEOUT must not be empty")
        return cls(
            api_url=api_url,
            api_key=os.environ["FACTORY_API_KEY"],
            worker_id=worker_id,
            openmausbot_bin=os.getenv("OPENMAUSBOT_BIN", "openmausbot"),
            openmausbot_target=os.environ["OPENMAUSBOT_TARGET"],
            export_root=Path(os.getenv("FACTORY_EXPORT_ROOT", "./factory-runs")).expanduser().resolve(),
            poll_seconds=poll_seconds,
            lease_seconds=lease_seconds,
            heartbeat_seconds=heartbeat_seconds,
            run_timeout=run_timeout,
        )


def build_task_prompt(task: dict[str, Any]) -> str:
    task_id = str(UUID(task["id"]))
    branch = f"factory/task-{task_id[:8]}-attempt-{int(task.get('attempt', 1))}"
    return f"""You are executing one assigned engineering task for Chetap Software Factory.

FACTORY TASK
- ID: {task_id}
- Type: {task["task_type"]}
- Title: {task["title"]}
- Repository: https://github.com/{task["repository"]}.git
- Requested change:
{task.get("description") or "(No additional description was supplied.)"}

REQUIRED WORKFLOW
1. Read the repository's contribution instructions and relevant architecture docs first.
2. Work only in the repository named above. Create an isolated Git worktree or clean clone and use branch {branch}.
3. Inspect the current implementation before changing anything. Do not assume the reported cause is correct.
4. Implement the smallest complete fix or feature, add/update automated tests, and run the relevant checks.
5. Commit your changes and open a draft Pull Request if the configured GitHub access permits it. Never merge the PR.
6. Report the branch, PR URL (if created), changed files, tests run and their exact outcomes. If blocked by missing access, approvals or unclear requirements, stop and explain what is needed.

SAFETY RULES
- Do not access production systems, production databases, deployment credentials or customer data.
- Do not deploy, merge, alter branch protection, change repository secrets or bypass CI.
- Do not copy secrets into files, commits, chat messages or logs.
- Do not modify repositories other than {task["repository"]}.
- Do not claim tests passed unless you actually ran them and observed success.
- Keep the work isolated from other tasks; do not reuse another task's worktree.
- If an approval or human answer is required, ask for it rather than bypassing the gate.

Return a concise completion report with the PR link, branch, tests and any remaining risks.
"""


def build_cli_command(config: WorkerConfig, task: dict[str, Any], run_dir: Path) -> list[str]:
    brief = run_dir / "task-brief.md"
    brief.write_text(build_task_prompt(task), encoding="utf-8")
    os.chmod(brief, 0o600)
    export_dir = run_dir / "openmausbot-export"
    return [
        config.openmausbot_bin,
        "run",
        config.openmausbot_target,
        "--message-file",
        str(brief),
        "--timeout",
        config.run_timeout,
        "--on-input",
        "exit",
        "--on-timeout",
        "stop",
        "--strict",
        "--json",
        "--send-id",
        str(task["id"]),
        "--export",
        str(export_dir),
    ]


def classify_cli_result(stdout: str, return_code: int) -> tuple[str, str]:
    try:
        payload = json.loads(stdout)
    except (TypeError, json.JSONDecodeError):
        payload = {"raw_output": (stdout or "")[-7000:]}

    state = payload.get("state")
    if state == "completed" and return_code == 0:
        outcome = "in_review"
    elif state == "needs-input" or return_code == 3:
        outcome = "blocked"
    else:
        outcome = "failed"

    summary = json.dumps(payload, ensure_ascii=False, separators=(",", ":"))
    return outcome, summary[:9500]


def safe_child_environment() -> dict[str, str]:
    env = os.environ.copy()
    # Never leak factory or GitHub credentials through inherited environment config.
    blocked = {"FACTORY_API_KEY", "GITHUB_TOKEN", "GH_TOKEN", "GH_ENTERPRISE_TOKEN"}
    for key in list(env):
        if key in blocked or key.startswith("GIT_CONFIG_"):
            env.pop(key, None)
    return env


def terminate_process(process: subprocess.Popen[str]) -> None:
    if process.poll() is not None:
        return
    try:
        os.killpg(process.pid, signal.SIGTERM)
        process.wait(timeout=10)
    except (ProcessLookupError, subprocess.TimeoutExpired):
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass


class FactoryWorker:
    def __init__(self, config: WorkerConfig):
        self.config = config
        self.client = httpx.Client(
            base_url=config.api_url,
            headers={"Authorization": f"Bearer {config.api_key}"},
            timeout=30.0,
        )
        self.config.export_root.mkdir(parents=True, exist_ok=True, mode=0o700)
        os.chmod(self.config.export_root, 0o700)

    def close(self) -> None:
        self.client.close()

    def claim(self) -> dict[str, Any] | None:
        response = self.client.post(
            "/api/v1/worker/claim",
            json={"worker_id": self.config.worker_id, "lease_seconds": self.config.lease_seconds},
        )
        response.raise_for_status()
        payload = response.json()
        if payload.get("task") is None:
            return None
        task = payload["task"]
        run = payload["run"]
        task["_factory_run_id"] = run["id"]
        task["attempt"] = run["attempt"]
        return task

    def complete(self, run_id: str, outcome: str, summary: str) -> None:
        response = self.client.post(
            f"/api/v1/worker/runs/{run_id}/complete",
            json={"worker_id": self.config.worker_id, "outcome": outcome, "summary": summary},
        )
        response.raise_for_status()

    def execute(self, task: dict[str, Any]) -> None:
        task_id = str(UUID(task["id"]))
        run_id = task["_factory_run_id"]
        process = None
        try:
            task_root = self.config.export_root / task_id
            task_root.mkdir(parents=True, exist_ok=True, mode=0o700)
            os.chmod(task_root, 0o700)
            run_dir = task_root / f"attempt-{int(task['attempt'])}"
            run_dir.mkdir(exist_ok=False, mode=0o700)
            command = build_cli_command(self.config, task, run_dir)
            stderr_path = run_dir / "openmausbot-stderr.log"
            stdout_path = run_dir / "openmausbot-result.json"
            with stderr_path.open("w", encoding="utf-8") as stderr_file, stdout_path.open("w", encoding="utf-8") as stdout_file:
                os.chmod(stderr_path, 0o600)
                os.chmod(stdout_path, 0o600)
                process = subprocess.Popen(
                    command,
                    cwd=run_dir,
                    env=safe_child_environment(),
                    stdout=stdout_file,
                    stderr=stderr_file,
                    text=True,
                    start_new_session=True,
                )
                next_heartbeat = time.monotonic() + self.config.heartbeat_seconds
                while process.poll() is None:
                    time.sleep(1)
                    if time.monotonic() >= next_heartbeat:
                        heartbeat = self.client.post(
                            f"/api/v1/worker/runs/{run_id}/heartbeat",
                            json={
                                "worker_id": self.config.worker_id,
                                "lease_seconds": self.config.lease_seconds,
                            },
                        )
                        heartbeat.raise_for_status()
                        next_heartbeat = time.monotonic() + self.config.heartbeat_seconds
                process.wait(timeout=10)
            stdout = stdout_path.read_text(encoding="utf-8")
            outcome, summary = classify_cli_result(stdout, process.returncode or 0)
            self.complete(run_id, outcome, summary)
            LOG.info("Task %s finished with outcome %s", task_id, outcome)
        except Exception as exc:
            if process is not None:
                terminate_process(process)
            LOG.exception("Task %s execution failed", task_id)
            try:
                self.complete(run_id, "failed", f"Worker error: {type(exc).__name__}")
            except httpx.HTTPError:
                LOG.error("Could not report failure for task %s; its lease will expire", task_id)

    def run_once(self) -> bool:
        task = self.claim()
        if task is None:
            return False
        self.execute(task)
        return True

    def run_forever(self) -> None:
        while True:
            try:
                if not self.run_once():
                    time.sleep(self.config.poll_seconds)
            except httpx.HTTPError:
                LOG.exception("Factory API unavailable; retrying after poll interval")
                time.sleep(self.config.poll_seconds)

    def check_api(self) -> None:
        response = self.client.get("/health")
        response.raise_for_status()
        if response.json().get("status") != "ok":
            raise RuntimeError("Factory API health check returned an unexpected response")
        policy_response = self.client.get("/api/v1/policies")
        policy_response.raise_for_status()
        if not policy_response.json().get("repository_allowlist"):
            raise RuntimeError("Factory API policy response is missing its repository allowlist")


def check_openmausbot(config: WorkerConfig) -> int:
    result = subprocess.run(
        [config.openmausbot_bin, "doctor", "--json"],
        capture_output=True,
        text=True,
        timeout=45,
        env=safe_child_environment(),
        check=False,
    )
    try:
        payload = json.loads(result.stdout)
    except json.JSONDecodeError:
        LOG.error("OpenMausBot doctor returned non-JSON output: %s", result.stderr[-2000:])
        return 1
    if result.returncode == 0 and payload.get("ok") is True:
        LOG.info("OpenMausBot runtime is healthy")
        return 0
    LOG.error("OpenMausBot runtime check failed: %s", json.dumps(payload, ensure_ascii=False))
    return 1


def main() -> None:
    parser = argparse.ArgumentParser(description="Chetap Software Factory OpenMausBot worker")
    parser.add_argument("--check", action="store_true", help="Check OpenMausBot and Factory API readiness")
    args = parser.parse_args()
    logging.basicConfig(level=os.getenv("LOG_LEVEL", "INFO"))
    config = WorkerConfig.from_env()
    if check_openmausbot(config) != 0:
        raise SystemExit(1)
    worker = FactoryWorker(config)
    try:
        worker.check_api()
        LOG.info("Factory API is reachable")
    except Exception:
        worker.close()
        raise
    if args.check:
        worker.close()
        return
    try:
        worker.run_forever()
    finally:
        worker.close()


if __name__ == "__main__":
    main()
