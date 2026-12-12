import json
from datetime import datetime, timedelta, timezone

import pytest
from fastapi.testclient import TestClient

from apps.control_plane.factory.main import (
    AuditEvent,
    RunStatus,
    SessionLocal,
    TaskApproval,
    Task,
    TaskRun,
    app,
    settings,
)

client = TestClient(app)
SERVER_REPO = "erfankasraie/Chetap-print-server"
CLIENT_REPO = "erfankasraie/Chetap-print-client"


@pytest.fixture(autouse=True)
def clean_database():
    with SessionLocal() as session:
        session.query(AuditEvent).delete()
        session.query(TaskApproval).delete()
        session.query(TaskRun).delete()
        session.query(Task).delete()
        session.commit()
    yield


def create_task(title="A valid factory task", repository=SERVER_REPO):
    response = client.post("/api/v1/tasks", json={"title": title, "repository": repository})
    assert response.status_code == 201
    return response.json()


def expire_run(run_id):
    with SessionLocal() as session:
        run = session.get(TaskRun, run_id)
        run.lease_expires_at = datetime.now(timezone.utc) - timedelta(seconds=5)
        session.commit()


def test_health_checks_database():
    response = client.get("/health")
    assert response.status_code == 200
    assert response.json()["status"] == "ok"


def test_create_and_transition_task():
    task = create_task("Fix multi-file upload validation")
    assert task["status"] == "queued"
    planned = client.post(f"/api/v1/tasks/{task['id']}/transitions", json={
        "status": "planned", "reason": "Requirements accepted",
    })
    assert planned.status_code == 200
    assert planned.json()["status"] == "planned"
    cancelled = client.post(f"/api/v1/tasks/{task['id']}/transitions", json={"status": "cancelled"})
    assert cancelled.status_code == 200


def test_invalid_transition_is_rejected():
    task = create_task("Invalid transition scenario", CLIENT_REPO)
    response = client.post(f"/api/v1/tasks/{task['id']}/transitions", json={"status": "done"})
    assert response.status_code == 409
    cancelled = client.post(f"/api/v1/tasks/{task['id']}/transitions", json={"status": "cancelled"})
    assert cancelled.status_code == 200


def test_repository_outside_allowlist_is_rejected():
    response = client.post("/api/v1/tasks", json={
        "title": "Out of scope repository", "repository": "someone/other-project",
    })
    assert response.status_code == 403


def test_worker_claim_heartbeat_and_complete():
    task = create_task("Worker lifecycle test")
    claim = client.post("/api/v1/worker/claim", json={"worker_id": "test-worker"})
    assert claim.status_code == 200
    payload = claim.json()
    assert payload["task"]["id"] == task["id"]
    assert payload["run"]["attempt"] == 1

    heartbeat = client.post(
        f"/api/v1/worker/runs/{payload['run']['id']}/heartbeat",
        json={"worker_id": "test-worker", "lease_seconds": 600},
    )
    assert heartbeat.status_code == 200

    validation = client.post(
        f"/api/v1/worker/runs/{payload['run']['id']}/validation",
        json={"worker_id": "test-worker", "checks": [
            {"name": "pytest", "command": "pytest", "exit_code": 0, "duration_seconds": 2.4, "output_tail": "all passed"},
        ], "workspace": "test-worktree", "branch_name": "factory/test"},
    )
    assert validation.status_code == 200
    assert validation.json()["local_validation_status"] == "passed"

    review = client.post(
        f"/api/v1/worker/runs/{payload['run']['id']}/review",
        json={"worker_id": "test-worker", "reviewer_target": "independent-reviewer", "decision": "approved",
              "findings": [], "checks": [
                  {"name": "pytest", "command": "pytest", "exit_code": 0, "duration_seconds": 3.2, "output_tail": "all passed"},
              ]},
    )
    assert review.status_code == 200
    assert review.json()["reviewer_status"] == "approved"

    complete = client.post(
        f"/api/v1/worker/runs/{payload['run']['id']}/complete",
        json={"worker_id": "test-worker", "outcome": "in_review", "summary": "Checks completed", "branch_name": "factory/test", "commit_sha": "abcdef0123456789", "pull_request_url": "https://github.com/erfankasraie/Chetap-print-server/pull/42"},
    )
    assert complete.status_code == 200
    assert complete.json()["task"]["status"] == "in_review"
    assert complete.json()["run"]["pull_request_url"].endswith("/pull/42")
    assert complete.json()["run"]["local_validation_status"] == "passed"

    events = client.get(f"/api/v1/tasks/{task['id']}/events")
    assert events.status_code == 200
    assert [event["event_type"] for event in events.json()] == [
        "task.created", "task.claimed", "task.local_validation_reported", "task.independent_review_reported", "task.run_completed",
    ]


