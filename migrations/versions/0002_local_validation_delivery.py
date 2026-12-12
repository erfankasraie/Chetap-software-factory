"""Add local validation evidence and GitHub delivery references to task runs.

Revision ID: 0002_local_validation_delivery
Revises: 0001_initial
"""

from alembic import op
import sqlalchemy as sa


revision = "0002_local_validation_delivery"
down_revision = "0001_initial"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column("task_runs", sa.Column("local_validation_status", sa.String(length=20), nullable=False, server_default="not_run"))
    op.add_column("task_runs", sa.Column("local_validation_report", sa.JSON(), nullable=False, server_default=sa.text("'{}'")))
    op.add_column("task_runs", sa.Column("branch_name", sa.String(length=200), nullable=True))
    op.add_column("task_runs", sa.Column("commit_sha", sa.String(length=64), nullable=True))
    op.add_column("task_runs", sa.Column("pull_request_url", sa.String(length=500), nullable=True))


def downgrade() -> None:
    op.drop_column("task_runs", "pull_request_url")
    op.drop_column("task_runs", "commit_sha")
    op.drop_column("task_runs", "branch_name")
    op.drop_column("task_runs", "local_validation_report")
    op.drop_column("task_runs", "local_validation_status")
