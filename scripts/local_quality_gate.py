from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SECRET_PATTERNS = [
    re.compile(r'(?i)(bearer\\s+)[A-Za-z0-9._~+/-]+=*'),
    re.compile(r'(?i)(github_pat_|gh[pousr]_)\\S+'),
    re.compile(r'(?i)(token|secret|password)(\\s*[=:]\\s*)\\S+'),
]

def redact(value: str) -> str:
    for pattern in SECRET_PATTERNS:
        value = pattern.sub(lambda match: (match.group(1) if match.lastindex else '') + '[REDACTED]', value)
    return value[-2000:]

def run_check(name: str, command: list[str], env: dict[str, str], timeout: int = 900) -> dict:
    started = time.monotonic()
    try:
        result = subprocess.run(command, cwd=ROOT, env=env, text=True, capture_output=True, timeout=timeout, check=False)
        output = (result.stdout or '') + (result.stderr or '')
        code = result.returncode
    except subprocess.TimeoutExpired as exc:
        output = (exc.stdout or '') + (exc.stderr or '')
        if isinstance(output, bytes): output = output.decode('utf-8', errors='replace')
        output = f'Timed out after {timeout}s. {output}'
        code = 124
    return {'name': name, 'command': ' '.join(command), 'exit_code': code, 'duration_seconds': round(time.monotonic() - started, 3), 'output_tail': redact(output)}

def main() -> int:
    parser = argparse.ArgumentParser(description='Run local Factory checks; this script never contacts GitHub.')
    parser.add_argument('--postgres-url', default=os.getenv('FACTORY_TEST_POSTGRES_URL'))
    parser.add_argument('--docker', action='store_true', help='Also validate Compose and build the image locally')
    args = parser.parse_args()
    env = os.environ.copy()
    checks = []
    with tempfile.TemporaryDirectory(prefix='chetap-factory-quality-') as temp_dir:
        env['DATABASE_URL'] = f"sqlite:///{Path(temp_dir) / 'factory-test.db'}"
        env['ENVIRONMENT'] = 'production'
        checks.append(run_check('ruff', ['ruff', 'check', '.'], env))
        checks.append(run_check('sqlite-migration', ['alembic', 'upgrade', 'head'], env))
        env['ENVIRONMENT'] = 'development'
        checks.append(run_check('sqlite-pytest', ['pytest'], env))
        if args.postgres_url:
            pg_env = env.copy()
            pg_env['DATABASE_URL'] = args.postgres_url
            pg_env['ENVIRONMENT'] = 'production'
            checks.append(run_check('postgres-migration', ['alembic', 'upgrade', 'head'], pg_env))
            pg_env['ENVIRONMENT'] = 'development'
            checks.append(run_check('postgres-pytest', ['pytest'], pg_env))
    if args.docker:
        if not shutil.which('docker'):
            checks.append({'name': 'docker', 'command': 'docker', 'exit_code': 127, 'duration_seconds': 0, 'output_tail': 'Docker CLI is not installed.'})
        else:
            docker_env = env.copy()
            docker_env['POSTGRES_PASSWORD'] = 'local-quality-only-password'
            docker_env['FACTORY_API_KEY'] = 'local-quality-only-api-key'
            checks.append(run_check('compose-config', ['docker', 'compose', 'config', '--quiet'], docker_env))
            checks.append(run_check('docker-build', ['docker', 'build', '--tag', 'chetap-factory-local-quality:check', '.'], docker_env, 1800))
    passed = all(check['exit_code'] == 0 for check in checks)
    report = {'status': 'passed' if passed else 'failed', 'execution': 'local-only', 'github_actions_triggered': False, 'checks': checks}
    output_dir = ROOT / '.factory-local'
    output_dir.mkdir(mode=0o700, exist_ok=True)
    os.chmod(output_dir, 0o700)
    report_path = output_dir / 'quality-report.json'
    report_path.write_text(json.dumps(report, indent=2), encoding='utf-8')
    os.chmod(report_path, 0o600)
    print(json.dumps({key: value for key, value in report.items() if key != 'checks'}, indent=2))
    for check in checks:
        print(f"{'PASS' if check['exit_code'] == 0 else 'FAIL'} {check['name']} ({check['duration_seconds']}s)")
    print(f'Local report: {report_path}')
    return 0 if passed else 1

if __name__ == '__main__':
    sys.exit(main())