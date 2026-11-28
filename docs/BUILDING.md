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

Set Cargo's Android linker and `CC`/`AR` to the matching NDK LLVM tools before
building the core for `aarch64-linux-android`.

## Windows adapter

`windows/ControlON.Windows.csproj` targets .NET 10 and Windows 10 SDK
10.0.26100. It references the vendored HIDMaestro SDK. Building the full
virtual gamepad needs Visual Studio C++ tools, Windows SDK, and WDK native
payloads. Follow the build scripts and instructions in
[`../third_party/HIDMaestro`](../third_party/HIDMaestro).

The adapter has not been built in this workspace yet. The Android UI and
Windows companion app are also not built yet.
