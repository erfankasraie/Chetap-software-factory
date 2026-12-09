from fastapi.testclient import TestClient

from apps.control_plane.factory.main import app

client = TestClient(app)


def test_health():
    response = client.get("/health")
    assert response.status_code == 200
    assert response.json()["status"] == "ok"


def test_create_and_transition_task():
    created = client.post("/api/v1/tasks", json={
        "title": "Fix multi-file upload validation",
        "description": "A regression test task",
        "repository": "erfankasraie/Chetap-print-server",
        "task_type": "bug",
    })
    assert created.status_code == 201
    task = created.json()
    assert task["status"] == "queued"
    planned = client.post(f"/api/v1/tasks/{task['id']}/transitions", json={
        "status": "planned", "reason": "Requirements accepted",
    })
    assert planned.status_code == 200
    assert planned.json()["status"] == "planned"


def test_invalid_transition_is_rejected():
    created = client.post("/api/v1/tasks", json={
        "title": "A valid test task",
        "repository": "erfankasraie/Chetap-print-client",
    })
    task_id = created.json()["id"]
    response = client.post(f"/api/v1/tasks/{task_id}/transitions", json={"status": "done"})
    assert response.status_code == 409
