# Integrations — Developer Setup

This document configures the first-party GitHub and Cloudflare clients for local development. End users should only see **Connect GitHub** and **Connect Cloudflare** in the Factory Console; they must not be asked to create provider applications themselves.

## Runtime

On Debian/Ubuntu Linux, install the native Secret Service build dependencies before compiling the local API:

```sh
sudo apt-get update
sudo apt-get install --no-install-recommends pkg-config libdbus-1-dev
```

The Linux `keyring` backend uses the Secret Service D-Bus API. A desktop session should also provide a Secret Service implementation (for example, GNOME Keyring or KWallet) for credentials to be stored and retrieved.

The local API binds to IPv4 loopback only and defaults to port `43821`. The standalone Next.js console binds to loopback on port `43820`. Do not expose either service through a LAN, reverse proxy, public tunnel, or port-forward. The API creates a fresh session secret on each start, returns it only to an allowlisted browser Origin through a no-store bootstrap endpoint, and requires it in `x-chetap-session` for local API requests. The secret is held in UI memory only and becomes invalid when the service restarts.

Start the local API:

```sh
CHETAP_FACTORY_LOCAL_PORT=43821 \
CHETAP_GITHUB_APP_CLIENT_ID="<github-app-client-id>" \
CHETAP_GITHUB_APP_SLUG="<github-app-slug>" \
CHETAP_CLOUDFLARE_OAUTH_CLIENT_ID="<cloudflare-public-client-id>" \
CHETAP_CLOUDFLARE_REDIRECT_URI="http://127.0.0.1:43821/oauth/cloudflare/callback" \
CHETAP_CLOUDFLARE_OAUTH_SCOPES="user-details.read account-settings.read zone.read" \
cargo run -p chetap-factory-local-service
```

The required profile scope is `user-details.read`; listing accounts requires `account-settings.read`; zone discovery uses `zone.read`. Write scopes are intentionally not requested while remote write workflows are not implemented. DNS writes remain disabled until the exact permission identifier is confirmed from the live catalogue. Confirm every selected ID against Cloudflare's live `GET https://api.cloudflare.com/client/v4/oauth/scopes` catalogue before registering the OAuth client. The app reads the profile through `GET /client/v4/user`, not the OIDC UserInfo endpoint. The `refresh_token` grant type enables refresh tokens and Cloudflare adds `offline_access` as a protocol scope where applicable.

Run the UI in another terminal:

```sh
cd apps/factory-console
npm install
npm run dev
```

Open `http://127.0.0.1:43820`. The UI calls `http://127.0.0.1:43821` by default. To change the API URL, set `NEXT_PUBLIC_FACTORY_API_URL` when starting/building the console. The SQLite database and OS credential references live in the standard Chetap Software Factory data directory; use `CHETAP_FACTORY_DATA_DIR` to override it.

## Tauri Desktop

The first desktop shell is under `apps/factory-desktop`. It embeds the statically exported Console and starts the same `chetap-factory-local-service` library in a dedicated runtime thread; no separately installed API binary is needed.

On Debian/Ubuntu, install Tauri's Linux WebView and bundling prerequisites:

```sh
sudo apt-get update
sudo apt-get install --no-install-recommends \
  libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev \
  pkg-config libdbus-1-dev
```

Then run:

```sh
cd apps/factory-desktop
npm install
npm run dev
```

For a production bundle, run `npm run build` from the same directory. The Tauri build hook exports the Console to `apps/factory-console/out` and embeds it in the application. The local service remains fixed to loopback port `43821` so the Console and registered Cloudflare callback use the same address.

Tauri v2 uses `tauri://localhost` on macOS/Linux and `http://tauri.localhost` on Windows by default. Both exact origins are included in the local service CORS allowlist; the service still requires the process-local session token for every API route except health and the PKCE callback.

## GitHub App registration

Create one GitHub App owned by Chetap Software Factory.

