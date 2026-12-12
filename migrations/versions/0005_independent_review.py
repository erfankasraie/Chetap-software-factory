"""Add independent reviewer report fields to task runs.

Revision ID: 0005_independent_review
Revises: 0004_task_approvals
"""

from alembic import op
import sqlalchemy as sa


revision = "0005_independent_review"
down_revision = "0004_task_approvals"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column("task_runs", sa.Column("reviewer_status", sa.String(length=24), nullable=False, server_default="pending"))
    op.add_column("task_runs", sa.Column("reviewer_report", sa.JSON(), nullable=False, server_default=sa.text("'{}'")))
    op.add_column("task_runs", sa.Column("reviewer_target", sa.String(length=120), nullable=True))


def downgrade() -> None:
    op.drop_column("task_runs", "reviewer_target")
    op.drop_column("task_runs", "reviewer_report")
    op.drop_column("task_runs", "reviewer_status")