def test_worker_cannot_complete_another_workers_run():
    create_task("Worker ownership test")
    claim = client.post("/api/v1/worker/claim", json={"worker_id": "worker-a"}).json()
    response = client.post(
        f"/api/v1/worker/runs/{claim['run']['id']}/complete",
        json={"worker_id": "worker-b", "outcome": "in_review"},
    )
    assert response.status_code == 409


def test_worker_returns_empty_queue():
    response = client.post("/api/v1/worker/claim", json={"worker_id": "idle-worker"})
    assert response.status_code == 200
    assert response.json() == {"task": None, "run": None}


def test_cancelled_task_rejects_late_worker_updates():
    task = create_task("Cancellation race scenario")
    claim = client.post("/api/v1/worker/claim", json={"worker_id": "cancel-worker"}).json()
    run_id = claim["run"]["id"]

    cancelled = client.post(
        f"/api/v1/tasks/{task['id']}/transitions",
        json={"status": "cancelled", "reason": "User cancelled the task"},
    )
    assert cancelled.status_code == 200

    complete = client.post(
        f"/api/v1/worker/runs/{run_id}/complete",
        json={"worker_id": "cancel-worker", "outcome": "in_review"},
    )
    assert complete.status_code == 409

    heartbeat = client.post(
        f"/api/v1/worker/runs/{run_id}/heartbeat",
        json={"worker_id": "cancel-worker"},
    )
    assert heartbeat.status_code == 409


def test_expired_lease_is_recovered_and_retried():
    task = create_task("Lease recovery test")
    first = client.post("/api/v1/worker/claim", json={"worker_id": "worker-one"}).json()
    expire_run(first["run"]["id"])

    second = client.post("/api/v1/worker/claim", json={"worker_id": "worker-two"}).json()
    assert second["task"]["id"] == task["id"]
    assert second["run"]["attempt"] == 2

    with SessionLocal() as session:
        old_run = session.get(TaskRun, first["run"]["id"])
        assert old_run.status == RunStatus.ABANDONED.value


def test_expired_lease_cannot_be_renewed_or_completed():
    create_task("Expired lease rejection test")
    claim = client.post("/api/v1/worker/claim", json={"worker_id": "worker-one"}).json()
    run_id = claim["run"]["id"]
    expire_run(run_id)

    heartbeat = client.post(
        f"/api/v1/worker/runs/{run_id}/heartbeat",
        json={"worker_id": "worker-one"},
    )
    complete = client.post(
        f"/api/v1/worker/runs/{run_id}/complete",
        json={"worker_id": "worker-one", "outcome": "in_review"},
    )
    assert heartbeat.status_code == 409
    assert complete.status_code == 409


def test_retry_limit_marks_task_failed(monkeypatch):
    monkeypatch.setattr(settings, "max_task_attempts", 1)
    task = create_task("Retry exhaustion test")
    first = client.post("/api/v1/worker/claim", json={"worker_id": "worker-one"}).json()
    expire_run(first["run"]["id"])

    response = client.post("/api/v1/worker/claim", json={"worker_id": "worker-two"})
    assert response.status_code == 200
    assert response.json() == {"task": None, "run": None}
    detail = client.get(f"/api/v1/tasks/{task['id']}")
    assert detail.json()["status"] == "failed"


