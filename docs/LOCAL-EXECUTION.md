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

## Local Web Console API

The Integrations Console also lists registered local projects and their Manifest components. It requests a server-side plan through `POST /api/v1/execution/plans`; the plan is held only in memory and expires after five minutes. The browser receives the exact executable, argument vector, working directory, timeout, and Manifest digest, but cannot submit a caller-crafted command plan.

The execution button is disabled until the user checks the explicit approval control. The API then consumes the plan once, confirms the project registration and Manifest digest have not changed, and executes it on a blocking worker. Only one native run is admitted at a time. A changed Manifest, deleted/re-registered project, expired plan, or replayed plan is rejected. The response includes bounded stdout/stderr (32 KiB per stream per step); output is returned after a step finishes rather than streamed live.

The local API creates a fresh session secret every time it starts. The Console obtains it via a no-store bootstrap endpoint from an exact allowlisted browser Origin, keeps it in JavaScript memory, and sends it in `x-chetap-session`. The service compares it in constant time; restart invalidates prior sessions. Health and the one-time PKCE-protected Cloudflare callback are the only unauthenticated routes. Keep the listener on IPv4 loopback; do not expose it through a LAN or reverse proxy.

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

The initial API/Console flow returns bounded output after execution, but does not yet stream logs live or persist run history. The executor also does not yet cache artifacts, perform component impact planning, create previews, or deploy releases. Those remain separate milestones.
