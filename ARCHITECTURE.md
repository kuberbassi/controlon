# ControlON architecture

ControlON turns Android phones into Windows virtual Xbox 360 (XInput)
controllers over a local Wi-Fi network. The Windows game reads a standard
gamepad state; phone-specific touch and motion details stay on the Android
side.

## End-to-end path

```mermaid
flowchart LR
  subgraph Phone[Android phone]
    Touch[Touch gamepad]
    Motion[Gyroscope or rotation sensor]
    State[Normalized gamepad state]
    Touch --> State
    Motion --> State
    Haptics[Phone vibration]
  end
  subgraph PC[Windows PC]
    Host[ControlON host]
    Core[Shared Rust core · CON1]
    Bridge[ViGEm bridge]
    Driver[ViGEmBus]
    Game[Windows game]
    Host --> Core --> Bridge --> Driver --> Game
  end
  State -->|TCP · per-session AES-256-GCM| Core
  Game -. vibration .-> Driver
  Driver -. rumble event .-> Bridge
  Bridge -. slot-routed rumble .-> Core
  Core -. encrypted feedback .-> Haptics
```

Local UDP discovery helps a phone find the host. After pairing, each phone
opens its own TCP session. The host authenticates the phone ID, looks up its
reserved player slot, and associates that session with one virtual controller.
The pairing secret is used to derive a device key on first connection; later
connections use the stored device key and fresh nonces to establish new
directional session keys.

## Components

- **Android app (`android/`):** Kotlin touch gamepad, settings, pairing and
  local discovery. JNI bindings call the shared Rust core for framing and
  encryption. Android Keystore protects the paired device secret.
- **Shared Rust core (`controlon-core/`):** CON1 message codec, AES-256-GCM
  sessions, authenticated peer state, input validation, stable four-slot
  ownership, heartbeat handling and per-slot rumble routing.
- **Windows companion (`src-tauri/`):** Tauri v2 desktop UI and Rust host for
  UDP discovery, TCP sessions, pairing codes, DPAPI-protected phone secrets,
  player assignment and bridge lifecycle.
- **ViGEm bridge (`windows/ControlON.ViGEmHost/`):** .NET helper creates one
  virtual Xbox 360 controller per assigned slot through ViGEmBus, forwards
  gamepad state and reports game rumble events to the host.

ViGEmBus is a separate Windows prerequisite. It is not bundled with ControlON;
its upstream project is archived. The helper communicates with the desktop host
over local IPC and does not change the CON1 wire protocol.

## Player isolation and reconnects

The router binds a paired phone identity to one of four slots. The slot is not
chosen by socket arrival order, so reconnecting players in a different order
preserves their assignments. Each accepted input frame updates only its
authenticated phone's slot. Rumble events carry the originating slot back
through the corresponding live session. When a connection closes or its
heartbeat expires, the host releases that slot's held controls but retains the
phone's pairing for reconnection.

## Sensor and control processing

Touch input is represented as buttons, four signed stick axes and two trigger
values. Stick movement is normalized to the unit circle, passed through the
configured deadzone and response curve, then converted to signed 16-bit axis
values. Gyro aim can target either stick; tilt steering uses device rotation
relative to a calibration baseline. Motion output is clamped to the same axis
range before it is combined with touch input. These controls are configurable
on the phone; actual feel depends on sensor quality and the selected tuning.

## Network behavior and limits

TCP carries one authenticated controller session per phone. UDP discovery is
limited to the local network. Input state is sent when it changes, while a
heartbeat keeps idle sessions alive. A lost or stale session is closed and its
virtual controller is returned to neutral; the app reports disconnection so
the user can reconnect. ControlON does not claim automatic reconnection in the
background.

The protocol protects session payloads with separate host-to-phone and
phone-to-host AES-256-GCM keys derived using HKDF-SHA256. Frame sequence checks
reject replayed, skipped or reordered packets. The implementation has no cloud
relay. Network conditions, device scheduling, USB/driver behavior and the game
all affect end-to-end responsiveness; no measured latency figure is published.

## Validation

The Rust core tests cover encrypted peer exchange, tampering, replay, stale
sessions, phone-to-slot ownership, reverse-order reconnects, timeout release
and independent rumble routes. Those tests verify core behavior, not physical
phone-to-PC gameplay, driver compatibility across all systems or measured
latency. See [docs/LOCAL_TESTING.md](docs/LOCAL_TESTING.md) for the device
checks that still matter before relying on a setup.
