# Releasing ControlON

ControlON uses one automated GitHub Actions pipeline (`.github/workflows/release.yml`) to build, verify, release, and version-stamp Windows and Android together.

## How the pipeline works

1. **Trigger:** Pushing to `main` (ignoring `docs/**`, `*.md`, `site/**`, and `.github/release-notes/**`, and skipping commits containing `[skip ci]` or `chore(release)`) automatically starts a **patch** release. You can also run **Actions → Release → Run workflow** manually.
2. **`prepare`:** Runs `node scripts/release/next-version.mjs <bump>` against existing `v*` git tags (3-part semver, patch + 1 by default). Skips automatically if `HEAD` is already tagged on a push.
3. **Parallel builds:**
   - `build-windows`: stamps version (`scripts/release/set-version.mjs`), builds `ControlON.ViGEmHost`, builds the per-user NSIS installer (`installMode = "currentUser"`), outputs `ControlON-X.Y.Z-windows-x64-setup.exe`.
   - `build-android`: stamps version (`versionName = X.Y.Z`, `versionCode = X*1000000 + Y*1000 + Z`), decodes the release keystore (fails clearly if any secret is missing), builds `android-native` + signed APK via `scripts/android-build.ps1`, outputs `ControlON-X.Y.Z-android-universal.apk`.
4. **`release`:** Runs only after both builds succeed. Writes `checksums-sha256.txt`, creates/pushes tag `vX.Y.Z`, publishes the GitHub Release via `softprops/action-gh-release@v2` with auto-generated release notes, then commits the stamped version files back to `main` with `chore(release): vX.Y.Z [skip ci]`.

Other workflows:
- `checks.yml`: Rust formatting, clippy, tests, and release build for `controlon-core`.
- `windows.yml` / `android.yml`: CI preview builds (no release publishing).
- `site.yml`: GitHub Pages deployment for `site/`.

## Artifact storage

Fresh CI output goes into the ignored `release-assets/` directory. The
release commit stages only versioned source files; installers and checksums
remain attached to GitHub Releases. Locally retained historical files belong
under the ignored `artifacts/archive/` directory.

## Standard release artifacts

- `ControlON-X.Y.Z-windows-x64-setup.exe`
- `ControlON-X.Y.Z-android-universal.apk`
- `checksums-sha256.txt`

## Required GitHub Actions secrets

Android release signing (must be one stable keystore so in-app updates keep working):
- `ANDROID_KEYSTORE_BASE64` — base64-encoded `.jks` / `.keystore` file
- `ANDROID_KEYSTORE_PASSWORD`
- `ANDROID_KEY_ALIAS`
- `ANDROID_KEY_PASSWORD`

No separate Tauri signing secret is required; Windows updates verify SHA-256 checksums against GitHub Releases and restrict downloads to `kuberbassi/controlon`.

## Forcing a minor or major release

Run **Actions → Release → Run workflow** on GitHub and set `bump` to `minor` or `major`.

## Local scripts

```powershell
# Preview next version
node scripts/release/next-version.mjs patch   # or minor / major

# Stamp a version across all project files
node scripts/release/set-version.mjs 2.0.4
```


## Ed25519 Checksum Signing Public Key
Releases automatically sign `checksums-sha256.txt` → `checksums-sha256.txt.sig` using the repository's `UPDATE_SIGNING_PRIVATE_KEY` secret. Verify with:
```sh
node scripts/release/sign-checksums.mjs --verify checksums-sha256.txt checksums-sha256.txt.sig MCowBQYDK2VwAyEABxRLhIzUiyrRGBM/SlYytwewYHewoLOmLs10JkurLFg=
```
