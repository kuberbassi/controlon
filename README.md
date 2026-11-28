# ControlON

**Two phones. Two PC gamepads.**

```text
Phone 1  →  Player 1 / XInput 1  →  Game  →  vibration back to Phone 1
Phone 2  →  Player 2 / XInput 2  →  Game  →  vibration back to Phone 2
```

ControlON is a controller-only project for Android phones and Windows PCs. The
goal is simple: both phones should work as separate controllers in Steam games
and retro emulators.

## Status

**Early development.** The Rust core is built. The Android app, Windows runtime,
pairing flow, and network transport are still in progress.

[Project website](https://kuberbassi.github.io/controlon/) · [Local test plan](docs/LOCAL_TESTING.md)

| Part | Status |
|---|---|
| Rust input, pairing, and session core | Built and tested |
| HIDMaestro virtual gamepad adapter | Source added; Windows build not verified |
| Desktop interface concept | Ready to review in `design/` |
| Android app and live connections | Not built yet |

## Try the interface concept

Open [`design/controlon-ui-concept.html`](design/controlon-ui-concept.html).
It includes the desktop companion, dark mode, page dock, startup/tray settings,
GitHub update settings, and a gamepad test link. The values are examples; the
screen is not connected to the controller core yet.

## Build the Rust core

Clone the project with its gamepad backend:

```powershell
git clone --recurse-submodules https://github.com/kuberbassi/controlon.git
cd controlon
```

```powershell
cargo test --manifest-path controlon-core/Cargo.toml --offline
cargo build --manifest-path controlon-core/Cargo.toml --release --offline
```

For Android ARM64, install the Android NDK and Rust target first. See
[`docs/BUILDING.md`](docs/BUILDING.md).

## Project notes

- [Architecture](ARCHITECTURE.md)
- [Network protocol](PROTOCOL.md)
- [Security](docs/SECURITY.md)
- [Automatic updates](docs/UPDATES.md)
- [Test before release](docs/LOCAL_TESTING.md)
- [Build setup](docs/BUILDING.md)
- [Third-party code](docs/THIRD_PARTY.md)
- [License](LICENSE)

ControlON code is MIT licensed. HIDMaestro keeps its own license and notices in
[`third_party/HIDMaestro`](third_party/HIDMaestro).

[Test a controller in your browser](https://hardwaretester.com/gamepad)
