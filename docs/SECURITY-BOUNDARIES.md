# Security Boundaries

## Identity and authorization
- Deny by default.
- Enforce RBAC in the API, not only in the UI.
- Require step-up approval for production promotion, rollback, credential rotation, and destructive maintenance.
- Scope every job and token to repository, commit, host, operation, and expiry.
- Re-check authorization at execution time; queued approval is not perpetual authority.

## Operator authentication
- Initial Owner creation is gated by a high-entropy `OPS_BOOTSTRAP_TOKEN` configured out-of-band.
- Bootstrap is single-use and protected by a PostgreSQL transaction lock and empty-user check.
- Store password hashes with Argon2id; never persist plaintext passwords.
- Session credentials are random opaque Bearer tokens; persist only SHA-256 digests.
- Sessions expire after 12 hours and can be revoked immediately.
- Persist login-attempt counters by a SHA-256 digest of the normalized email identifier; allow at most five unsuccessful attempts in a 15-minute window beginning with the first attempt, then reject further attempts until the window expires. A successful login clears the counter.
- Use the same credential error for unknown users and incorrect passwords; perform password-hashing work for unknown users to reduce account-enumeration timing signals.
- Do not trust client-supplied forwarding headers for IP-based throttling until trusted proxy boundaries are explicitly configured.
- Require an authenticated session for inventory and system data.
- Enforce role checks in the API for Agent enrollment-token issuance.
- Keep bootstrap secrets and session tokens out of logs, source control, and browser local storage.

## GitHub App integration

- Use a dedicated GitHub App installed only on repositories explicitly selected for Chetap Ops.
- Request Repository Metadata: Read-only only for the initial inventory milestone; no contents, pull-request, checks, Actions, administration, webhook, deployment, or write permissions.
- Keep the RSA private key in a host-side file, outside source control and outside environment-variable contents. Mount it read-only into the API container and restrict it to the API service account.
- Reject partial configuration, symlink key paths, and group/other-readable private-key files. Clear the in-memory PEM buffer when its owning configuration is dropped.
- Create short-lived App JWTs and installation tokens only in API memory. Never persist or log either credential, and never forward them to the Console.
- Call the fixed GitHub API origin over TLS with redirects disabled, bounded timeouts, bounded pagination, and a maximum inventory size.
- Do not reconcile the PostgreSQL inventory until the complete provider response has been validated. A provider failure or incomplete response must preserve the previous inventory.
- Mark repositories removed from the installation as unavailable; do not delete historical repository records or related operational evidence.
- Limit sync to Owner, Admin, and Operator. Keep inventory reads authenticated and audit every sync attempt.
- This integration reads metadata only. It cannot clone repositories, fetch source, open PRs, write Checks, invoke Actions, trigger builds, or modify GitHub settings.

## Host Agent identity
- Enrollment tokens are high-entropy, short-lived (15 minutes), single-use credentials stored only as SHA-256 digests.
- Bind each enrollment token to one expected host inventory name.
- Agent private keys are generated and retained on the host; only the Ed25519 public key is registered.
- Store the private key as a raw 32-byte seed with exact mode `0600`; create the state directory with exact mode `0700` and reject existing directories with any other permission bits.
- Reject symlinks (including dangling symlinks) for the Agent key, state, and lock paths; open the process lock without truncating it.
- Zeroize temporary private-key seed buffers and the in-process enrollment-token string after use; never include enrollment tokens in command-line arguments or logs.
- Use an exclusive per-state-directory process lock so two Agent processes cannot race persistent heartbeat sequence numbers.
- Require HTTPS for remote API URLs, allow plain HTTP only for localhost/loopback development, and disable HTTP redirects for enrollment and heartbeat requests.
- Sign a domain-separated heartbeat message that includes the Agent UUID and exact raw request body with Ed25519.
- Require a strictly increasing persistent sequence number to reject replayed or reordered heartbeats.
- Apply a small request-body limit and do not offer shell, Docker, or arbitrary command endpoints.
- Heartbeat telemetry is data, not executable instructions; treat it as untrusted input.

## Component catalog and future CI plans

- Treat component manifests as reviewed, versioned policy inputs. Validate schema, repository identity, path patterns, dependency references, dependency cycles, command count, timeout bounds and executable allow-lists before persistence.
- Component impact is read-only. Unknown changed paths or broad migration fallbacks must expand to Full validation rather than under-selecting coverage.
- Require the persisted catalog version and digest to match the current built-in manifest before returning an impact plan.
- Build/test command arrays are declarative metadata only. The current API and Console must never execute these arrays or create a Job from an Impact request.
- Keep printer/scanner acceptance as an explicit operator-confirmed Manual Gate; never replay an uncertain physical print/scan attempt.
- Before a Runner consumes manifest commands, require per-job isolated workspaces, commit-pinned checkouts, trust classification for fork PRs, strict tool/command allow-lists, no production secrets, network egress controls, CPU/memory/disk/PID/runtime/concurrency limits, cancellation and audit.
- Static image tags in the initial manifest are descriptive placeholders; a future isolated runner must generate per-job artifact names/digests before any image build is enabled.

