"""Add read-only GitHub pull request synchronization fields.

Revision ID: 0003_github_pr_sync
Revises: 0002_local_validation_delivery
"""

from alembic import op
import sqlalchemy as sa


revision = "0003_github_pr_sync"
down_revision = "0002_local_validation_delivery"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column("task_runs", sa.Column("github_pr_state", sa.String(length=20), nullable=True))
    op.add_column("task_runs", sa.Column("github_review_state", sa.String(length=30), nullable=True))
    op.add_column("task_runs", sa.Column("github_is_draft", sa.Boolean(), nullable=True))
    op.add_column("task_runs", sa.Column("github_synced_at", sa.DateTime(timezone=True), nullable=True))


def downgrade() -> None:
    op.drop_column("task_runs", "github_synced_at")
    op.drop_column("task_runs", "github_is_draft")
    op.drop_column("task_runs", "github_review_state")
    op.drop_column("task_runs", "github_pr_state")
