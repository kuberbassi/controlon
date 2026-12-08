# Local device testing

The Android client, Windows host, encrypted CON1 sessions, player routing,
ViGEm bridge and rumble feedback are implemented. Core tests exercise the
protocol and routing logic, but they do not establish that a particular
Windows/Android device pair works end to end. Use release or preview builds
from the same source revision for the physical-device checks below.

The Android APK is built at
`android/app/build/outputs/apk/release/app-release.apk`. The Windows installer
is built at `src-tauri/target/release/bundle/nsis/`.

## Gameplay and reconnect checks

- Pair two different phones and confirm their player slots remain separate.
- Press each phone's buttons, triggers, and sticks; only its assigned gamepad
  should move.
- Disconnect a phone while holding a button; its virtual pad must return to
  neutral while the other stays connected.
- Reconnect both phones in reverse order and check their player slots.
- Trigger each player's vibration and confirm it returns to the matching phone.
- Repeat in one Steam game and one retro emulator.
- Check tray startup, idle CPU use, latency, installation, update, and uninstall.

For latency, record the phone model, PC, Wi-Fi access point and measurement
method. Do not infer end-to-end latency from the input send cadence or a core
test; publish a figure only with repeatable measurements and their conditions.

Do not publish a release until the owner has completed the gameplay checks.