def test_policies_endpoint_requires_production_authentication(monkeypatch):
    monkeypatch.setattr(settings, "environment", "production")
    monkeypatch.setattr(settings, "factory_api_key", "test-secret-with-more-than-thirty-two-characters")

    assert client.get("/api/v1/policies").status_code == 401
    response = client.get("/api/v1/policies", headers={"Authorization": "Bearer test-secret-with-more-than-thirty-two-characters"})
    assert response.status_code == 200


def test_openmausbot_worker_builds_scoped_task_prompt():
    from workers.openmausbot_worker import build_task_prompt

    task = {
        "id": "12345678-1234-4234-8234-123456789abc",
        "task_type": "bug",
        "title": "Fix upload validation",
        "repository": SERVER_REPO,
        "description": "More than six images fail with a misleading error.",
        "attempt": 2,
    }
    prompt = build_task_prompt(task)
    assert SERVER_REPO in prompt
    assert "factory/task-12345678-attempt-2" in prompt
    assert "Do not deploy, merge" in prompt
    assert "Chetap-print-client" not in prompt


def test_openmausbot_worker_classifies_cli_outcomes():
    from workers.openmausbot_worker import classify_cli_result

    completed, _ = classify_cli_result('{"state":"completed","finalReply":"PR ready"}', 0)
    blocked, _ = classify_cli_result('{"state":"needs-input"}', 3)
    failed, _ = classify_cli_result('{"state":"failed"}', 1)
    assert completed == "in_review"
    assert blocked == "blocked"
    assert failed == "failed"


def test_openmausbot_worker_does_not_pass_factory_secrets_to_agent(monkeypatch):
    from workers.openmausbot_worker import safe_child_environment

    monkeypatch.setenv("FACTORY_API_KEY", "factory-secret")
    monkeypatch.setenv("GITHUB_TOKEN", "github-secret")
    monkeypatch.setenv("FACTORY_GITHUB_TOKEN", "factory-github-secret")
    monkeypatch.setenv("FACTORY_APPROVAL_KEY", "approval-secret")
    monkeypatch.setenv("GIT_CONFIG_COUNT", "1")
    monkeypatch.setenv("GIT_CONFIG_KEY_0", "http.extraheader")
    monkeypatch.setenv("GIT_CONFIG_VALUE_0", "authorization: bearer github-secret")
    monkeypatch.setenv("OPENMAUSBOT_TOKEN", "maus-token")
    env = safe_child_environment()
    assert "FACTORY_API_KEY" not in env
    assert "GITHUB_TOKEN" not in env
    assert "FACTORY_GITHUB_TOKEN" not in env
    assert "FACTORY_APPROVAL_KEY" not in env
    assert not any(key.startswith("GIT_CONFIG_") for key in env)
    assert env["OPENMAUSBOT_TOKEN"] == "maus-token"


def test_worker_config_rejects_unsafe_poll_interval(monkeypatch):
    from workers.openmausbot_worker import WorkerConfig

    monkeypatch.setenv("FACTORY_API_KEY", "factory-secret")
    monkeypatch.setenv("OPENMAUSBOT_TARGET", "factory-lead")
    monkeypatch.setenv("OPENMAUSBOT_REVIEWER_TARGET", "factory-reviewer")
    monkeypatch.setenv("FACTORY_POLL_SECONDS", "0")
    with pytest.raises(RuntimeError, match="at least 1"):
        WorkerConfig.from_env()



