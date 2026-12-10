# Local-first quality gate

## Policy

- Run task-specific tests on the worker's local task workspace before any push or PR.
- Inspect the target repository's instructions and CI definitions to discover its canonical test, lint, type-check, security and build commands.
- Capture each command, exit code, duration and a short redacted output tail. Fix failures and rerun.
- Do not trigger GitHub Actions, upload local test logs/artifacts, or use remote CI as the pre-push gate.
- The Factory stores a concise report in its own database. GitHub Actions is manual-only as an explicit human-requested fallback.
- The report is agent-attested, not cryptographic proof. Independent reviewer verification and per-task OS/container isolation remain separate hardening controls.

## Chetap Print repositories

For the server and client repositories, first inspect AGENTS.md, CONTRIBUTING.md, README, Makefile/task runner, package manifests and existing workflow files. Run the repository's own canonical checks locally. Do not guess commands from the language alone. Report skipped checks with a reason; never mark skipped checks as passed. Only after every required check passes may the agent commit and open a draft PR.

## Testing the Factory repository

Install development dependencies and run:

    pip install -e ".[dev]"
    python scripts/local_quality_gate.py

Add --docker to validate Compose and build the API image locally. Set FACTORY_TEST_POSTGRES_URL to include PostgreSQL. The runner uses a temporary SQLite database, never invokes GitHub, redacts common secret patterns and writes a private report to .factory-local/quality-report.json with mode 0600. The report directory is git-ignored.
