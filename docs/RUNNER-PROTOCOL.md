# Chetap Ops — Runner Protocol

## Scope and status

The Runner API is the authenticated control-plane protocol for a future, separately provisioned Job Runner. It is not the Host Agent. The Host Agent remains telemetry-only and does not poll or execute Jobs.

The API currently supports Runner enrollment, signed heartbeats, atomic Job claim, short lease renewal, bounded completion reporting, lease-expiry recovery, inventory and revocation. There is **no Runner executable/service in this milestone** and no command execution is enabled.

A normal Job request is persisted with:

- `execution_enabled = false`
- `provider_commit_verification = pending`

The Claim query rejects Jobs unless both gates are explicitly satisfied, the Runner allows the requested profile, and the Job has no manual gates. No public API in this milestone changes those gates. A smoke test may set them only on an isolated, temporary fixture in its disposable database.

## Runner enrollment

1. An Owner, Admin or Operator chooses an online Host with an active Host Agent heartbeat newer than five minutes.
2. The operator issues `POST /api/v1/runners/enrollment-tokens` with `host_id`, a safe Runner name, allowed profiles (`quick`, `full`) and concurrency from 1 to 4.
3. The API returns a 15-minute, single-use enrollment token. Only its SHA-256 digest is stored; the plaintext is never persisted.
4. The future Runner generates its own Ed25519 keypair locally and calls `POST /api/v1/runners/enroll` with the token and Base64 public key.
5. The API consumes the token and stores the public key. The private key stays on the Runner host.

A Runner name is unique per Host and is not recycled after revocation. The Host Agent key and Runner key must never be shared.

## Signed requests and replay protection

The following headers are required on Runner heartbeat, claim, lease-renewal and completion requests:

- `x-ops-runner-id`: Runner UUID.
- `x-ops-runner-sequence`: positive decimal integer, strictly greater than the last accepted sequence.
- `x-ops-runner-signature`: Base64 Ed25519 signature.

The signature input is the exact byte sequence:

```text
chetap-ops-runner-request-v1\n
{runner UUID}\n
{sequence in decimal}\n
{exact raw HTTP request body bytes}
```

There is no JSON canonicalization: the signed body must be the exact raw bytes sent over HTTP. A changed body, sequence, Runner ID, revoked identity or replay is rejected. Sequence advancement is committed in the same transaction as the requested state transition.

Remote API communication must use HTTPS. Do not put private keys or lease tokens in logs, URLs or command-line arguments.

## Heartbeat

`POST /api/v1/runners/heartbeat`

Signed body:

```json
{"state":"ready"}
```

Allowed states are `ready`, `busy` and `draining`. Heartbeats update the Runner sequence and last-seen timestamp. A `draining` heartbeat stops new claims even while attempts are active; a later explicit `ready` heartbeat resumes claiming after active leases are accounted for.

## Claim and lease

`POST /api/v1/runners/claim`

Signed body:

```json
{}
```

The API:

1. Advances the signed sequence in a transaction.
2. Reaps expired Runner leases.
3. Checks Runner state and its active-attempt count against `max_parallel_jobs`.
4. Selects one eligible queued Job using PostgreSQL `FOR UPDATE SKIP LOCKED`.
5. Creates one running attempt with a random 90-second lease; only the lease token digest is persisted.
6. Returns the Job ID, immutable commit SHA, profile, attempt ID, manifest identity and component/path validation plan.

The response **does not include commands, argv, shell snippets, Docker instructions or executable payloads**. A normal Job remains unclaimable while Provider verification is pending or execution is disabled.

## Lease renewal

`POST /api/v1/runners/lease/renew`

Signed body:

```json
{"attempt_id":"<attempt UUID>","lease_token":"<64 hexadecimal characters>"}
```

Renewal is accepted only for the active attempt owned by that Runner, with the matching lease-token digest and an unexpired lease. The response includes the new expiry and whether the Job has a cancellation request.

## Completion

`POST /api/v1/runners/complete`

Signed body example:

```json
{
  "attempt_id":"<attempt UUID>",
  "lease_token":"<64 hexadecimal characters>",
  "outcome":"succeeded",
  "exit_code":0,
  "summary":"bounded result summary"
}
```

Allowed outcomes are `succeeded`, `failed` and `cancelled`. Successful reports require exit code 0. Failed reports require a non-zero exit code and a bounded lowercase `failure_code`. Summary text is limited to 500 characters and control characters are rejected. The API stores bounded evidence and clears the lease token hash.

A cancellation request recorded while a Job is running forces its final attempt outcome to `cancelled`, regardless of a later success claim. Failed attempts are retried with backoff only while the attempt limit remains.

## Expiry and revocation

A Runner claim poll triggers the lease reaper. It marks expired attempts, clears their lease material, records Audit, and either requeues the Job with backoff or marks it terminal when cancellation/attempt limits require that.

Revoking a Runner immediately rejects new signed requests. Any active attempts owned by that Runner are closed as `runner_revoked`; the affected Jobs are cancelled, requeued or expired according to their cancellation flag and attempt budget. A revoked key cannot be re-enrolled under the same Host/Runner name.

## API and execution boundary

| Endpoint | Purpose |
|---|---|
| `GET /api/v1/runners` | Operator-only Runner inventory |
| `POST /api/v1/runners/enrollment-tokens` | Issue a host-bound enrollment token |
| `POST /api/v1/runners/enroll` | Consume token and register Ed25519 public key |
| `POST /api/v1/runners/{runner_id}/revoke` | Revoke identity and recover active attempts |
| `POST /api/v1/runners/heartbeat` | Signed Runner liveness/state |
| `POST /api/v1/runners/claim` | Atomically claim one eligible Job |
| `POST /api/v1/runners/lease/renew` | Renew an owned, live lease |
| `POST /api/v1/runners/complete` | Report bounded attempt result |

This API is a protocol foundation, not permission to run arbitrary code. The Runner process has not been implemented or provisioned. Keep Docker socket, shell execution, privileged host access and all production mutation disabled until there is a separately reviewed isolated Runner image, resource/network quota enforcement, source checkout safety, commit verification and execution policy.
