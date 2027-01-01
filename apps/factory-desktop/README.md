# Chetap Software Factory Desktop

This folder contains the Tauri 2 desktop shell for the existing local Factory Console.

## Development

Install the native prerequisites for your operating system using the [Tauri v2 prerequisite guide](https://v2.tauri.app/start/prerequisites/):

- **Linux:** WebKitGTK 4.1, GTK/appindicator, librsvg, D-Bus development headers, and the standard C build tools. The repository's [Integrations developer setup](../../docs/INTEGRATIONS-DEVELOPER-SETUP.md) lists the Ubuntu packages.
- **Windows:** Microsoft C++ Build Tools (MSVC) and the WebView2 runtime.
- **macOS:** Xcode Command Line Tools.

Then, from this directory, run:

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

### Supported installer formats

The cross-platform GitHub Actions matrix builds native installers on native runners:

| Platform | Artifacts | Runner architecture |
| --- | --- | --- |
| Linux | `.deb`, `.rpm`, `.AppImage` | x86_64, Ubuntu 22.04 baseline |
| Windows | `.msi`, NSIS `.exe` | x86_64 |
| macOS | `.dmg` | Apple Silicon (arm64) and Intel (x86_64) |

Linux packages are built on Ubuntu 22.04 to keep the glibc baseline compatible with a wider range of distributions. Debian/RPM packages still depend on the host's supported WebKitGTK 4.1 runtime libraries; AppImage is the portable Linux option.

Successful CI runs upload unsigned installers as separate GitHub Actions artifacts named `chetap-factory-<platform>-<commit-sha>`. Artifacts are retained for 14 days. These are CI artifacts, not a signed public release.

Version tags trigger the separate [Signed Desktop Release workflow](../../.github/workflows/desktop-release.yml). It requires the repository Actions variable `TAURI_UPDATER_PUBLIC_KEY` and secrets `TAURI_SIGNING_PRIVATE_KEY` plus optional `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. It builds signed updater payloads for all four native targets and creates a draft GitHub Release with Tauri's `latest.json`. A maintainer must review and publish the draft. See [Desktop Releases](../../docs/DESKTOP-RELEASES.md) for key generation, custody, bootstrap compatibility, and release steps.

The desktop Console checks for updates on startup in updater-enabled release builds. It verifies Tauri's signed payload and asks the user before downloading/installing; it never silently applies an update. Linux in-app updates use AppImage, while `.deb` and `.rpm` remain manual-install formats. Windows and macOS use their Tauri updater payload formats.

Tauri updater signing is separate from Windows Authenticode signing and macOS Developer ID signing/notarization. Until platform certificates are configured, releases remain drafts and must not be described as platform-signed or notarized.

The desktop shell deliberately exposes no generic filesystem, shell, or process-spawn command to the webview. Build/test execution continues through the authenticated local API's one-time, Manifest-derived approval flow.

## Runtime configuration

Provider app registration stays external to the binary. Configure the existing GitHub and Cloudflare client environment variables in the user's launch environment. Do not put OAuth client secrets or provider access tokens in the desktop package.

Cloudflare's fixed loopback HTTP callback still requires a successful test against the registered production OAuth client before release.
