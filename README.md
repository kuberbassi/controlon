<div align="center">
  <img src="site/logo.svg" alt="ControlON" width="96" />
  <h1>ControlON</h1>
  <p><strong>Turn Android phones into virtual Xbox controllers Windows games recognize over local Wi-Fi.</strong></p>
  <p><a href="https://controlon.kuberbassi.com/">Website</a> | <a href="https://github.com/kuberbassi/controlon/releases/latest">Latest release</a></p>
</div>

## Android input becomes a Windows gamepad

ControlON carries touch and motion input from Android to a Windows virtual
Xbox 360 controller. The phone and PC share the Rust `controlon-core` protocol;
the Windows host forwards each authenticated player's state to ViGEmBus, which
exposes an XInput device to games.

```mermaid
flowchart LR
  A[Android touch and motion] --> B[Shared Rust core · CON1]
  B <-->|Encrypted local Wi-Fi session| C[Windows host]
  C --> D[ViGEmBus virtual XInput pad]
  D --> E[Windows game]
  E -. rumble .-> D
  D -. per-player feedback .-> C
  C -. encrypted response .-> B
  B -. vibration .-> A
```

The network path uses TCP for controller sessions and UDP for local host
discovery. Session payloads use directional AES-256-GCM keys. ControlON does
not route controller traffic through a cloud service. Input latency depends on
the phone, Wi-Fi conditions, host and game; no representative end-to-end
latency benchmark is published yet.

## Input and feedback pipeline

The Android controller samples touch and optional motion input into a gamepad state. A paired session carries framed state over encrypted TCP to the Windows host; local UDP discovery helps find a host. The host maps each connected player to a ViGEm virtual controller, and compatible game rumble travels back to that player's phone. Heartbeat expiry or disconnect releases held inputs. The separate ViGEmBus driver remains a prerequisite.

The Rust protocol has automated tests (`cargo test --manifest-path controlon-core/Cargo.toml --offline` when dependencies are available). A build or protocol test does not replace testing with real phones, a host, a game and the driver; latency and device compatibility should be measured on the intended setup.

## Four players, one PC

Each phone gets its own player assignment and virtual XInput controller. Inputs and game vibration stay on the matching connection.

| Player | Phone input | Windows gamepad |
|---|---|---|
| 1 | Android phone | XInput controller 1 |
| 2 | Android phone | XInput controller 2 |
| 3 | Android phone | XInput controller 3 |
| 4 | Android phone | XInput controller 4 |

Pairing binds a phone identity to a stable player slot. Reconnecting phones in
a different order does not swap players. A disconnect or expired heartbeat
releases that controller's held inputs while preserving its pairing.

## Features

- **Virtual XInput** through ViGEmBus for Windows games, Steam, and emulators.
- **Responsive controls** with a custom touch layout, analog sticks, gyro aim, and tilt steering.
- **Real-time rumble** streamed from compatible games back to the phone.
- **Encrypted local transport** using CON1 framing and per-session AES-GCM.
- **Quick pairing** through QR code scanning or local network discovery.
- **Automatic updates** for the Windows companion and Android app.

Android touch controls produce a complete gamepad state: button bits, four
signed stick axes and two trigger values. Optional gyro aim or tilt steering is
combined with the selected stick, passed through its deadzone and response
curve, clamped to the gamepad range and sent to the Windows host. Game rumble
travels back through the same player's encrypted session and is translated to
Android vibration.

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

For implementation details, see [ARCHITECTURE.md](docs/ARCHITECTURE.md) and
[PROTOCOL.md](docs/PROTOCOL.md).

## Project structure

| Folder | Purpose |
| --- | --- |
| `android/` | Android controller app |
| `android-native/` | Android Rust JNI bridge |
| `controlon-core/` | Shared Rust protocol and controller logic |
| `src-tauri/` | Windows companion host |
| `design/` | Desktop interface |
| `windows/` | .NET ViGEm bridge |
| `site/` | Project website |
| `docs/` | Architecture, protocol, build, release and security documentation |
| `scripts/` | Build and release utilities |
| `.github/workflows/` | Automated checks and releases |

GitHub Actions writes new installers to the ignored `release-assets/` directory.
Local historical artifacts can be kept under `artifacts/archive/`.



Copyright © 2026 Kuber Bassi. Original project source code is licensed under the [GNU General Public License v3.0 only](LICENSE). Third-party components and assets retain their own licenses and notices.


## Code signing policy

See [CODE_SIGNING_POLICY.md](docs/CODE_SIGNING_POLICY.md) for signing status, team roles, privacy policy, and verification details. Windows installers are currently unsigned and verified with SHA-256 checksums and GitHub Artifact Attestations (free SignPath Foundation signing deferred until broader community visibility).
