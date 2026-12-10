from __future__ import annotations

from datetime import datetime, timedelta, timezone
import re
from enum import StrEnum
from typing import Annotated
from uuid import UUID, uuid4
from urllib.parse import urlparse

from fastapi import Depends, FastAPI, Header, HTTPException, status
import httpx
from pydantic import BaseModel, Field
from pydantic_settings import BaseSettings, SettingsConfigDict
from sqlalchemy import DateTime, ForeignKey, JSON, String, Text, create_engine, select, text
from sqlalchemy.orm import DeclarativeBase, Mapped, Session, mapped_column, sessionmaker


class Settings(BaseSettings):
    model_config = SettingsConfigDict(env_file=".env", extra="ignore")
    database_url: str = "sqlite:///./factory.db"
    factory_api_key: str = "dev-only-change-me"
    environment: str = "development"
    max_task_attempts: int = 3
    factory_github_token: str = ""
    factory_approval_key: str = "dev-only-approval-change-me"


settings = Settings()
connect_args = {"check_same_thread": False} if settings.database_url.startswith("sqlite") else {}
engine = create_engine(settings.database_url, connect_args=connect_args, pool_pre_ping=True)
SessionLocal = sessionmaker(bind=engine, expire_on_commit=False)


class Base(DeclarativeBase):
    pass


class TaskStatus(StrEnum):
    QUEUED = "queued"
    PLANNED = "planned"
    IN_PROGRESS = "in_progress"
    IN_REVIEW = "in_review"
    BLOCKED = "blocked"
    DONE = "done"
    FAILED = "failed"
    CANCELLED = "cancelled"


class RunStatus(StrEnum):
    CLAIMED = "claimed"
    COMPLETED = "completed"
    ABANDONED = "abandoned"


TRANSITIONS: dict[TaskStatus, set[TaskStatus]] = {
    TaskStatus.QUEUED: {TaskStatus.PLANNED, TaskStatus.CANCELLED, TaskStatus.FAILED},
    TaskStatus.PLANNED: {TaskStatus.IN_PROGRESS, TaskStatus.BLOCKED, TaskStatus.CANCELLED, TaskStatus.FAILED},
    TaskStatus.IN_PROGRESS: {TaskStatus.IN_REVIEW, TaskStatus.BLOCKED, TaskStatus.FAILED, TaskStatus.CANCELLED},
    TaskStatus.IN_REVIEW: {TaskStatus.IN_PROGRESS, TaskStatus.DONE, TaskStatus.BLOCKED, TaskStatus.FAILED},
    TaskStatus.BLOCKED: {TaskStatus.PLANNED, TaskStatus.IN_PROGRESS, TaskStatus.CANCELLED, TaskStatus.FAILED},
    TaskStatus.FAILED: {TaskStatus.QUEUED},
    TaskStatus.DONE: set(),
    TaskStatus.CANCELLED: set(),
}

ALLOWED_REPOSITORIES = {
    "erfankasraie/Chetap-print-server",
    "erfankasraie/Chetap-print-client",
}


class Task(Base):
    __tablename__ = "tasks"
    id: Mapped[str] = mapped_column(String(36), primary_key=True)
    title: Mapped[str] = mapped_column(String(200))
    description: Mapped[str] = mapped_column(Text, default="")
    repository: Mapped[str] = mapped_column(String(200))
    task_type: Mapped[str] = mapped_column(String(30), default="feature")
    status: Mapped[str] = mapped_column(String(30), default=TaskStatus.QUEUED.value)
    requested_by: Mapped[str] = mapped_column(String(100), default="api")
    created_at: Mapped[datetime] = mapped_column(DateTime(timezone=True), default=lambda: datetime.now(timezone.utc))
    updated_at: Mapped[datetime] = mapped_column(DateTime(timezone=True), default=lambda: datetime.now(timezone.utc))


