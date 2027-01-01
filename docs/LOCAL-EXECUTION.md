# Local native execution

## Scope

The first local executor consumes the repository-owned `.chetap/factory.yaml` Manifest through the safe parser and semantic validator. It validates declared workspace roots and working directories against the canonical project directory before creating a command plan. It does not contact GitHub, Cloudflare, Docker, or a hosted runner.

The CLI is dry-run by default:

```sh
cargo run -p chetap-factory-cli -- run <project-id> --component api --profile quick
```

The plan reports the component, profile, Manifest digest, executable, argument vector, working directory, and timeout. No process starts unless the user explicitly adds `--execute`:

```sh
cargo run -p chetap-factory-cli -- run <project-id> --component api --profile quick --execute
```

The project ID comes from `chetap-factory project list`. Available profiles are `build`, `quick`, `full`, `lint`, and `integration`.

## Typed tool mapping

| Manifest tool | Native command | Status |
|---|---|---|
| `rust.cargo` | `cargo <check|test|clippy|build> ...` | Supported |
| `node.npm_script` | `npm run`, `pnpm run`, or `yarn run` | Supported on Unix; Windows shims are blocked pending a safe native launcher |
| `python.pytest` | `python[3] -m pytest ...` | Supported |
| `python.ruff` | `python[3] -m ruff check ...` | Supported |
| `container.build` | — | Unavailable until an optional container backend is implemented |

The Manifest validator checks typed inputs first. The executor constructs an argument vector and invokes the executable directly; it never concatenates Manifest values into a shell command. Unsupported tools and unverified platform launchers fail closed. Windows Node package-manager shims are intentionally disabled until a safe launcher can avoid shell interpretation.

Python path patterns are expanded inside the canonical workspace. Resolved paths are checked again to prevent symlink escapes. The scanner skips common generated/cache directories such as `.git`, `node_modules`, `target`, `.next`, and Python virtual environments. It stops when the configured workspace-entry or matched-path bound is exceeded.

## Process and environment policy

- A missing per-step timeout uses a local default of 900 seconds. The executor caps individual steps at 21,600 seconds.
- Stdout and stderr are drained concurrently and captured up to 512 KiB each. The process continues to be drained after the cap and the report identifies truncated streams.
- Processes are started in process groups. A timed-out step is terminated as a group; the executor also attempts to stop remaining descendants when the command leader exits.
- Standard input is closed. No arbitrary environment map can be supplied through the Manifest.
- The child receives a small host-environment allowlist needed to locate local toolchains and caches. Provider tokens, SSH agent sockets, and unrelated secret environment values are not copied into that allowlist.

## Trust boundary

Native execution runs with the current user's operating-system permissions. It is **not a sandbox**: repository build scripts, npm/pnpm/yarn scripts, Python tests, and Cargo build scripts can read or modify files available to the user, start network connections, and invoke other local programs. Process-group teardown and path validation do not change that fact.

Only run profiles from repositories and commits the local user trusts. Do not execute untrusted pull requests or downloaded repositories until a separate isolation tier (for example, a constrained rootless container/VM backend with explicit network, filesystem, CPU, memory, and process limits) is implemented and reviewed.

The executor does not yet persist run history, stream logs into the Web Console, cache artifacts, perform component impact planning, create previews, or deploy releases. Those remain separate milestones.