def test_postgres_concurrent_claimers_do_not_receive_the_same_task():
    from concurrent.futures import ThreadPoolExecutor

    from apps.control_plane.factory.main import engine

    if engine.dialect.name != "postgresql":
        pytest.skip("PostgreSQL row-locking integration test")

    task = create_task("Concurrent worker claim test")

    def claim(worker_id):
        return client.post("/api/v1/worker/claim", json={"worker_id": worker_id}).json()

    with ThreadPoolExecutor(max_workers=2) as pool:
        results = list(pool.map(claim, ["concurrent-a", "concurrent-b"]))

    claimed = [result["task"]["id"] for result in results if result["task"] is not None]
    assert claimed == [task["id"]]
    assert sum(result["task"] is None for result in results) == 1



def test_in_review_requires_a_passing_local_validation_report():
    create_task("Local quality gate required")
    claim = client.post("/api/v1/worker/claim", json={"worker_id": "gate-worker"}).json()
    response = client.post(
        f"/api/v1/worker/runs/{claim['run']['id']}/complete",
        json={"worker_id": "gate-worker", "outcome": "in_review"},
    )
    assert response.status_code == 409
    assert "local validation" in response.json()["detail"].lower()


def test_failed_local_check_blocks_review_completion():
    create_task("Failed local check blocks review")
    claim = client.post("/api/v1/worker/claim", json={"worker_id": "gate-worker"}).json()
    report = client.post(
        f"/api/v1/worker/runs/{claim['run']['id']}/validation",
        json={"worker_id": "gate-worker", "checks": [
            {"name": "pytest", "command": "pytest", "exit_code": 1, "duration_seconds": 3.1, "output_tail": "1 failed"},
        ]},
    )
    assert report.status_code == 200
    assert report.json()["local_validation_status"] == "failed"
    complete = client.post(
        f"/api/v1/worker/runs/{claim['run']['id']}/complete",
        json={"worker_id": "gate-worker", "outcome": "in_review"},
    )
    assert complete.status_code == 409


def test_worker_parses_machine_readable_local_validation_report():
    from workers.openmausbot_worker import parse_agent_report

    report = {"local_validation": {"checks": [
        {"name": "cargo test", "command": "cargo test", "exit_code": 0, "duration_seconds": 7.5, "output_tail": "ok"},
    ]}, "branch_name": "factory/example"}
    stdout = json.dumps({"state": "completed", "finalReply": json.dumps(report)})
    assert parse_agent_report(stdout)["local_validation"]["checks"][0]["exit_code"] == 0
    fenced = json.dumps({"state": "completed", "finalReply": "Report follows:\n```json\n" + json.dumps(report) + "\n```"})
    assert parse_agent_report(fenced)["branch_name"] == "factory/example"


def test_local_validation_report_redacts_common_secrets():
    create_task("Local report redaction test")
    claim = client.post("/api/v1/worker/claim", json={"worker_id": "redact-worker"}).json()
    response = client.post(
        f"/api/v1/worker/runs/{claim['run']['id']}/validation",
        json={"worker_id": "redact-worker", "checks": [
            {
                "name": "pytest",
                "command": "pytest --token=secret-value",
                "exit_code": 0,
                "duration_seconds": 1.0,
                "output_tail": "Authorization: Bearer abcdef123456 token=secret-value",
            },
        ]},
    )
    assert response.status_code == 200
    report = response.json()["local_validation_report"]["checks"][0]
    assert "secret-value" not in report["command"]
    assert "abcdef123456" not in report["output_tail"]


def test_done_transition_requires_local_validation_even_for_api_user():
    task = create_task("Human completion gate")
    planned = client.post(
        f"/api/v1/tasks/{task['id']}/transitions",
        json={"status": "planned"},
    )
    assert planned.status_code == 200
    started = client.post(
        f"/api/v1/tasks/{task['id']}/transitions",
        json={"status": "in_progress"},
    )
    assert started.status_code == 200
    in_review = client.post(
        f"/api/v1/tasks/{task['id']}/transitions",
        json={"status": "in_review"},
    )
    assert in_review.status_code == 409
    done = client.post(
        f"/api/v1/tasks/{task['id']}/transitions",
        json={"status": "done"},
    )
    assert done.status_code == 409


