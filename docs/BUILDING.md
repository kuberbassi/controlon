# Build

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

## Windows adapter

`windows/ControlON.Windows.csproj` targets .NET 10 and Windows 10 SDK
10.0.26100. It references the vendored HIDMaestro SDK. Building the full
virtual gamepad needs Visual Studio C++ tools, Windows SDK, and WDK native
payloads. Follow the build scripts and instructions in
[`../third_party/HIDMaestro`](../third_party/HIDMaestro).

The adapter and NativeAOT bridge build locally. The Tauri shell and Android APK
also build locally. The network host, pairing UI, and live input route are not
connected yet, so these are preview builds rather than playable releases.
