# Provider Connections — GitHub and Cloudflare

## Decision

The Desktop application and loopback Local Web Console provide a first-class **Settings → Integrations** experience. A user can connect GitHub and Cloudflare from the UI, inspect the granted access, choose the resources Factory may use, test the connection, reconnect, and disconnect it.

Connections are optional. The Factory Core, local Git, native build/test, and local previews continue to work without either provider.

## User experience

Each provider has a separate card with:
- Connect / Connected / Needs attention / Disconnected state.
- Authenticated account identity and last successful verification time.
- A concise list of granted permissions and selected accounts, repositories, zones, or projects.
- Test connection, refresh/reconnect, change resource selection, and disconnect actions.
- Clear explanation before any operation that writes remotely.

The first connection must not silently publish code, create a repository, change DNS, deploy a Worker, or enable public access. Those are separate, explicit operations with a review step.

## GitHub connection

Use a GitHub App owned and registered for Chetap Software Factory, with the OAuth Device Flow enabled for desktop/CLI-style clients. Request `offline_access` so the flow returns an expiring user access token plus a refresh token; GitHub App permissions are configured on the App, not requested as OAuth scopes.

1. The local service starts the device authorization flow using the public GitHub App client ID.
2. The UI displays the one-time user code, expiry, and a button to open GitHub's device verification page.
3. The local service polls according to GitHub's returned interval and handles pending, slow-down, expiry, and denial responses.
4. After approval, Factory verifies the authenticated identity and presents available App installations/repositories.
5. The user selects which installation and repositories Factory may work with.

Use the GitHub App permission model and request only the permissions needed by enabled features. GitHub App user access tokens do not use OAuth scopes to grant repository permissions: access is the intersection of the App's fine-grained permissions and the user's own access. The initial App configuration should be read-only; branch push, PR creation, checks, comments, and other writes require separately justified App permissions and explicit user action. After authorization, verify identity and enumerate only the installations/repositories available through the user token. Do not substitute a broad OAuth App `repo` scope.

The GitHub App client ID is public configuration. Device Flow uses the client ID and device code; no App client secret or private key may be embedded in the desktop binary or repository. Use the user access token directly for user-authorized API operations; if a future workflow truly requires server-to-server installation tokens, its App private key must remain in a separately operated trusted service. Access tokens expire after 8 hours by default and refresh tokens after 6 months, so both expiry timestamps must be tracked and refreshed/re-authorized safely.

## Cloudflare connection

Use Cloudflare OAuth 2.0 Authorization Code with PKCE (S256), the supported flow for public desktop/mobile/CLI clients. Cloudflare does not support the Device Authorization Grant for self-managed third-party OAuth clients.

1. The local service creates a cryptographically random state and PKCE verifier/challenge.
2. It opens the system browser to Cloudflare's authorization page and listens on the fixed, pre-registered loopback callback URI `http://127.0.0.1:43821/oauth/cloudflare/callback`.
3. The callback validates state, exchanges the authorization code using the verifier, and returns a no-store completion page.
4. The UI displays the authenticated Cloudflare identity and lets the user select the accounts and zones that Factory may use.
5. Factory records the granted scopes and verifies the connection with a harmless read-only request.

Cloudflare OAuth requires a registered OAuth client for the product. Use response type `code`, grant types `authorization_code` and `refresh_token`, and token endpoint authentication method `none` for the public PKCE client. To serve arbitrary Factory users, Chetap must make the client public; Cloudflare requires a client name, logo, Client URL, scopes, and verified Client URL domain before that change. The client ID is public configuration; the client secret must not be shipped in a desktop app. Public visibility is permanent. Use an exactly registered redirect URI. Cloudflare's current self-managed OAuth documentation supports Authorization Code with PKCE for public desktop/CLI clients, but does not explicitly confirm HTTP loopback redirect support; accepting the app's fixed loopback callback is therefore a release gate. If rejected, implement a reviewed HTTPS callback relay.

Treat Cloudflare's live `GET /oauth/scopes` response as the source of truth for scope IDs; do not hardcode guessed scope names. The current UI requests only the read permissions needed for account linking and resource discovery: `user-details.read` and `account-settings.read` are mandatory, while `zone.read` is optional. Write scopes are not requested until the corresponding explicit deployment or mutation workflow exists and has passed authorization tests. Resource selection is separate from OAuth scopes: users must choose the accounts, zones, or projects the Factory should operate on.

