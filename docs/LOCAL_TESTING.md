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

## Motion and vibration tuning

- Select Gyro aim and load the Balanced preset. Calibrate with the phone
  resting on a stable surface. Check that the right stick returns to neutral
  at rest, including when the phone is held at different angles.
- Make slow aiming movements, then fast turns. Try Precision for smaller
  movements or Fast for quicker turns. Adjust game stick deadzone compensation
  until the game responds to small movements without jumping. Enable LT-held
  gyro aim if repositioning the phone causes unwanted camera movement.
- Select tilt steering, recenter in a comfortable position, and verify that
  small tilts are neutral and larger tilts reach full left/right travel.
- Enable precision triggers and verify that the complete analog range is
  usable. Slide off a face button and check that it releases.
- Compare light, strong, short, and sustained game vibration. The motor-blend
  and boost settings should affect game rumble independently of touch feedback.
  A held motor effect should continue until the game releases it. Disconnect
  during an effect and verify that the phone stops vibrating.

Use the updated Windows host and Android client together for sustained rumble.
The host refreshes active motor states and the phone stops an effect when it
has received no refresh for 1.5 seconds. Older hosts may send only a single
motor update for a sustained effect.

For latency, record the phone model, PC, Wi-Fi access point and measurement
method. Do not infer end-to-end latency from the input send cadence or a core
test; publish a figure only with repeatable measurements and their conditions.

Do not publish a release until the owner has completed the gameplay checks.
