<div align="center">
  <img src="src-tauri/icons/controlon-logo.svg" alt="ControlON Logo" width="88" height="88" />
  <h1>ControlON</h1>
  <p><strong>Turn your Android phone into a native Xbox 360 controller for Windows over local Wi-Fi — encrypted, low-latency, with real-time game rumble.</strong></p>
  <p><a href="https://controlon.kuberbassi.com/">Visit the ControlON website</a></p>
</div>

---

## How It Works

```text
┌─────────────────────┐      CON1 (AES-GCM / TCP)      ┌─────────────────────┐
│   Android App       │ ─────────────────────────────▶ │   Windows Host      │
│   Kotlin + JNI      │ ◀───────────────────────────── │   Rust + Tauri v2   │
│   90+ fps + Gyro    │        XInput Rumble           │   + ViGEmBus (.NET) │
└─────────────────────┘                                └─────────────────────┘
                                                                  │
                                                                  ▼
                                                       ┌─────────────────────┐
                                                       │  Xbox 360 Pad 0–3   │
                                                       │  Steam / Games      │
                                                       └─────────────────────┘
```

## Features

- **Native Xbox 360 (XInput)** via WHQL-signed **ViGEmBus** — works in Steam, Xbox app, emulators, and PC games without test-signing.
- **Real-Time Rumble Feedback** — dual-motor XInput vibration is captured from games and streamed back to your phone.
- **Encrypted LAN Transport (`CON1`)** — QR code pairing + UDP auto-discovery, per-session AES-GCM encryption, up to 4 players.
- **Gyro & Custom Controls** — gyroscope aim/steering, floating sticks, deadzone tuning, and drag-to-resize layout.
- **Auto-Updates** — Windows updater + forced Android release check so both sides stay in sync.

---

## Quick Start

1. **Install [ViGEmBus](https://github.com/nefarius/ViGEmBus/releases)** on Windows (one-time).
2. **Download & run** `ControlON-Windows-x64-setup.exe` from [Releases](https://github.com/kuberbassi/controlon/releases/latest).
3. **Install** `ControlON-Android.apk` on your phone.
4. **Connect** — tap your PC on local Wi-Fi or scan the QR code.

---

## Tech Stack

| Layer | Tech |
|---|---|
| **Android App** | Kotlin, Canvas Touch Pad, Gyroscope, `VibrationEffect`, JNI |
| **Core Protocol** | Rust (`controlon-core`), `CON1` binary framing, AES-256-GCM |
| **Windows Host** | Tauri v2, Rust, `Nefarius.ViGEm.Client` (.NET 10 bridge) |
| **Landing Page** | TypeScript + GitHub Releases API, deployed via GitHub Actions |

## Build

```powershell
# Windows Installer
npm.cmd run desktop:build

# Android Release APK
cd android && gradle assembleRelease
```
