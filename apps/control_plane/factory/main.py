from __future__ import annotations

from datetime import datetime, timezone
from enum import StrEnum
from typing import Annotated
from uuid import UUID, uuid4

from fastapi import Depends, FastAPI, Header, HTTPException, status
from pydantic import BaseModel, Field
from pydantic_settings import BaseSettings, SettingsConfigDict
from sqlalchemy import DateTime, String, Text, create_engine, select
from sqlalchemy.orm import DeclarativeBase, Mapped, Session, mapped_column, sessionmaker


class Settings(BaseSettings):
    model_config = SettingsConfigDict(env_file=".env", extra="ignore")
    database_url: str = "sqlite:///./factory.db"
    factory_api_key: str = "dev-only-change-me"
    environment: str = "development"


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


Base.metadata.create_all(engine)
app = FastAPI(title="Chetap Software Factory", version="0.1.0")


def db_session():
    with SessionLocal() as session:
        yield session


def require_api_key(authorization: Annotated[str | None, Header()] = None) -> None:
    if settings.environment != "development":
        expected = f"Bearer {settings.factory_api_key}"
        if authorization != expected or settings.factory_api_key == "dev-only-change-me":
            raise HTTPException(status_code=401, detail="Invalid or unconfigured factory API key")


class TaskCreate(BaseModel):
    title: str = Field(min_length=4, max_length=200)
    description: str = Field(default="", max_length=20_000)
    repository: str = Field(pattern=r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
    task_type: str = Field(default="feature", pattern=r"^(feature|bug|chore|security|docs)$")
    requested_by: str = Field(default="api", max_length=100)


class TaskTransition(BaseModel):
    status: TaskStatus
    reason: str = Field(default="", max_length=2_000)


def serialize(task: Task) -> dict:
    return {
        "id": task.id, "title": task.title, "description": task.description,
        "repository": task.repository, "task_type": task.task_type, "status": task.status,
        "requested_by": task.requested_by, "created_at": task.created_at,
        "updated_at": task.updated_at,
    }


@app.get("/health")
def health():
    return {"status": "ok", "service": "factory-control-plane", "version": app.version}


@app.post("/api/v1/tasks", status_code=status.HTTP_201_CREATED, dependencies=[Depends(require_api_key)])
def create_task(payload: TaskCreate, session: Session = Depends(db_session)):
    task = Task(
        id=str(uuid4()), title=payload.title, description=payload.description,
        repository=payload.repository, task_type=payload.task_type, requested_by=payload.requested_by,
    )
    session.add(task)
    session.commit()
    session.refresh(task)
    return serialize(task)


@app.get("/api/v1/tasks", dependencies=[Depends(require_api_key)])
def list_tasks(task_status: TaskStatus | None = None, limit: int = 50, session: Session = Depends(db_session)):
    query = select(Task).order_by(Task.created_at.desc()).limit(min(max(limit, 1), 200))
    if task_status:
        query = query.where(Task.status == task_status.value)
    return [serialize(task) for task in session.scalars(query)]


@app.get("/api/v1/tasks/{task_id}", dependencies=[Depends(require_api_key)])
def get_task(task_id: UUID, session: Session = Depends(db_session)):
    task = session.get(Task, str(task_id))
    if not task:
        raise HTTPException(status_code=404, detail="Task not found")
    return serialize(task)


@app.post("/api/v1/tasks/{task_id}/transitions", dependencies=[Depends(require_api_key)])
def transition_task(task_id: UUID, payload: TaskTransition, session: Session = Depends(db_session)):
    task = session.get(Task, str(task_id))
    if not task:
        raise HTTPException(status_code=404, detail="Task not found")
    current = TaskStatus(task.status)
    if payload.status not in TRANSITIONS[current]:
        raise HTTPException(status_code=409, detail=f"Transition {current.value} -> {payload.status.value} is not allowed")
    task.status = payload.status.value
    task.updated_at = datetime.now(timezone.utc)
    session.commit()
    session.refresh(task)
    return {**serialize(task), "transition_reason": payload.reason}


@app.get("/api/v1/policies")
def policies():
    return {
        "production_deploy_requires_human_approval": True,
        "merge_requires_ci_success": True,
        "agents_may_not_self_approve": True,
        "task_execution_requires_isolated_workspace": True,
        "max_parallel_tasks_default": 2,
        "model_strategy": "cost",
        "provider_selection": "fixed-per-task",
    }