def test_done_requires_separate_commit_bound_human_approval(monkeypatch):
    task = create_task("Human approval workflow")
    claim = client.post("/api/v1/worker/claim", json={"worker_id": "approval-worker"}).json()
    run_id = claim["run"]["id"]
    commit_sha = "abcdef0123456789abcdef0123456789abcdef01"
    report = client.post(
        f"/api/v1/worker/runs/{run_id}/validation",
        json={"worker_id": "approval-worker", "checks": [
            {"name": "pytest", "command": "pytest", "exit_code": 0, "duration_seconds": 4.0},
        ], "branch_name": "factory/approval", "commit_sha": commit_sha},
    )
    assert report.status_code == 200
    review = client.post(
        f"/api/v1/worker/runs/{run_id}/review",
        json={"worker_id": "approval-worker", "reviewer_target": "independent-reviewer",
              "decision": "approved", "checks": [
                  {"name": "pytest", "command": "pytest", "exit_code": 0, "duration_seconds": 2.0},
              ]},
    )
    assert review.status_code == 200
    complete = client.post(
        f"/api/v1/worker/runs/{run_id}/complete",
        json={"worker_id": "approval-worker", "outcome": "in_review", "commit_sha": commit_sha},
    )
    assert complete.status_code == 200

    monkeypatch.setattr(settings, "factory_approval_key", "separate-approval-secret-with-more-than-32-chars")
    denied = client.post(
        f"/api/v1/tasks/{task['id']}/approve",
        json={"note": "Reviewed locally"},
        headers={"X-Approval-Key": "wrong", "X-Approver-Identity": "human@example.test"},
    )
    assert denied.status_code == 401

    approved = client.post(
        f"/api/v1/tasks/{task['id']}/approve",
        json={"note": "Reviewed locally"},
        headers={"X-Approval-Key": "separate-approval-secret-with-more-than-32-chars", "X-Approver-Identity": "human@example.test"},
    )
    assert approved.status_code == 201
    assert approved.json()["commit_sha"] == commit_sha

    done = client.post(
        f"/api/v1/tasks/{task['id']}/transitions",
        json={"status": "done", "reason": "Human approved the current commit"},
    )
    assert done.status_code == 200
    assert done.json()["status"] == "done"


def test_github_pr_sync_is_read_only_and_checks_task_binding(monkeypatch):
    task = create_task("GitHub metadata sync")
    claim = client.post("/api/v1/worker/claim", json={"worker_id": "github-worker"}).json()
    run_id = claim["run"]["id"]
    commit_sha = "1234567890abcdef1234567890abcdef12345678"
    client.post(
        f"/api/v1/worker/runs/{run_id}/validation",
        json={"worker_id": "github-worker", "checks": [
            {"name": "cargo test", "command": "cargo test", "exit_code": 0, "duration_seconds": 9.0},
        ], "branch_name": "factory/github-sync", "commit_sha": commit_sha},
    )
    client.post(
        f"/api/v1/worker/runs/{run_id}/review",
        json={"worker_id": "github-worker", "reviewer_target": "independent-reviewer",
              "decision": "approved", "checks": [
                  {"name": "cargo test", "command": "cargo test", "exit_code": 0, "duration_seconds": 4.0},
              ]},
    )
    client.post(
        f"/api/v1/worker/runs/{run_id}/complete",
        json={
            "worker_id": "github-worker",
            "outcome": "in_review",
            "branch_name": "factory/github-sync",
            "commit_sha": commit_sha,
            "pull_request_url": "https://github.com/erfankasraie/Chetap-print-server/pull/42",
        },
    )
    monkeypatch.setattr(settings, "factory_github_token", "read-only-token")

    class FakeResponse:
        def __init__(self, value):
            self.value = value

        def raise_for_status(self):
            return None

        def json(self):
            return self.value

    def fake_get(url, headers, timeout):
        assert headers["Authorization"] == "Bearer read-only-token"
        if url.endswith("/reviews"):
            return FakeResponse([{"user": {"login": "reviewer"}, "state": "APPROVED"}])
        return FakeResponse({
            "head": {"sha": commit_sha, "ref": "factory/github-sync"},
            "base": {"ref": "main"},
            "state": "open",
            "draft": True,
            "merged": False,
        })

    monkeypatch.setattr("apps.control_plane.factory.main.httpx.get", fake_get)
    response = client.post(f"/api/v1/tasks/{task['id']}/github-sync")
    assert response.status_code == 200
    assert response.json()["github_pr_state"] == "open"
    assert response.json()["github_review_state"] == "approved"
    assert response.json()["github_is_draft"] is True


