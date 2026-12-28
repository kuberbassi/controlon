# Build

For the Android and Windows CI pipelines and release procedures, see
[BUILD_PIPELINES.md](BUILD_PIPELINES.md).

## Rust core

Install Rust, then run:

```powershell
cargo test --manifest-path controlon-core/Cargo.toml --offline
cargo build --manifest-path controlon-core/Cargo.toml --release --offline
```

Android ARM64 also needs the Android NDK and Rust target:

```powershell
rustup target add aarch64-linux-android
```

The Android app also needs JDK 21, Gradle, and the Android SDK. Build the APK
and Rust JNI library together with:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/android-build.ps1 -Variant Debug
```

For a signed release APK, set up `android/keystore.properties` and run with
`-Variant Release`. Keep the keystore safe; updates must use the same signing
key as the installed APK.

## Windows ViGEm host

`windows/ControlON.Windows.csproj` targets .NET 10 and uses
`Nefarius.ViGEm.Client` to communicate with ViGEmBus. Install the ViGEmBus
driver separately on Windows before connecting a phone. The helper is
published as a self-contained single-file executable:

```powershell
dotnet publish windows/ControlON.ViGEmHost/ControlON.ViGEmHost.csproj `
  --configuration Release --runtime win-x64
```

The Tauri installer bundles that helper at `bin/ControlON.ViGEmHost.exe`.
Build the desktop installer with `npm.cmd ci` followed by
`npm.cmd run desktop:build`.