class TaskRun(Base):
    __tablename__ = "task_runs"
    id: Mapped[str] = mapped_column(String(36), primary_key=True)
    task_id: Mapped[str] = mapped_column(ForeignKey("tasks.id"), index=True)
    attempt: Mapped[int]
    worker_id: Mapped[str] = mapped_column(String(120))
    status: Mapped[str] = mapped_column(String(30), default=RunStatus.CLAIMED.value)
    lease_expires_at: Mapped[datetime] = mapped_column(DateTime(timezone=True), index=True)
    created_at: Mapped[datetime] = mapped_column(DateTime(timezone=True), default=lambda: datetime.now(timezone.utc))
    finished_at: Mapped[datetime | None] = mapped_column(DateTime(timezone=True), nullable=True)
    result_summary: Mapped[str] = mapped_column(Text, default="")
    local_validation_status: Mapped[str] = mapped_column(String(20), default="not_run")
    local_validation_report: Mapped[dict] = mapped_column(JSON, default=dict)
    branch_name: Mapped[str | None] = mapped_column(String(200), nullable=True)
    commit_sha: Mapped[str | None] = mapped_column(String(64), nullable=True)
    pull_request_url: Mapped[str | None] = mapped_column(String(500), nullable=True)
    github_pr_state: Mapped[str | None] = mapped_column(String(20), nullable=True)
    github_review_state: Mapped[str | None] = mapped_column(String(30), nullable=True)
    github_is_draft: Mapped[bool | None] = mapped_column(nullable=True)
    github_synced_at: Mapped[datetime | None] = mapped_column(DateTime(timezone=True), nullable=True)
    reviewer_status: Mapped[str] = mapped_column(String(24), default="pending")
    reviewer_report: Mapped[dict] = mapped_column(JSON, default=dict)
    reviewer_target: Mapped[str | None] = mapped_column(String(120), nullable=True)


class TaskApproval(Base):
    __tablename__ = "task_approvals"
    id: Mapped[str] = mapped_column(String(36), primary_key=True)
    task_id: Mapped[str] = mapped_column(ForeignKey("tasks.id"), index=True)
    approver: Mapped[str] = mapped_column(String(120))
    decision: Mapped[str] = mapped_column(String(20))
    commit_sha: Mapped[str] = mapped_column(String(64))
    note: Mapped[str] = mapped_column(Text, default="")
    created_at: Mapped[datetime] = mapped_column(DateTime(timezone=True), default=lambda: datetime.now(timezone.utc))


class AuditEvent(Base):
    __tablename__ = "audit_events"
    id: Mapped[str] = mapped_column(String(36), primary_key=True)
    task_id: Mapped[str] = mapped_column(ForeignKey("tasks.id"), index=True)
    actor: Mapped[str] = mapped_column(String(120))
    event_type: Mapped[str] = mapped_column(String(60))
    from_status: Mapped[str | None] = mapped_column(String(30), nullable=True)
    to_status: Mapped[str | None] = mapped_column(String(30), nullable=True)
    details: Mapped[dict] = mapped_column(JSON, default=dict)
    created_at: Mapped[datetime] = mapped_column(DateTime(timezone=True), default=lambda: datetime.now(timezone.utc))


if settings.environment == "development":
    Base.metadata.create_all(engine)

app = FastAPI(title="Chetap Software Factory", version="0.2.0")


def db_session():
    with SessionLocal() as session:
        yield session


def require_api_key(authorization: Annotated[str | None, Header()] = None) -> None:
    if settings.environment != "development":
        expected = f"Bearer {settings.factory_api_key}"
        if (
            authorization != expected
            or settings.factory_api_key == "dev-only-change-me"
            or settings.factory_api_key.startswith("replace-with-")
            or len(settings.factory_api_key) < 32
        ):
            raise HTTPException(status_code=401, detail="Invalid or unconfigured factory API key")


def require_human_approval(
    approval_key: Annotated[str | None, Header(alias="X-Approval-Key")] = None,
    approver: Annotated[str | None, Header(alias="X-Approver-Identity")] = None,
) -> str:
    if (
        not approver
        or approval_key != settings.factory_approval_key
        or settings.factory_approval_key == "dev-only-approval-change-me"
        or settings.factory_approval_key.startswith("replace-with-")
        or len(settings.factory_approval_key) < 32
    ):
        raise HTTPException(status_code=401, detail="A separately configured human approval credential is required")
    return approver


