# Chetap Software Factory Desktop

This folder contains the Tauri 2 desktop shell for the existing local Factory Console.

## Development

Install the Tauri Linux prerequisites documented in [the Integrations developer setup](../../docs/INTEGRATIONS-DEVELOPER-SETUP.md), then run:

```sh
npm install
npm run dev
```

The Tauri shell starts the shared `chetap-factory-local-service` library inside a dedicated Tokio runtime thread. The service remains bound to IPv4 loopback on port `43821`; it is shut down gracefully when the desktop process exits. The `predev` and `prebuild` hooks generate Windows, macOS, and Linux icon assets from the checked-in `app-icon.svg`. The existing Console dev server runs on `127.0.0.1:43820`.

## Production build

```sh
npm run build
```

The build hook statically exports the Console into `apps/factory-console/out`, and Tauri embeds those files in the desktop bundle. No production web server or separately installed local-service executable is required.

The desktop shell deliberately exposes no generic filesystem, shell, or process-spawn command to the webview. Build/test execution continues through the authenticated local API's one-time, Manifest-derived approval flow.

## Runtime configuration

Provider app registration stays external to the binary. Configure the existing GitHub and Cloudflare client environment variables in the user's launch environment. Do not put OAuth client secrets or provider access tokens in the desktop package.

Cloudflare's fixed loopback HTTP callback still requires a successful test against the registered production OAuth client before release.
