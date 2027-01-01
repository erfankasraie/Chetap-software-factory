# Desktop Releases, Signing, and Updates

Chetap Software Factory uses Tauri 2's signed updater and GitHub Releases for desktop distribution.

## Release model

- Normal pull-request and main-branch workflows build unsigned CI artifacts for validation only.
- A version tag matching the exact `version` in `apps/factory-desktop/src-tauri/tauri.conf.json` starts the signed release workflow.
- The workflow builds native bundles on Linux x86_64, Windows x86_64, macOS Apple Silicon, and macOS Intel runners.
- The workflow creates or updates a **draft** GitHub Release and uploads installers, updater bundles, signatures, and Tauri's `latest.json`.
- A maintainer reviews the draft and publishes it manually. Only a published stable release becomes visible through the updater's `releases/latest/download/latest.json` endpoint.
- The updater checks automatically when the desktop Console opens, but never downloads or installs without the user's explicit confirmation.

## One-time updater signing key setup

Tauri update signatures are mandatory. The public key is embedded in each updater-enabled desktop build; the private key signs update payloads and must never enter Git, an app binary, a workflow log, or an artifact. Losing the private key prevents future updates for installations that trust its public key. Keep an encrypted offline backup.

From `apps/factory-desktop`, generate a dedicated key pair:

```sh
npm run tauri signer generate -- -w "$HOME/.tauri/chetap-factory-updater.key"
```

Choose a strong key password when prompted. The command writes the private key to the selected file and prints the public key.

In GitHub repository Settings → Environments → `release`, create:

| Name | Type | Value |
| --- | --- | --- |
| `TAURI_UPDATER_PUBLIC_KEY` | Environment variable | Complete public key printed by the signer |
| `TAURI_SIGNING_PRIVATE_KEY` | Environment secret | Complete contents of the private key file |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Environment secret | Password used when generating the key |

Do not upload the private key file as a repository artifact or commit it. The workflow deliberately fails closed if either required key is missing.

### Protecting release authorization

Before enabling public releases:

1. Create the GitHub Actions environment named `release`.
2. Configure required reviewers for that environment and restrict deployment branches/tags to the intended release policy.
3. Add a repository ruleset for version tags (`v*`) so only trusted maintainers can create or update them. Published version tags must never be moved or reused.
4. Store the updater private key and its password as secrets in the protected `release` environment, not as general repository secrets. Store the public key as a variable in the same environment. Do not expose the private key to pull-request workflows.

The release job targets the `release` environment, so configured environment protection rules must be satisfied before signing and uploading.

## Creating a release

1. Update the Tauri app version in `apps/factory-desktop/src-tauri/tauri.conf.json` and the Rust/npm package versions together when a version bump is required.
2. Run formatting, Rust tests, Clippy, Console build, and the four-platform desktop matrix.
3. Create and push an annotated version tag that exactly matches the Tauri app version, for example `v0.1.0` for app version `0.1.0`.
4. Wait for all four native release jobs to finish. A failed matrix job prevents a complete release.
5. Review the generated draft release, confirm the installers and updater assets for all platforms, inspect the generated `latest.json`, and publish the draft.
6. Verify the published `latest.json` endpoint and perform an update test from an older updater-enabled build before announcing the release.

The workflow does not create or push version tags automatically. A tag is an explicit release decision.

## Update payloads by platform

- Linux: the AppImage is the in-app updater payload. Debian and RPM packages remain available for first-time/manual installation.
- Windows: Tauri creates signed updater payloads for the configured MSI/NSIS bundle selection. The generated `latest.json` selects the MSI updater payload by default.
- macOS: the updater installs the signed `.app.tar.gz` payload; DMG files remain first-time/manual installers.

Tauri verifies the updater signature before installation. TLS protects transport; the embedded public key establishes payload authenticity.

## Bootstrap and compatibility

The earlier 0.1.0 CI artifacts were built before the updater plugin was integrated. They cannot self-update. Users who installed those CI artifacts must manually install the first updater-enabled release; subsequent updater-enabled releases can update in-app.

## Platform code signing is separate

Tauri updater signing is not Windows Authenticode signing or Apple Developer ID signing/notarization.

- Windows Authenticode signing requires a separately managed certificate and protected signing credentials.
- macOS Developer ID signing and notarization require an Apple Developer account/certificate and notarization credentials.
- Until those platform credentials are configured and verified, GitHub Releases remain drafts for maintainer review and the installers are not represented as platform-notarized or SmartScreen-reputation-established.

Do not use ad-hoc signing as a substitute for Developer ID notarization when claiming a production-trusted macOS release.

## Rollback and key rotation

Do not overwrite a published version or reuse a version tag. Publish a higher SemVer version for fixes. Tauri's default updater comparison rejects downgrades. If the updater signing key must be rotated, ship a transition release that trusts both keys using a reviewed key-rotation strategy before retiring the old key; never simply replace the public key and strand existing installations.
