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
from uuid import NAMESPACE_URL, UUID, uuid5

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
    reviewer_target: str | None = None

    @classmethod
    def from_env(cls) -> "WorkerConfig":
        required = ("FACTORY_API_KEY", "OPENMAUSBOT_TARGET", "OPENMAUSBOT_REVIEWER_TARGET")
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
        reviewer_target = os.getenv("OPENMAUSBOT_REVIEWER_TARGET", "").strip() or None
        if reviewer_target and reviewer_target == os.getenv("OPENMAUSBOT_TARGET"):
            raise RuntimeError("OPENMAUSBOT_REVIEWER_TARGET must be a different bot from OPENMAUSBOT_TARGET")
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
            reviewer_target=reviewer_target,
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
2. Work only in the repository named above. Create a fresh isolated local worktree or clean clone and use branch {branch}.
3. Inspect the implementation and discover the repository's documented test, lint, type-check, security and build commands.
4. Implement the smallest complete fix or feature and add/update automated tests.
5. Run the required quality checks LOCALLY inside the isolated workspace. Execute the real commands, capture each exit code and duration, and do not upload logs, artifacts or test results to GitHub Actions or any remote CI service.
6. If any required local check fails, fix it and rerun. Do not push, commit for review, or create a PR until every required local check passes.
7. Only after the local gate passes, commit and open a draft PR if configured GitHub access permits. Never merge the PR.
8. Return a machine-readable JSON report in finalReply with this exact shape:
   {{"local_validation":{{"checks":[{{"name":"pytest","command":"pytest","exit_code":0,"duration_seconds":12.3,"output_tail":"..."}}],"workspace":"agent-local","branch_name":"{branch}","commit_sha":"<full git commit SHA>"}},"branch_name":"{branch}","commit_sha":"<full git commit SHA>","pull_request_url":null,"changed_files":["..."]}}
9. If blocked or any required check fails, report exact evidence and do not create a PR.

SAFETY RULES
- Do not access production systems, production databases, deployment credentials or customer data.
- Do not deploy, merge, alter branch protection, change repository secrets or bypass CI.
- Do not copy secrets into files, commits, chat messages or logs.
- Do not modify repositories other than {task["repository"]}.
- Do not claim tests passed unless you actually ran them and observed success.
- Local tests must run before any push or PR. Never trigger, upload to, or rely on GitHub Actions as the local test gate.
- Do not upload local test logs, reports or artifacts to GitHub. The Factory stores a concise command/exit-code summary locally in its own database.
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


def parse_agent_report(stdout: str) -> dict[str, Any]:
    try:
        payload = json.loads(stdout)
    except (TypeError, json.JSONDecodeError):
        return {}
    reply = payload.get("finalReply") or payload.get("final_reply") or payload.get("result")
    if isinstance(reply, dict):
        return reply
    if isinstance(reply, str):
        candidate = reply.strip()
        if candidate.startswith("```"):
            candidate = candidate.split("\n", 1)[-1]
            if candidate.endswith("```"):
                candidate = candidate[:-3].strip()
        try:
            parsed = json.loads(candidate)
        except json.JSONDecodeError:
            start, end = candidate.find("{"), candidate.rfind("}")
            if start < 0 or end <= start:
                return {}
            try:
                parsed = json.loads(candidate[start:end + 1])
            except json.JSONDecodeError:
                return {}
        return parsed if isinstance(parsed, dict) else {}
    return {}


