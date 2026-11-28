# ControlON

**Two phones. Two PC gamepads.**

```text
Phone 1 → Player 1 → Game → vibration back to Phone 1
Phone 2 → Player 2 → Game → vibration back to Phone 2
```

ControlON is a controller-only app for Android phones and Windows PCs. The aim
is to play Steam games and retro games with two phones as separate controllers.

## Where it is

- Rust core: built and tested.
- Android controller: Kotlin app and Rust security bridge build as an APK.
- Windows companion: Tauri window, tray, startup, and updater shell build.
- HIDMaestro bridge: builds against the vendored project.
- Live phone-to-PC connection and game input: still in progress.

The APK and installer are for local preview while the live connection is being
finished. Don't use them for gameplay yet.

## Build

See [Build](docs/BUILDING.md) for the Android and Windows commands.

## Notes

- [Architecture](ARCHITECTURE.md)
- [Protocol](PROTOCOL.md)
- [Updates](docs/UPDATES.md)
- [Build](docs/BUILDING.md)
- [Local test plan](docs/LOCAL_TESTING.md)
- [Third-party licenses](docs/THIRD_PARTY.md)
- [License](LICENSE)

[Test a controller in your browser](https://hardwaretester.com/gamepad)
