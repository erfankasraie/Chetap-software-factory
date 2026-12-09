from fastapi.testclient import TestClient

from apps.control_plane.factory.main import app

client = TestClient(app)
SERVER_REPO = "erfankasraie/Chetap-print-server"
CLIENT_REPO = "erfankasraie/Chetap-print-client"


def create_task(title="A valid factory task", repository=SERVER_REPO):
    response = client.post("/api/v1/tasks", json={"title": title, "repository": repository})
    assert response.status_code == 201
    return response.json()


def test_health():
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

    complete = client.post(
        f"/api/v1/worker/runs/{payload['run']['id']}/complete",
        json={"worker_id": "test-worker", "outcome": "in_review", "summary": "Checks completed"},
    )
    assert complete.status_code == 200
    assert complete.json()["task"]["status"] == "in_review"

    events = client.get(f"/api/v1/tasks/{task['id']}/events")
    assert events.status_code == 200
    assert [event["event_type"] for event in events.json()] == [
        "task.created", "task.claimed", "task.run_completed",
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


def test_openmausbot_worker_builds_scoped_task_prompt():
    from workers.openmausbot_worker import build_task_prompt

    task = {
        "id": "12345678-1234-4234-8234-123456789abc",
        "task_type": "bug",
        "title": "Fix upload validation",
        "repository": SERVER_REPO,
        "description": "More than six images fail with a misleading error.",
    }
    prompt = build_task_prompt(task)
    assert SERVER_REPO in prompt
    assert "factory/task-12345678" in prompt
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
    monkeypatch.setenv("OPENMAUSBOT_TOKEN", "maus-token")
    env = safe_child_environment()
    assert "FACTORY_API_KEY" not in env
    assert "GITHUB_TOKEN" not in env
    assert env["OPENMAUSBOT_TOKEN"] == "maus-token"