## PR and preview isolation
- Treat fork PRs and arbitrary PR code as untrusted.
- Never inject production secrets, production database credentials, or host credentials into PR runners.
- Do not share writable host paths or the Docker socket with untrusted workloads.
- Apply CPU, memory, disk, PID, runtime, and concurrency quotas.
- Restrict egress to an explicit allow-list where possible.
- Put Cloudflare Access in front of preview routes before marking them ready.
- Cleanup revokes routes and credentials as well as deleting containers.

## Host Agent
- Outbound authenticated connection only.
- Signed, expiring job envelope and strict operation allow-list.
- Host identity and audience binding.
- No browser-accessible shell, terminal, Docker socket, or arbitrary command endpoint.
- Redact secrets from logs and telemetry.
- Verify integrity of Agent update packages.

## Production safety
- Preview and production use separate networks, credentials, storage, and data.
- Require preflight and human approval for high-impact releases.
- Keep immutable artifact digests and a known rollback target.
- Database changes use expand/contract patterns and tested recovery.
- Maintenance drains workloads and verifies capacity before execution.

## Audit
Every privileged event records actor/service identity, operation and target, authorization scope and approval reference, preconditions and policy decision, job and correlation IDs, timestamps and result, and redacted diagnostic evidence.

- Audit reads are authenticated and limited to Owner, Admin, and Operator roles. The read API returns a fixed allow-list of event fields and does not expose arbitrary metadata or internal actor IDs.
- Audit records should be append-only from application workflows and exported to protected retention where available.


## Durable validation requests

- Only Owner, Admin, Operator, and Developer may create validation requests. Developers see only their own jobs; Owner, Admin, and Operator may inspect the full queue.
- Every request is pinned to a full commit object ID, repository record, synchronized manifest version/digest, and bounded changed-path impact plan.
- Require a caller-supplied Idempotency-Key; persist a request fingerprint so reuse for a different request or account returns a conflict.
- Persist only component keys, changed paths, manual gates, profile, and manifest identity. Never return command arrays or argv to the Console.
- Request creation and Audit insertion are transactional. Cancellation/retry are row-locked state transitions with an Audit event.
- Cancellation of queued work is immediate. Cancellation of running work is recorded as a request and must be honored by a future authenticated worker.
- Retry is restricted to Owner/Admin/Operator, requires a terminal failed/expired attempt, and is bounded by the job's max_attempts.
- Runner-only claim, lease-renewal and completion endpoints now exist behind independent Ed25519 identities and one-active-attempt constraints. There is still no command-execution endpoint or Runner process; Claim returns metadata only and rejects all normal Jobs until explicit Provider verification and execution approval are available.
- A syntactically valid SHA is pinned but is not provider-verified with the current Metadata-only GitHub permission. Runner identity authorization is implemented, but no Runner process or isolation policy is present; do not enable execution until Provider commit verification and isolated Runner provisioning are reviewed.


## Authenticated Runner identity and leases

- A Runner is a distinct workload identity; it is not the Host Agent and must use an independent Ed25519 keypair.
- Enrollment is issued only by Owner/Admin/Operator for a specific host with a fresh active Host Agent heartbeat. The enrollment token is bound to the Runner name, allowed Quick/Full profiles, and a maximum concurrency of 1–4; it expires after 15 minutes and is stored only as a SHA-256 digest.
- Runner requests use `x-ops-runner-id`, `x-ops-runner-sequence`, and `x-ops-runner-signature`. The signature is domain-separated and covers the Runner UUID, decimal sequence, and exact raw request body. The sequence must strictly increase in PostgreSQL.
- Runner private keys remain on the Runner host. Ops stores only the public key. Revocation is immediate for new signed requests.
- Claims use a PostgreSQL transaction, `FOR UPDATE SKIP LOCKED`, an active-attempt uniqueness constraint, and a per-Runner concurrency cap. Each attempt gets a random 90-second lease token; only its SHA-256 digest is persisted.
- A `draining` heartbeat immediately suppresses further claims even if the Runner still owns active attempts. Active/busy display is derived from unexpired leases; the lease reaper does not update other Runner rows while holding attempt/job locks, avoiding a cross-Runner lock-order cycle.
- Lease renewal and completion require a valid Runner signature, active Runner identity, matching attempt ownership, unexpired lease, and the plaintext lease token. Result fields are bounded and allow-listed.
- Expired leases are closed and jobs are either requeued with backoff or made terminal according to retry limits and cancellation state. Runner revocation closes its active attempts and recovers affected Jobs.
- A normal validation request is created with `execution_enabled=false` and `provider_commit_verification=pending`. The claim query rejects it. Only an independently reviewed policy/provider-verification path may change those gates; no current public API exposes that transition.
- Claim responses contain only commit/manifest/path/component metadata and a lease. They do not contain commands, executable arrays, shell snippets, or Docker instructions.
- The API protocol is not a Runner executable. No Runner process is provisioned by this milestone, and no job command is executed. Keep CI execution, shell, Docker, host mutation, and privileged operations disabled until isolated Runner provisioning and a separate execution policy review are complete.
