# Test locally

The current APK and Windows installer are preview builds. Use them to check
that each app installs and opens. Phone pairing, PC input, XInput routing, and
game vibration are not connected yet, so don't test them in a game.

The Android APK is built at
`android/app/build/outputs/apk/release/app-release.apk`. The Windows installer
is built at `src-tauri/target/release/bundle/nsis/`.

## Before a gameplay test

- Pair two different phones and confirm their player slots remain separate.
- Press each phone's buttons, triggers, and sticks; only its assigned gamepad
  should move.
- Disconnect a phone while holding a button; its virtual pad must return to
  neutral while the other stays connected.
- Reconnect both phones in reverse order and check their player slots.
- Trigger each player's vibration and confirm it returns to the matching phone.
- Repeat in one Steam game and one retro emulator.
- Check tray startup, idle CPU use, latency, installation, update, and uninstall.

Do not publish a release until the owner has completed the gameplay checks.
