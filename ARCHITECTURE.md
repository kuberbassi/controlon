# ControlON controller replacement

ControlON is an independent Android + Windows game-controller app. Scope is
the controller part of Monect PC Remote: touchscreen gamepads for Steam and
retro games, with gyro aim/steering and independent haptics for multiple
phones. Remote desktop, file transfer, and media casting are out of scope.

The Controla release repository contains binaries, not its proprietary app
source; this project does not reuse or claim that source. HIDMaestro is vendored
under `third_party/HIDMaestro` and retains its own license and third-party
notices.

## Correctness targets

- Each paired phone has a stable identity and reserved player slot.
- Two active phones always drive distinct virtual gamepads.
- Reconnection restores the same assignment even if players reconnect in a
  different order.
- A second live session claiming the same phone identity is rejected.
- Rumble from a virtual gamepad goes only to the phone assigned to that slot.
- Disconnect and missed heartbeat send a neutral state so buttons cannot stick.
- The companion exposes player name, connection state, and last-seen time for
  diagnosis.

## Architecture

- **Rust core:** stable phone-to-slot pairing, ordered input frames, stale-frame
  rejection, heartbeat expiry, slot status, per-slot rumble routing, shared
  AES-GCM framing, and host/phone session state machines.
- **Windows companion:** pairing/discovery and a HIDMaestro adapter that owns
  one `HMController` per paired player slot.
- **Android clients:** customizable touch layouts, gyro aim/steering, deadzone
  and sensitivity controls, and vibration output.
- **Transport:** implement the handshake and frame contract in `PROTOCOL.md`,
  plus local-network discovery, before phone input is accepted.

## Current slice

`controlon-core` implements and tests the input ownership rules, including
pairing snapshots for restoring player slots after a host restart. Host-wide
session IDs reject cross-phone mix-ups as well as delayed frames or disconnects
from an older socket. Heartbeat counters are independent per live session and
replayed counters do not refresh that phone's timeout.
The host and phone peer helpers authenticate Hello, route input and heartbeat,
and encrypt per-slot rumble; a two-phone test exercises separate authenticated
sessions end to end in-process.
`windows/HidMaestroPadHost.cs` creates one HIDMaestro controller per slot,
submits normalized axes/buttons, releases state before disposal, and tags
rumble callbacks with the originating slot. The secure network transport and
Android client still need to connect these layers.

## Remaining build stages

1. Secure pairing and local-network discovery with persistent device identity.
2. Windows companion runtime, tray/startup behavior, and HIDMaestro connection.
3. Android gamepad client with per-player identity and vibration mapping.
4. Gyro steering/aim, editable layouts, and per-game control presets.
5. GitHub releases for the companion and its matching Rust core, with verified
   automatic updates. The project repository has not been created yet.
6. End-to-end checks with two phones, Steam, and representative retro
   emulators.

The current environment has Rust but does not have Flutter or .NET installed.
The Android and HIDMaestro adapter layers cannot be built here until those
toolchains are available.
