# Repository Manifest discovery and approved Component Catalog

## Purpose

Each connected GitHub repository may own its development configuration at:

~~~text
<repository-root>/
└── .chetap/
    └── factory.yaml
~~~

The repository declares logical components, source triggers, dependencies, typed build/test profile requests and software contracts. Chetap Ops owns trust, validation, authorization, runner isolation, resource budgets, approvals and all production deployment permissions.

## Exact-commit discovery

Discovery is not allowed to combine a branch lookup with an unpinned contents lookup:

1. Read the repository identity and default-branch hint from the GitHub inventory.
2. Resolve that branch to its current full commit SHA.
3. Request .chetap/factory.yaml with that immutable SHA in the GitHub Contents API ref parameter.
4. Record the resolved commit SHA and Git blob SHA.
5. Parse and validate the Manifest with chetap-factory-manifest.
6. Compute the canonical sha256: RFC 8785 digest and store the normalized typed Manifest.

The blob SHA identifies the exact Git object, while the canonical digest identifies semantic Manifest content. Both are retained because they answer different questions.

The discovery endpoint reads exactly one known file path. It does not clone a repository, enumerate arbitrary source files or execute any manifest-defined tool.

## Snapshot history

Every repository's observations are stored in ops_repository_manifest_snapshots. A snapshot is immutable for a repository, commit and validator version. Repeated discovery reuses the same snapshot rather than rewriting historical data. A future validator version may produce a separate observation of the same commit.

Discovery outcomes are:

- valid: parsing and semantic validation succeeded; blob SHA and canonical digest are available.
- invalid: the file exists but parsing or semantic validation failed; structured errors are stored.
- missing: the exact commit does not contain the canonical file path.
- provider_error: GitHub did not provide a trustworthy observation; no Manifest snapshot is created.

ops_repository_manifest_state holds separate latest and approved snapshot pointers. An invalid, missing or provider-error observation does not erase the last approved snapshot or its component rows.

## Approval semantics

The first valid Manifest is pending. A valid Manifest whose canonical digest differs from the approved baseline is also pending.

When a newer commit has the same canonical digest as the approved baseline, the approval is inherited: the new immutable snapshot is advanced as the approved pointer and the already-approved component rows are copied to that snapshot. The original human approval timestamp and actor remain unchanged. This avoids repeated approvals for comment, whitespace or key-order-only changes that do not alter normalized Manifest semantics.

Only Owner/Admin can approve a changed valid snapshot. Before the decision is committed, the API re-resolves the default-branch head and checks both commit SHA and blob SHA. A changed branch or blob makes the candidate stale and approval is rejected.

The candidate is combined with currently approved connected-repository Manifests and validated through ContractRegistry. Contract declarations do not grant repository access; consumers require an exact-version provider in the approved connected set.

## Approved Component Catalog

ops_repository_manifest_components stores each component with its source snapshot. The read API selects rows only where the snapshot equals the repository's approved pointer. Historical versions remain available through snapshot history.

A pending or invalid newer Manifest can mark the latest observation as stale/blocked, but the previous approved catalog remains readable. The API reports latest status, approval state, approval timestamp/actor and whether the approved digest is semantically current.

The old Factory-owned Chetap Print deployment catalog remains separate. Repository-owned logical components do not automatically become Production Compose release units.

## Security boundaries

- Installation token is short-lived and never persisted or returned to the Console.
- GitHub App permissions are Metadata: Read and Contents: Read only.
- Manifest parser is bounded and rejects duplicate YAML keys, anchors/aliases, custom tags, unsupported fields and unsafe typed inputs.
- Discovery and approval never execute build or tests.
- Manifest validity/approval does not authorize tools, runner jobs, production secrets, Docker, deployment targets or releases.
- Approval does not mutate GitHub or production infrastructure.

## API

- GET /api/v1/repositories/{id}/manifest
- POST /api/v1/repositories/{id}/manifest/discover
- POST /api/v1/repositories/{id}/manifest/approve
- GET /api/v1/components/repository-manifests

Discovery is user-triggered and limited to one request per repository per minute. Webhooks and automatic background discovery are separate future work.
