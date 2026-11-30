# Build and release

This file documents the checked-in GitHub Actions pipelines and the local
commands needed to make release artifacts. Run release steps from the
repository root.

## At a glance

| Platform | CI validation | Release artifact | Release signing |
| --- | --- | --- | --- |
| Android | Debug APK uploaded as a workflow artifact | Build the signed APK locally and attach it to the GitHub Release | Existing local keystore; never commit it |
| Windows | Preview NSIS installer uploaded as a workflow artifact | Publishing a GitHub Release builds signed artifacts when the Actions key is configured; otherwise validates signed assets attached before publishing | Local key or GitHub Actions secrets |

## Versioning

Keep the desktop versions in `package.json`, `package-lock.json`,
`src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, and `src-tauri/tauri.conf.json`
identical. Keep Android `versionName` aligned and increment Android
`versionCode` for every APK release. The Android package ID is
`com.kuberbassi.controlon.next`; retain it for subsequent releases. Use the
same `vX.Y.Z` GitHub tag, for example `v2.0.0`.

## Android

### CI build

`.github/workflows/android.yml` builds a **debug APK**, not a signed release.
It runs on Windows with Rust's `aarch64-linux-android` target, Temurin JDK 21,
Android platform 36, NDK `27.2.12479018`, and the Gradle version pinned in
`android/gradle/wrapper/gradle-wrapper.properties`. It invokes the Gradle
wrapper through `scripts/android-build.ps1 -Variant Debug` and uploads
`android/app/build/outputs/apk/debug/app-debug.apk` as the
`controlon-android-debug` workflow artifact. It does not publish a GitHub
Release.

### Signed release APK

Install Rust with the Android target, JDK 21, Android SDK platform 36, and
Android NDK `27.2.12479018`. Set `ANDROID_SDK_ROOT` (or `ANDROID_HOME`). The
build script pins that NDK by default and invokes the checked-in Gradle 9.8.1
wrapper with a pinned distribution checksum and download retries, so no system
Gradle installation is needed.

Keep `android/keystore.properties` and its keystore out of source control.
This package ID uses its own local signing key and is installed separately
from the previous Android package; users need to pair the new installation
again. Back up the new keystore securely and keep using it for all subsequent
releases of this package.

```powershell
$env:ANDROID_SDK_ROOT = "$env:LOCALAPPDATA\Android\Sdk"
powershell.exe -NoProfile -ExecutionPolicy Bypass `
  -File .\scripts\android-build.ps1 -Variant Release
```

The signed APK is written to
`android/app/build/outputs/apk/release/app-release.apk`. Verify it before
uploading:

```powershell
& "$env:ANDROID_SDK_ROOT\build-tools\<installed-version>\apksigner.bat" `
  verify .\android\app\build\outputs\apk\release\app-release.apk
```

The workflow currently does not build or upload this release variant; build
and upload the signed APK separately.

## Windows

### CI preview build

For pushes to `main`, pull requests, or `workflow_dispatch`,
`.github/workflows/windows.yml` installs Node 22, .NET 10, and NSIS, runs
`npm.cmd ci`, publishes the ViGEm helper, then builds with
`src-tauri/tauri.preview.conf.json`. The resulting NSIS installer is uploaded
as `controlon-windows-preview`. Preview builds do not create signed updater
artifacts.

Equivalent local commands:

```powershell
npm.cmd ci
dotnet publish windows/ControlON.ViGEmHost/ControlON.ViGEmHost.csproj `
  --configuration Release --runtime win-x64
npx.cmd tauri build --bundles nsis --config src-tauri/tauri.preview.conf.json
```

For local builds, make sure the x64 .NET 10 SDK and NSIS compiler are on
`PATH`. Check with `dotnet --info` and `Get-Command makensis`; an x64 SDK is
required to publish the helper for `win-x64`. The helper is self-contained and
single-file, but intentionally not Native AOT or trimmed: the ViGEm client
uses Costura runtime reflection that is not trim-safe, and the warnings are
kept enabled rather than suppressed. Tauri may keep NSIS under
`%LOCALAPPDATA%\tauri\NSIS-<version>\Bin`; add that directory to `PATH` if
`makensis` is installed but not discoverable. If the machine's default
`dotnet` is x86, check whether the repository-local `.tools\dotnet\dotnet.exe`
is the x64 SDK and put its directory first on `PATH`.

### Published Windows release

The same workflow runs its release job only for a **published GitHub
Release**. If the repository Actions secret `TAURI_SIGNING_PRIVATE_KEY` is
configured, the job builds and signs the NSIS installer, generates
`latest.json`, and uploads these assets. Set
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` as a secret if the key is encrypted.
Never put key material in source files or command history.

If the Actions signing secret is not configured, create a draft release with
the locally signed assets already attached. The workflow verifies the tag,
asset set, manifest version, installer signature agreement, and updater URL
with `scripts/validate-release-assets.ps1` before marking its job successful.
Attach these Windows assets:

- `ControlON-Windows-x64-setup.exe`
- `ControlON-Windows-x64-setup.exe.sig`
- `latest.json`

Also attach the signed `ControlON-Android.apk`.
The release workflow verifies the tag is exactly `v` plus the version in
`src-tauri/tauri.conf.json`.

## Publishing both platforms

1. Align all version fields, increment Android `versionCode`, and commit/push
   the validated source. Push the matching `vX.Y.Z` tag to that commit.
2. Build the Android signed release APK and Windows signed installer. Test the
   APK on a physical phone and the installer on Windows with ViGEmBus.
3. Verify the APK signature matches the previous public release. Either
   configure the Windows signing secrets in GitHub Actions or prepare the
   locally signed Windows assets and updater manifest.
4. Create a draft release with the matching tag, upload the Android APK and,
   when using local signing, all three Windows assets. Then publish the draft:

   ```powershell
   $version = '2.0.0'
   $tag = "v$version"
   $bundle = '.\src-tauri\target\release\bundle\nsis'
   $windowsInstaller = Join-Path $bundle "ControlON_${version}_x64-setup.exe"
   Copy-Item $windowsInstaller (Join-Path $bundle 'ControlON-Windows-x64-setup.exe') -Force
   Copy-Item "$windowsInstaller.sig" (Join-Path $bundle 'ControlON-Windows-x64-setup.exe.sig') -Force
   powershell.exe -NoProfile -ExecutionPolicy Bypass `
     -File .\scripts\create-tauri-updater-manifest.ps1 `
     -Version $version -Tag $tag -Repository 'kuberbassi/controlon' `
     -BundleDirectory $bundle -OutputPath (Join-Path $bundle 'latest.json')
   Copy-Item .\android\app\build\outputs\apk\release\app-release.apk `
     (Join-Path $bundle 'ControlON-Android.apk') -Force
   gh release create $tag --draft --title "ControlON $tag" --generate-notes
   gh release upload $tag `
     (Join-Path $bundle 'ControlON-Android.apk') `
     (Join-Path $bundle 'ControlON-Windows-x64-setup.exe') `
     (Join-Path $bundle 'ControlON-Windows-x64-setup.exe.sig') `
     (Join-Path $bundle 'latest.json')
   gh release edit $tag --draft=false
   ```

   Publishing triggers the Windows workflow to build the signed assets (when
   the Actions key is configured) or validate the preuploaded assets.
5. Confirm all four assets are present with
   `gh release view vX.Y.Z --json assets`.

To check a connected phone before testing, run `adb devices -l`. Only test or
publish after the APK installs and the controller, gyro, touch-release, and
rumble behavior have been checked on-device.

For Rust core commands, see [`docs/BUILDING.md`](docs/BUILDING.md).
