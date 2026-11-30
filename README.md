<div align="center">
  <img src="site/logo.svg" alt="ControlON" width="96" />
  <h1>ControlON</h1>
  <p><strong>Turn Android phones into native Xbox controllers for Windows over local Wi-Fi.</strong></p>
  <p><a href="https://controlon.kuberbassi.com/">Website</a> | <a href="https://github.com/kuberbassi/controlon/releases/latest">Latest release</a></p>
</div>

## Four players, one PC

Each phone gets its own player assignment and virtual XInput controller. Inputs and game vibration stay on the matching connection.

| Player | Phone input | Windows gamepad |
|---|---|---|
| 1 | Android phone | XInput controller 1 |
| 2 | Android phone | XInput controller 2 |
| 3 | Android phone | XInput controller 3 |
| 4 | Android phone | XInput controller 4 |

## Features

- **Native XInput** through ViGEmBus for Windows games, Steam, and emulators.
- **Responsive controls** with a custom touch layout, analog sticks, gyro aim, and tilt steering.
- **Real-time rumble** streamed from compatible games back to the phone.
- **Encrypted local transport** using CON1 framing and per-session AES-GCM.
- **Quick pairing** through QR code scanning or local network discovery.
- **Automatic updates** for the Windows companion and Android app.

## Quick start

1. Install the [ViGEmBus 1.22.0 driver](https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe) on Windows. ViGEmBus is a separate prerequisite and is not included in the ControlON installer. Its upstream project is archived and no longer maintained.
2. Download and run the [Windows installer](https://github.com/kuberbassi/controlon/releases/latest).
3. Install the Android APK from the same release.
4. Connect both devices to the same Wi-Fi network, then pair by QR code or discovery.

## Project layout

| Component | Implementation |
|---|---|
| Android controller | Kotlin, custom Canvas pad, Android sensors, JNI |
| Shared protocol | Rust `controlon-core`, CON1 framing, AES-256-GCM |
| Windows companion | Tauri v2, Rust host, ViGEm virtual gamepad bridge |
| Landing page | TypeScript, GitHub Releases API, GitHub Actions |

## Build

From the repository root in PowerShell:

```powershell
# Windows installer
npm.cmd run desktop:build

# Android release APK
Set-Location android
.\gradlew.bat assembleRelease
```

See [docs/BUILDING.md](docs/BUILDING.md) for signing, prerequisites, and workflow details.
