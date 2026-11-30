# ControlON architecture

ControlON turns Android phones into native Xbox 360 (XInput) controllers for
Windows over a local Wi-Fi network. Each phone gets a stable player slot, and
the host routes gamepad input and rumble feedback to the matching device.

## Components

- **Android app:** Kotlin touch controller, gyroscope aim/steering, haptics,
  pairing, and JNI bindings to the shared Rust core.
- **Rust core:** encrypted `CON1` framing, phone identity and player-slot
  ownership, input validation, heartbeats, and per-slot rumble routing.
- **Windows companion:** Tauri v2 desktop UI and Rust host for pairing,
  discovery, settings, and controller sessions.
- **ViGEm host:** a .NET 10 helper using `Nefarius.ViGEm.Client` to create one
  ViGEmBus Xbox 360 virtual controller per player slot and return rumble events.

## Runtime flow

1. The Windows host advertises itself on the local network and offers a QR code
   for secure pairing.
2. The Android app pairs once, stores its device identity, and sends encrypted
   controller frames over the `CON1` protocol.
3. The host assigns frames to a stable player slot and forwards them over its
   local helper connection to the ViGEm host.
4. ViGEmBus exposes the virtual controller to games. Rumble events travel back
   through the host to the phone's vibration motor.

The ViGEmBus driver is a separate Windows prerequisite. The ViGEm helper uses
local IPC and does not change the `CON1` wire protocol.

## Validation

The Rust core has unit and integration tests for pairing ownership, stale
frames, heartbeat expiry, and per-slot rumble. Android and Windows builds are
validated by their GitHub Actions workflows; device-level gyro and controller
feel should also be checked on a physical phone and representative games.