1. Enable the **Device Flow** for the App.
2. Copy its public Client ID into `CHETAP_GITHUB_APP_CLIENT_ID`.
3. Set its URL slug in `CHETAP_GITHUB_APP_SLUG`; the panel uses it to show the App installation link after the user authorizes Device Flow.
4. Start with minimal read access. The current read/discovery flow needs repository metadata read and the ability to enumerate installations/repositories available to the user token.
5. Add `contents: write`, `pull_requests: write`, or `checks: write` only when the corresponding explicit write workflow is implemented and covered by review/approval tests.

The Device Flow authorization and the installation of the GitHub App are two distinct user actions. A user may authorize the app and still need to install it on a personal account or organization before any repositories are visible. The desktop binary contains no App client secret or private signing key. Do not use a personal access token or broad OAuth App `repo` scope as a shortcut.

## Cloudflare OAuth client registration

Create one Cloudflare OAuth client under the Chetap account that owns the product integration.

1. Set response type to `code`.
2. Set grant types to `authorization_code` and `refresh_token` so the adapter can rotate access/refresh tokens.
3. Set token endpoint authentication method to `none` for the public PKCE client.
4. Register the exact callback URI used by the local service: `http://127.0.0.1:43821/oauth/cloudflare/callback`. If the local service port changes, register the matching URI and set `CHETAP_CLOUDFLARE_REDIRECT_URI` accordingly.
5. Fetch scope IDs from Cloudflare's OAuth scope catalogue. The current read-only identity/resource flow uses `user-details.read`, `account-settings.read`, and optionally `zone.read` for Zone discovery. Do not configure write scopes until a corresponding explicit write workflow exists and has passed its authorization tests. Configure only IDs returned by Cloudflare and used by the product.
6. The OAuth client is private by default. For a public product that must authorize arbitrary Cloudflare users, fill in the client name, logo, Client URL, and scopes, complete Client URL domain ownership verification, then promote the client to public. Cloudflare states that public visibility is permanent and cannot be reverted to private.
7. Put only the public Client ID in `CHETAP_CLOUDFLARE_OAUTH_CLIENT_ID`. Never put a client secret into the desktop binary, repository, console, environment passed to build jobs, or diagnostics.

**Callback compatibility is a release gate:** Cloudflare's self-managed OAuth documentation describes the registered redirect URL field and its PKCE public-client flow, but its published example shows an HTTPS URL and does not explicitly document HTTP loopback redirects. The current adapter validates a registered loopback HTTP URI. Before claiming Cloudflare one-click connect is production-ready, create the Chetap OAuth client and confirm Cloudflare accepts and returns to that exact loopback URI. If it does not, implement and security-review an HTTPS callback relay on a Chetap-owned domain; do not weaken callback state/PKCE checks or fall back to a client secret embedded in the app.

Cloudflare's client configuration and scope requirements are documented in the [OAuth client creation guide](https://developers.cloudflare.com/fundamentals/oauth/create-an-oauth-client/) and [OAuth integration guide](https://developers.cloudflare.com/fundamentals/oauth/integrate-with-cloudflare/).

## Current MVP boundary

The current implementation includes account linking, token storage/refresh, read-only identity/resource discovery, user-selected GitHub installations/repositories and Cloudflare accounts/zones, and disconnect. Worker/Pages project discovery, DNS mutation, deployment, PR creation/push, and checks publishing are not enabled by this work. A granted write scope is not an implicit command to perform a write.

The local service is loopback-only, rejects unexpected Host names/ports, checks browser Origin, and requires a fresh process-local session header for every API request other than health and the PKCE-protected Cloudflare callback. The bootstrap endpoint requires an exact allowlisted Origin and disables caching; the token is not persisted. This improves local browser isolation but is not a reason to expose the service to the network. Production packaging still needs end-to-end browser/desktop CSRF tests, session lifecycle tests, and a reviewed bootstrap strategy for each supported shell.
