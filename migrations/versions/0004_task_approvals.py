"""Add explicit human approvals bound to a reviewed commit.

Revision ID: 0004_task_approvals
Revises: 0003_github_pr_sync
"""

from alembic import op
import sqlalchemy as sa


revision = "0004_task_approvals"
down_revision = "0003_github_pr_sync"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.create_table(
        "task_approvals",
        sa.Column("id", sa.String(length=36), primary_key=True),
        sa.Column("task_id", sa.String(length=36), sa.ForeignKey("tasks.id"), nullable=False),
        sa.Column("approver", sa.String(length=120), nullable=False),
        sa.Column("decision", sa.String(length=20), nullable=False),
        sa.Column("commit_sha", sa.String(length=64), nullable=False),
        sa.Column("note", sa.Text(), nullable=False),
        sa.Column("created_at", sa.DateTime(timezone=True), nullable=False),
    )
    op.create_index("ix_task_approvals_task_id", "task_approvals", ["task_id"])


def downgrade() -> None:
    op.drop_index("ix_task_approvals_task_id", table_name="task_approvals")
    op.drop_table("task_approvals")