def test_github_pr_sync_is_disabled_without_factory_token(monkeypatch):
    task = create_task("GitHub sync disabled")
    monkeypatch.setattr(settings, "factory_github_token", "")
    response = client.post(f"/api/v1/tasks/{task['id']}/github-sync")
    assert response.status_code == 503


def test_reviewer_approval_requires_successful_independent_check():
    create_task("Reviewer evidence required")
    claim = client.post("/api/v1/worker/claim", json={"worker_id": "review-gate"}).json()
    run_id = claim["run"]["id"]
    client.post(
        f"/api/v1/worker/runs/{run_id}/validation",
        json={"worker_id": "review-gate", "checks": [
            {"name": "pytest", "command": "pytest", "exit_code": 0, "duration_seconds": 1.0},
        ]},
    )
    response = client.post(
        f"/api/v1/worker/runs/{run_id}/review",
        json={"worker_id": "review-gate", "reviewer_target": "independent-reviewer",
              "decision": "approved", "checks": [
                  {"name": "pytest", "command": "pytest", "exit_code": 1, "duration_seconds": 1.0},
              ]},
    )
    assert response.status_code == 409


def test_worker_reviewer_prompt_requires_independent_read_only_review():
    from workers.openmausbot_worker import build_reviewer_prompt

    prompt = build_reviewer_prompt(
        {"id": "12345678-1234-4234-8234-123456789abc", "repository": SERVER_REPO, "title": "Check change"},
        {"branch_name": "factory/review", "commit_sha": "abcdef12345678", "pull_request_url": None},
    )
    assert "Do not modify files" in prompt
    assert "changes_requested" in prompt
    assert "GitHub Actions" in prompt


def test_worker_config_rejects_same_implementation_and_reviewer_bot(monkeypatch):
    from workers.openmausbot_worker import WorkerConfig

    monkeypatch.setenv("FACTORY_API_KEY", "factory-secret")
    monkeypatch.setenv("OPENMAUSBOT_TARGET", "same-bot")
    monkeypatch.setenv("OPENMAUSBOT_REVIEWER_TARGET", "same-bot")
    with pytest.raises(RuntimeError, match="different bot"):
        WorkerConfig.from_env()


def test_human_approval_rejects_example_placeholder(monkeypatch):
    monkeypatch.setattr(settings, "factory_approval_key", "replace-with-a-different-long-random-approval-secret")
    task = create_task("Placeholder approval key")
    claim = client.post("/api/v1/worker/claim", json={"worker_id": "approval-worker"}).json()
    response = client.post(
        f"/api/v1/tasks/{task['id']}/approve",
        json={"note": "should not pass"},
        headers={"X-Approval-Key": settings.factory_approval_key, "X-Approver-Identity": "human"},
    )
    assert response.status_code == 401


def test_worker_config_requires_separate_reviewer_bot(monkeypatch):
    from workers.openmausbot_worker import WorkerConfig

    monkeypatch.setenv("FACTORY_API_KEY", "factory-secret")
    monkeypatch.setenv("OPENMAUSBOT_TARGET", "factory-lead")
    monkeypatch.delenv("OPENMAUSBOT_REVIEWER_TARGET", raising=False)
    with pytest.raises(RuntimeError, match="OPENMAUSBOT_REVIEWER_TARGET"):
        WorkerConfig.from_env()