class TaskCreate(BaseModel):
    title: str = Field(min_length=4, max_length=200)
    description: str = Field(default="", max_length=20_000)
    repository: str = Field(pattern=r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
    task_type: str = Field(default="feature", pattern=r"^(feature|bug|chore|security|docs)$")
    requested_by: str = Field(default="api", max_length=100)


class TaskTransition(BaseModel):
    status: TaskStatus
    reason: str = Field(default="", max_length=2_000)


class ApprovalRequest(BaseModel):
    note: str = Field(default="", max_length=2_000)


class WorkerClaim(BaseModel):
    worker_id: str = Field(min_length=2, max_length=120)
    lease_seconds: int = Field(default=300, ge=60, le=3600)


class WorkerHeartbeat(BaseModel):
    worker_id: str = Field(min_length=2, max_length=120)
    lease_seconds: int = Field(default=300, ge=60, le=3600)


class LocalCheck(BaseModel):
    name: str = Field(min_length=1, max_length=120)
    command: str = Field(min_length=1, max_length=500)
    exit_code: int
    duration_seconds: float = Field(ge=0, le=86_400)
    output_tail: str = Field(default="", max_length=2_000)


class WorkerValidation(BaseModel):
    worker_id: str = Field(min_length=2, max_length=120)
    checks: list[LocalCheck] = Field(min_length=1, max_length=50)
    workspace: str = Field(default="agent-local", max_length=120)
    commit_sha: str | None = Field(default=None, pattern=r"^[0-9a-f]{7,64}$")
    branch_name: str | None = Field(default=None, max_length=200)


class WorkerReview(BaseModel):
    worker_id: str = Field(min_length=2, max_length=120)
    reviewer_target: str = Field(min_length=2, max_length=120)
    decision: str = Field(pattern=r"^(approved|changes_requested)$")
    findings: list[str] = Field(default_factory=list, max_length=100)
    checks: list[LocalCheck] = Field(default_factory=list, max_length=50)


class WorkerCompletion(BaseModel):
    worker_id: str = Field(min_length=2, max_length=120)
    outcome: str = Field(pattern=r"^(in_review|blocked|failed)$")
    summary: str = Field(default="", max_length=10_000)
    branch_name: str | None = Field(default=None, max_length=200)
    commit_sha: str | None = Field(default=None, pattern=r"^[0-9a-f]{7,64}$")
    pull_request_url: str | None = Field(default=None, max_length=500)


def now_utc() -> datetime:
    return datetime.now(timezone.utc)


def as_utc(value: datetime) -> datetime:
    return value.replace(tzinfo=timezone.utc) if value.tzinfo is None else value


def add_event(
    session: Session,
    task_id: str,
    actor: str,
    event_type: str,
    from_status: str | None = None,
    to_status: str | None = None,
    details: dict | None = None,
) -> None:
    session.add(AuditEvent(
        id=str(uuid4()), task_id=task_id, actor=actor, event_type=event_type,
        from_status=from_status, to_status=to_status, details=details or {},
    ))


def serialize_task(task: Task) -> dict:
    return {
        "id": task.id, "title": task.title, "description": task.description,
        "repository": task.repository, "task_type": task.task_type, "status": task.status,
        "requested_by": task.requested_by, "created_at": task.created_at,
        "updated_at": task.updated_at,
    }


def serialize_run(run: TaskRun) -> dict:
    return {
        "id": run.id, "task_id": run.task_id, "attempt": run.attempt,
        "worker_id": run.worker_id, "status": run.status,
        "lease_expires_at": run.lease_expires_at, "created_at": run.created_at,
        "finished_at": run.finished_at, "result_summary": run.result_summary,
        "local_validation_status": run.local_validation_status,
        "local_validation_report": run.local_validation_report,
        "branch_name": run.branch_name, "commit_sha": run.commit_sha,
        "pull_request_url": run.pull_request_url,
        "github_pr_state": run.github_pr_state,
        "github_review_state": run.github_review_state,
        "github_is_draft": run.github_is_draft,
        "github_synced_at": run.github_synced_at,
        "reviewer_status": run.reviewer_status,
        "reviewer_report": run.reviewer_report,
        "reviewer_target": run.reviewer_target,
    }


def get_run_or_404(session: Session, run_id: UUID) -> TaskRun:
    run = session.get(TaskRun, str(run_id))
    if not run:
        raise HTTPException(status_code=404, detail="Task run not found")
    return run


@app.get("/health")
def health(session: Session = Depends(db_session)):
    try:
        session.execute(text("SELECT 1"))
    except Exception as exc:
        raise HTTPException(status_code=503, detail="Database unavailable") from exc
    return {"status": "ok", "service": "factory-control-plane", "version": app.version}


@app.post("/api/v1/tasks", status_code=status.HTTP_201_CREATED, dependencies=[Depends(require_api_key)])
def create_task(payload: TaskCreate, session: Session = Depends(db_session)):
    if payload.repository not in ALLOWED_REPOSITORIES:
        raise HTTPException(status_code=403, detail="Repository is not in the factory allowlist")
    task = Task(
        id=str(uuid4()), title=payload.title, description=payload.description,
        repository=payload.repository, task_type=payload.task_type, requested_by=payload.requested_by,
    )
    session.add(task)
    session.flush()
    add_event(session, task.id, payload.requested_by, "task.created", to_status=task.status)
    session.commit()
    session.refresh(task)
    return serialize_task(task)


@app.get("/api/v1/tasks", dependencies=[Depends(require_api_key)])
def list_tasks(task_status: TaskStatus | None = None, limit: int = 50, session: Session = Depends(db_session)):
    query = select(Task).order_by(Task.created_at.desc()).limit(min(max(limit, 1), 200))
    if task_status:
        query = query.where(Task.status == task_status.value)
    return [serialize_task(task) for task in session.scalars(query)]


@app.get("/api/v1/tasks/{task_id}", dependencies=[Depends(require_api_key)])
def get_task(task_id: UUID, session: Session = Depends(db_session)):
    task = session.get(Task, str(task_id))
    if not task:
        raise HTTPException(status_code=404, detail="Task not found")
    return serialize_task(task)


@app.post("/api/v1/tasks/{task_id}/approve", status_code=201, dependencies=[Depends(require_api_key)])
def approve_task(
    task_id: UUID,
    payload: ApprovalRequest,
    approver: str = Depends(require_human_approval),
    session: Session = Depends(db_session),
):
    task = session.get(Task, str(task_id))
    if not task:
        raise HTTPException(status_code=404, detail="Task not found")
    if task.status != TaskStatus.IN_REVIEW.value:
        raise HTTPException(status_code=409, detail="Only tasks in review can be approved")
    run = session.scalar(
        select(TaskRun).where(TaskRun.task_id == task.id).order_by(TaskRun.attempt.desc()).limit(1)
    )
    if (
        not run or run.status != RunStatus.COMPLETED.value
        or run.local_validation_status != "passed" or run.reviewer_status != "approved"
        or not run.commit_sha
    ):
        raise HTTPException(status_code=409, detail="A completed run with passing local validation, independent review and a commit SHA is required")
    approval = TaskApproval(
        id=str(uuid4()), task_id=task.id, approver=approver, decision="approved",
        commit_sha=run.commit_sha, note=payload.note,
    )
    session.add(approval)
    add_event(
        session, task.id, approver, "task.human_approved",
        task.status, task.status, {"run_id": run.id, "commit_sha": run.commit_sha, "note": payload.note},
    )
    session.commit()
    return {
        "task_id": task.id, "approver": approver, "decision": "approved",
        "commit_sha": run.commit_sha, "created_at": approval.created_at,
    }


@app.post("/api/v1/tasks/{task_id}/transitions", dependencies=[Depends(require_api_key)])
def transition_task(task_id: UUID, payload: TaskTransition, session: Session = Depends(db_session)):
    task = session.get(Task, str(task_id))
    if not task:
        raise HTTPException(status_code=404, detail="Task not found")
    current = TaskStatus(task.status)
    if payload.status == TaskStatus.IN_REVIEW:
        raise HTTPException(status_code=409, detail="Only the worker may enter review after local checks and independent review")
    if payload.status == TaskStatus.DONE:
        latest_run = session.scalar(
            select(TaskRun).where(TaskRun.task_id == task.id).order_by(TaskRun.attempt.desc()).limit(1)
        )
        if not latest_run or latest_run.local_validation_status != "passed":
            raise HTTPException(status_code=409, detail="A passing local validation report is required before done")
        latest_approval = session.scalar(
            select(TaskApproval).where(TaskApproval.task_id == task.id).order_by(TaskApproval.created_at.desc()).limit(1)
        )
        if (
            not latest_approval
            or latest_approval.decision != "approved"
            or latest_approval.commit_sha != latest_run.commit_sha
        ):
            raise HTTPException(status_code=409, detail="A human approval for the current commit is required before done")
    if payload.status not in TRANSITIONS[current]:
        raise HTTPException(status_code=409, detail=f"Transition {current.value} -> {payload.status.value} is not allowed")
    task.status = payload.status.value
    task.updated_at = now_utc()
    add_event(session, task.id, "api", "task.transitioned", current.value, task.status, {"reason": payload.reason})
    session.commit()
    session.refresh(task)
    return {**serialize_task(task), "transition_reason": payload.reason}


@app.post("/api/v1/worker/claim", dependencies=[Depends(require_api_key)])
def claim_task(payload: WorkerClaim, session: Session = Depends(db_session)):
    now = now_utc()
    # Lock expired runs so concurrent claimers cannot recover the same lease twice.
    active_runs = session.scalars(
        select(TaskRun)
        .where(TaskRun.status == RunStatus.CLAIMED.value, TaskRun.lease_expires_at <= now)
        .order_by(TaskRun.lease_expires_at.asc())
        .with_for_update(skip_locked=True)
    )
    for run in active_runs:
        task = session.get(Task, run.task_id)
        run.status = RunStatus.ABANDONED.value
        run.finished_at = now
        if task and task.status == TaskStatus.IN_PROGRESS.value:
            previous = task.status
            task.status = TaskStatus.QUEUED.value
            task.updated_at = now
            add_event(session, task.id, "lease-reaper", "task.lease_expired", previous, task.status, {"run_id": run.id, "worker_id": run.worker_id})

    candidates = session.scalars(
        select(Task).where(Task.status.in_([TaskStatus.QUEUED.value, TaskStatus.PLANNED.value]))
        .order_by(Task.created_at.asc()).with_for_update(skip_locked=True)
    )
    task = None
    attempt = 0
    for candidate in candidates:
        previous_attempts = session.scalar(
            select(TaskRun).where(TaskRun.task_id == candidate.id).order_by(TaskRun.attempt.desc()).limit(1)
        )
        attempt = previous_attempts.attempt + 1 if previous_attempts else 1
        if attempt <= settings.max_task_attempts:
            task = candidate
            break
        previous = candidate.status
        candidate.status = TaskStatus.FAILED.value
        candidate.updated_at = now
        add_event(session, candidate.id, "retry-policy", "task.max_attempts_exceeded", previous, candidate.status)

    if task is None:
        session.commit()
        return {"task": None, "run": None}

    previous = task.status
    task.status = TaskStatus.IN_PROGRESS.value
    task.updated_at = now
    run = TaskRun(
        id=str(uuid4()), task_id=task.id, attempt=attempt, worker_id=payload.worker_id,
        status=RunStatus.CLAIMED.value, lease_expires_at=now + timedelta(seconds=payload.lease_seconds),
    )
    session.add(run)
    add_event(session, task.id, payload.worker_id, "task.claimed", previous, task.status, {"run_id": run.id, "attempt": attempt})
    session.commit()
    session.refresh(task)
    session.refresh(run)
    return {"task": serialize_task(task), "run": serialize_run(run)}


@app.post("/api/v1/worker/runs/{run_id}/heartbeat", dependencies=[Depends(require_api_key)])
def heartbeat_run(run_id: UUID, payload: WorkerHeartbeat, session: Session = Depends(db_session)):
    run = get_run_or_404(session, run_id)
    if run.status != RunStatus.CLAIMED.value or run.worker_id != payload.worker_id:
        raise HTTPException(status_code=409, detail="Run is not active for this worker")
    task = session.get(Task, run.task_id)
    if not task or task.status != TaskStatus.IN_PROGRESS.value:
        raise HTTPException(status_code=409, detail="Task is no longer active")
    now = now_utc()
    if as_utc(run.lease_expires_at) <= now:
        raise HTTPException(status_code=409, detail="Run lease has expired")
    run.lease_expires_at = now + timedelta(seconds=payload.lease_seconds)
    session.commit()
    return serialize_run(run)


@app.post("/api/v1/worker/runs/{run_id}/validation", dependencies=[Depends(require_api_key)])
def report_local_validation(run_id: UUID, payload: WorkerValidation, session: Session = Depends(db_session)):
    run = get_run_or_404(session, run_id)
    if run.status != RunStatus.CLAIMED.value or run.worker_id != payload.worker_id:
        raise HTTPException(status_code=409, detail="Run is not active for this worker")
    now = now_utc()
    if as_utc(run.lease_expires_at) <= now:
        raise HTTPException(status_code=409, detail="Run lease has expired")
    task = session.get(Task, run.task_id)
    if not task or task.status != TaskStatus.IN_PROGRESS.value:
        raise HTTPException(status_code=409, detail="Task is no longer active")
    report = payload.model_dump()
    for check in report["checks"]:
        check["command"] = re.sub(
            r"(?i)(token|secret|password)(\s*[=:]\s*)[^\s]+",
            r"\1\2[REDACTED]",
            check["command"],
        )[:500]
        check["output_tail"] = re.sub(
            r"(?i)(authorization:\s*bearer\s+|token\s*[=:]\s*|password\s*[=:]\s*)[^\s]+",
            r"\1[REDACTED]",
            check["output_tail"],
        )[:2_000]
        check["output_tail"] = re.sub(r"(?i)(github_pat_|gh[pousr]_)[A-Za-z0-9_]+", r"\1[REDACTED]", check["output_tail"])
    passed = all(check.exit_code == 0 for check in payload.checks)
    run.local_validation_status = "passed" if passed else "failed"
    run.local_validation_report = report
    run.branch_name = payload.branch_name or run.branch_name
    run.commit_sha = payload.commit_sha or run.commit_sha
    add_event(
        session, task.id, payload.worker_id, "task.local_validation_reported",
        task.status, task.status,
        {"run_id": run.id, "status": run.local_validation_status, "check_count": len(payload.checks), "workspace": payload.workspace},
    )
    session.commit()
    session.refresh(run)
    return serialize_run(run)


@app.post("/api/v1/worker/runs/{run_id}/review", dependencies=[Depends(require_api_key)])
def report_independent_review(run_id: UUID, payload: WorkerReview, session: Session = Depends(db_session)):
    run = get_run_or_404(session, run_id)
    if run.status != RunStatus.CLAIMED.value or run.worker_id != payload.worker_id:
        raise HTTPException(status_code=409, detail="Run is not active for this worker")
    if as_utc(run.lease_expires_at) <= now_utc():
        raise HTTPException(status_code=409, detail="Run lease has expired")
    task = session.get(Task, run.task_id)
    if not task or task.status != TaskStatus.IN_PROGRESS.value:
        raise HTTPException(status_code=409, detail="Task is no longer active")
    if run.local_validation_status != "passed":
        raise HTTPException(status_code=409, detail="Local validation must pass before independent review")
    if payload.decision == "approved" and (
        not payload.checks or any(check.exit_code != 0 for check in payload.checks)
    ):
        raise HTTPException(status_code=409, detail="An approval requires at least one successful independent local check")
    report = payload.model_dump()
    for check in report["checks"]:
        check["command"] = re.sub(r"(?i)(token|secret|password)(\s*[=:]\s*)[^\s]+", r"\1\2[REDACTED]", check["command"])[:500]
        check["output_tail"] = re.sub(r"(?i)(authorization:\s*bearer\s+|token\s*[=:]\s*|password\s*[=:]\s*)[^\s]+", r"\1[REDACTED]", check["output_tail"])[:2_000]
    report["findings"] = [
        re.sub(r"(?i)(token|secret|password)(\s*[=:]\s*)[^\s]+", r"\1\2[REDACTED]", finding)[:1_000]
        for finding in report["findings"]
    ]
    run.reviewer_status = payload.decision
    run.reviewer_target = payload.reviewer_target
    run.reviewer_report = report
    add_event(
        session, task.id, payload.reviewer_target, "task.independent_review_reported",
        task.status, task.status, {"run_id": run.id, "decision": payload.decision, "finding_count": len(payload.findings)},
    )
    session.commit()
    session.refresh(run)
    return serialize_run(run)


@app.post("/api/v1/worker/runs/{run_id}/complete", dependencies=[Depends(require_api_key)])
def complete_run(run_id: UUID, payload: WorkerCompletion, session: Session = Depends(db_session)):
    run = get_run_or_404(session, run_id)
    if run.status != RunStatus.CLAIMED.value or run.worker_id != payload.worker_id:
        raise HTTPException(status_code=409, detail="Run is not active for this worker")
    now = now_utc()
    if as_utc(run.lease_expires_at) <= now:
        raise HTTPException(status_code=409, detail="Run lease has expired")
    task = session.get(Task, run.task_id)
    if not task:
        raise HTTPException(status_code=404, detail="Task not found")
    if task.status != TaskStatus.IN_PROGRESS.value:
        raise HTTPException(status_code=409, detail="Task is no longer active")
    if payload.outcome == "in_review" and run.local_validation_status != "passed":
        raise HTTPException(status_code=409, detail="A passing local validation report is required before review")
    if payload.outcome == "in_review" and run.reviewer_status != "approved":
        raise HTTPException(status_code=409, detail="Independent reviewer approval is required before review")
    previous = task.status
    task.status = payload.outcome
    task.updated_at = now
    run.branch_name = payload.branch_name or run.branch_name
    run.commit_sha = payload.commit_sha or run.commit_sha
    run.pull_request_url = payload.pull_request_url or run.pull_request_url
    run.status = RunStatus.COMPLETED.value
    run.finished_at = now
    run.result_summary = payload.summary
    add_event(session, task.id, payload.worker_id, "task.run_completed", previous, task.status, {"run_id": run.id, "summary": payload.summary})
    session.commit()
    session.refresh(task)
    session.refresh(run)
    return {"task": serialize_task(task), "run": serialize_run(run)}


@app.post("/api/v1/tasks/{task_id}/github-sync", dependencies=[Depends(require_api_key)])
def sync_github_pull_request(task_id: UUID, session: Session = Depends(db_session)):
    if not settings.factory_github_token:
        raise HTTPException(status_code=503, detail="Factory GitHub read integration is not configured")
    task = session.get(Task, str(task_id))
    if not task:
        raise HTTPException(status_code=404, detail="Task not found")
    run = session.scalar(
        select(TaskRun).where(TaskRun.task_id == task.id).order_by(TaskRun.attempt.desc()).limit(1)
    )
    if not run or not run.pull_request_url or not run.commit_sha:
        raise HTTPException(status_code=409, detail="Task has no recorded pull request and commit")
    parsed = urlparse(run.pull_request_url)
    parts = parsed.path.strip("/").split("/")
    if parsed.scheme != "https" or parsed.netloc != "github.com" or len(parts) != 4 or parts[2] != "pull" or not parts[3].isdigit():
        raise HTTPException(status_code=422, detail="Pull request URL is not a canonical GitHub URL")
    repository = f"{parts[0]}/{parts[1]}"
    if repository != task.repository or repository not in ALLOWED_REPOSITORIES:
        raise HTTPException(status_code=403, detail="Pull request repository does not match the task allowlist")
    headers = {
        "Accept": "application/vnd.github+json",
        "Authorization": f"Bearer {settings.factory_github_token}",
        "X-GitHub-Api-Version": "2022-11-28",
    }
    api_root = f"https://api.github.com/repos/{repository}/pulls/{parts[3]}"
    try:
        pr_response = httpx.get(api_root, headers=headers, timeout=15.0)
        pr_response.raise_for_status()
        pr_data = pr_response.json()
        reviews_response = httpx.get(f"{api_root}/reviews", headers=headers, timeout=15.0)
        reviews_response.raise_for_status()
        reviews = reviews_response.json()
    except httpx.HTTPError as exc:
        raise HTTPException(status_code=502, detail="GitHub read request failed") from exc
    if pr_data.get("head", {}).get("sha") != run.commit_sha:
        raise HTTPException(status_code=409, detail="GitHub pull request head does not match the task run commit")
    if run.branch_name and pr_data.get("head", {}).get("ref") != run.branch_name:
        raise HTTPException(status_code=409, detail="GitHub pull request branch does not match the task run branch")
    if pr_data.get("base", {}).get("ref") != "main":
        raise HTTPException(status_code=409, detail="Factory pull requests must target main")
    latest_by_reviewer = {}
    for review in reviews if isinstance(reviews, list) else []:
        login = review.get("user", {}).get("login")
        if login:
            latest_by_reviewer[login] = review.get("state", "").upper()
    states = set(latest_by_reviewer.values())
    if "CHANGES_REQUESTED" in states:
        review_state = "changes_requested"
    elif "APPROVED" in states:
        review_state = "approved"
    else:
        review_state = "pending"
    run.github_pr_state = "merged" if pr_data.get("merged") else pr_data.get("state", "unknown")
    run.github_review_state = review_state
    run.github_is_draft = bool(pr_data.get("draft"))
    run.github_synced_at = now_utc()
    add_event(
        session, task.id, "factory-github-read", "task.github_pr_synced",
        task.status, task.status,
        {"run_id": run.id, "pr_state": run.github_pr_state, "review_state": review_state, "draft": run.github_is_draft},
    )
    session.commit()
    session.refresh(run)
    return serialize_run(run)


@app.get("/api/v1/tasks/{task_id}/runs", dependencies=[Depends(require_api_key)])
def list_task_runs(task_id: UUID, session: Session = Depends(db_session)):
    if not session.get(Task, str(task_id)):
        raise HTTPException(status_code=404, detail="Task not found")
    runs = session.scalars(select(TaskRun).where(TaskRun.task_id == str(task_id)).order_by(TaskRun.attempt.asc()))
    return [serialize_run(run) for run in runs]


@app.get("/api/v1/tasks/{task_id}/events", dependencies=[Depends(require_api_key)])
def list_task_events(task_id: UUID, session: Session = Depends(db_session)):
    if not session.get(Task, str(task_id)):
        raise HTTPException(status_code=404, detail="Task not found")
    events = session.scalars(select(AuditEvent).where(AuditEvent.task_id == str(task_id)).order_by(AuditEvent.created_at.asc()))
    return [{
        "id": event.id, "actor": event.actor, "event_type": event.event_type,
        "from_status": event.from_status, "to_status": event.to_status,
        "details": event.details, "created_at": event.created_at,
    } for event in events]


@app.get("/api/v1/policies", dependencies=[Depends(require_api_key)])
def policies():
    return {
        "production_deploy_requires_human_approval": True,
        "human_approval_required_to_mark_done": True,
        "independent_reviewer_required": True,
        "local_tests_run_on_worker": True,
        "github_actions_auto_triggered": False,
        "factory_github_read_integration": bool(settings.factory_github_token),
        "merge_requires_local_validation_and_independent_review": True,
        "github_actions_required": False,
        "agents_may_not_self_approve": True,
        "workspace_isolation_enforced": False,
        "workspace_isolation_mode": "agent-requested-worktree-not-os-enforced",
        "recommended_max_parallel_tasks": 1,
        "max_task_attempts": settings.max_task_attempts,
        "repository_allowlist": sorted(ALLOWED_REPOSITORIES),
        "model_strategy": "cost",
        "provider_selection": "fixed-per-task",
    }