## Shared credential and session model

- Provider adapters live outside the domain model; the Core stores provider identity, connection metadata, granted scopes, resource selections, expiry, and a credential reference.
- Store access/refresh tokens and API tokens in the operating system credential manager/keychain. SQLite stores only opaque credential references and non-secret metadata.
- Never put credentials in browser local storage, URLs, SQLite plaintext, repository files, environment dumps, process arguments, build/test child-process environments, logs, crash reports, or diagnostic bundles.
- The local service owns token exchange, refresh, revocation, and provider API calls. The UI receives status and safe metadata, never raw tokens.
- Use PKCE, state validation, strict callback binding to loopback, short callback lifetime, and one-time authorization transactions.
- The local service creates a fresh process-local session secret on startup. The Console obtains it through a no-store bootstrap response available only to exact allowlisted Origins, keeps it in memory, and sends it in `x-chetap-session`; service restart invalidates the secret.
- Redact authorization headers and token-shaped values at every logging boundary.
- Disconnect removes local credentials and metadata; where supported, offer provider-side revocation and explain its result.
- Handle expired/revoked credentials as Needs attention; never silently downgrade to weaker credentials.
- A provider outage must not block local Git/build/test/preview workflows.

## Capability and authorization boundaries

Provider capabilities are typed and granular, such as:
- GitHub: list repositories, read repository metadata, read branches/commits/PRs, push branch, create PR, publish checks/comments.
- Cloudflare: list accounts/zones/projects, inspect Workers/Pages, deploy Workers/Pages, manage DNS, manage Tunnel/Access.

A feature is available only when both conditions hold:
1. The connection has a provider grant that permits it.
2. The user explicitly invokes the operation and confirms consequential writes.

Provider credentials are never passed to untrusted repository build/test processes. Deployment operations use a separate provider adapter path with preflight, target/resource confirmation, audit evidence, and explicit approval.

## Implementation sequence

1. Define provider-neutral connection, credential-reference, capability, and resource-selection types in Rust Core.
2. Add OS credential-store abstraction and SQLite metadata migrations.
3. Implement GitHub App Device Flow and identity/repository discovery.
4. Implement Cloudflare OAuth PKCE, account/zone discovery, and token refresh.
5. Add the Integrations UI to the local console and Desktop shell.
6. Add adapter capability tests, callback/state/PKCE tests, secret-redaction tests, and offline regression tests.
7. Enable provider workflows incrementally; do not couple connection work to deployment activation.

## Operational prerequisites

Chetap must register and maintain the GitHub App and Cloudflare OAuth client, publish privacy/security details and callback configuration, and manage their public client IDs as build-time application configuration. The desktop binary must contain no provider client secret or private signing key.

## Current implementation status

The first Core slice now provides:
- A provider-neutral connection record with typed GitHub/Cloudflare capabilities, granted scopes, selected resources, expiry, and explicit `pending_verification`, `connected`, and `needs_attention` states.
- SQLite schema migrations through version 3 for provider connection metadata and separate access/refresh-token lifetimes.
- An OS credential-store interface and a `SystemCredentialStore` backed by the platform keychain/credential manager/Secret Service. There is no plaintext-file fallback.
- A short-lived in-memory OAuth transaction primitive with cryptographic state, PKCE S256 verifier/challenge, constant-time state comparison, expiration checks, and secret redaction/zeroization.
- Token-set serialization into the secure credential store, zeroization of temporary serialized buffers, and opaque credential references in SQLite.
- Explicit return of replaced/removed credential references so callers can delete the old keychain entries during reconnect/disconnect.

The current code also contains GitHub Device Flow, Cloudflare PKCE exchange, local loopback API routes, token refresh, account/zone/repository discovery, parent-resource validation, disconnect, and a standalone Integrations Console. This is an implementation slice, not yet a release-ready integration: provider app registration, Cloudflare loopback redirect compatibility, format/build/test/Clippy and end-to-end session/CSRF validation still need confirmation.