def build_reviewer_prompt(task: dict[str, Any], report: dict[str, Any]) -> str:
    return f"""You are the independent reviewer for a Chetap Software Factory engineering task.
You are a separate agent. Do not trust the implementer's claims without inspecting the actual diff.

TASK
- Task ID: {task["id"]}
- Repository: {task["repository"]}
- Title: {task["title"]}
- Branch: {report.get("branch_name") or "(not reported)"}
- Commit: {report.get("commit_sha") or "(not reported)"}
- Draft PR: {report.get("pull_request_url") or "(not created)"}

REVIEW REQUIREMENTS
1. Fetch/inspect the exact commit and diff independently in a fresh workspace.
2. Check that changes are limited to the requested repository and task scope.
3. Look for correctness defects, regressions, security issues, secrets, unsafe migrations and missing tests.
4. Run relevant repository tests locally in your own workspace when feasible. Do not trigger GitHub Actions or upload test logs/artifacts.
5. Do not modify files, push commits, approve a GitHub PR, merge or deploy.
6. Return finalReply as valid JSON. The decision must be either approved or changes_requested. Example:
   {{"review":{{"decision":"approved","findings":[],"checks":[{{"name":"pytest","command":"pytest","exit_code":0,"duration_seconds":8.2,"output_tail":"..."}}]}}}}
7. Use changes_requested if any material defect exists, required local check fails, or the change cannot be inspected. Never approve based only on the implementer's summary.

The review must be independent, evidence-based and concise.
"""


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
    blocked = {"FACTORY_API_KEY", "FACTORY_GITHUB_TOKEN", "FACTORY_APPROVAL_KEY", "GITHUB_TOKEN", "GH_TOKEN", "GH_ENTERPRISE_TOKEN"}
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

    def report_validation(self, run_id: str, report: dict[str, Any]) -> None:
        validation = report.get("local_validation")
        if not isinstance(validation, dict) or not isinstance(validation.get("checks"), list):
            raise RuntimeError("Agent did not provide machine-readable local validation evidence")
        response = self.client.post(
            f"/api/v1/worker/runs/{run_id}/validation",
            json={
                "worker_id": self.config.worker_id,
                "checks": validation["checks"],
                "workspace": validation.get("workspace", "agent-local"),
                "branch_name": validation.get("branch_name") or report.get("branch_name"),
                "commit_sha": validation.get("commit_sha") or report.get("commit_sha"),
            },
        )
        response.raise_for_status()
        if response.json().get("local_validation_status") != "passed":
            raise RuntimeError("One or more local quality checks failed")

    def run_independent_review(self, task: dict[str, Any], report: dict[str, Any], run_id: str, run_dir: Path) -> str:
        target = self.config.reviewer_target
        if not target:
            raise RuntimeError("OPENMAUSBOT_REVIEWER_TARGET is not configured")
        reviewer_dir = run_dir / "independent-review"
        reviewer_dir.mkdir(mode=0o700)
        prompt_file = reviewer_dir / "review-brief.md"
        prompt_file.write_text(build_reviewer_prompt(task, report), encoding="utf-8")
        os.chmod(prompt_file, 0o600)
        export_dir = reviewer_dir / "openmausbot-export"
        review_id = str(uuid5(NAMESPACE_URL, f"{task['id']}:review:{task['attempt']}"))
        command = [
            self.config.openmausbot_bin, "run", target,
            "--message-file", str(prompt_file),
            "--timeout", self.config.run_timeout,
            "--on-input", "exit",
            "--on-timeout", "stop",
            "--strict", "--json", "--send-id", review_id,
            "--export", str(export_dir),
        ]
        stdout_path = reviewer_dir / "review-result.json"
        stderr_path = reviewer_dir / "review-stderr.log"
        with stdout_path.open("w", encoding="utf-8") as stdout_file, stderr_path.open("w", encoding="utf-8") as stderr_file:
            os.chmod(stdout_path, 0o600)
            os.chmod(stderr_path, 0o600)
            process = subprocess.Popen(
                command, cwd=reviewer_dir, env=safe_child_environment(),
                stdout=stdout_file, stderr=stderr_file, text=True, start_new_session=True,
            )
            next_heartbeat = time.monotonic() + self.config.heartbeat_seconds
            try:
                while process.poll() is None:
                    time.sleep(1)
                    if time.monotonic() >= next_heartbeat:
                        heartbeat = self.client.post(
                            f"/api/v1/worker/runs/{run_id}/heartbeat",
                            json={"worker_id": self.config.worker_id, "lease_seconds": self.config.lease_seconds},
                        )
                        heartbeat.raise_for_status()
                        next_heartbeat = time.monotonic() + self.config.heartbeat_seconds
                process.wait(timeout=10)
            except Exception:
                terminate_process(process)
                raise
        raw = stdout_path.read_text(encoding="utf-8")
        cli_outcome, _ = classify_cli_result(raw, process.returncode or 0)
        review_report = parse_agent_report(raw).get("review")
        if cli_outcome != "in_review" or not isinstance(review_report, dict):
            raise RuntimeError("Independent reviewer did not return a completed structured review")
        decision = review_report.get("decision")
        checks = review_report.get("checks")
        findings = review_report.get("findings", [])
        if decision not in {"approved", "changes_requested"} or not isinstance(checks, list) or not checks:
            raise RuntimeError("Independent reviewer report is missing decision or local check evidence")
        response = self.client.post(
            f"/api/v1/worker/runs/{run_id}/review",
            json={
                "worker_id": self.config.worker_id,
                "reviewer_target": target,
                "decision": decision,
                "findings": findings,
                "checks": checks,
            },
        )
        response.raise_for_status()
        result = response.json().get("reviewer_status")
        if result != "approved":
            raise RuntimeError("Independent reviewer requested changes")
        return result

    def complete(self, run_id: str, outcome: str, summary: str, report: dict[str, Any] | None = None) -> None:
        response = self.client.post(
            f"/api/v1/worker/runs/{run_id}/complete",
            json={
                "worker_id": self.config.worker_id,
                "outcome": outcome,
                "summary": summary,
                "branch_name": (report or {}).get("branch_name"),
                "commit_sha": (report or {}).get("commit_sha"),
                "pull_request_url": (report or {}).get("pull_request_url"),
            },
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
            report = parse_agent_report(stdout)
            if outcome == "in_review":
                try:
                    self.report_validation(run_id, report)
                    self.run_independent_review(task, report, run_id, run_dir)
                except Exception as gate_error:
                    LOG.error("Local quality or independent review gate did not pass for task %s: %s", task_id, gate_error)
                    outcome = "blocked"
                    summary = f"Quality/reviewer gate not accepted: {type(gate_error).__name__}"
            self.complete(run_id, outcome, summary, report)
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
