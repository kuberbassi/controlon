# Windows gamepad bridge

`HidMaestroPadHost` creates and owns one virtual gamepad per reserved player
slot. The default profile is `xbox-360-wired`, which presents an XInput pad to
Steam and many PC games. A different HIDMaestro profile can be selected at
construction when the companion UI exposes that choice.

The transport should call `Initialize` once, then for each authenticated phone:

1. `ConnectPlayer(slot, stablePhoneKey)` after the phone has been assigned a
   player slot.
2. `Submit(slot, frame)` for that phone's complete current state.
3. Subscribe to `RumbleReceived`; forward the event's player slot and motor
   values through the matching authenticated phone session.
4. `DisconnectPlayer(slot)` when the phone disconnects. This submits a neutral
   frame before removing the virtual device.

Each controller subscribes to its own HIDMaestro output events. XInput rumble
is decoded from its output packet; decoded HID reports can provide the named
`leftMotor` and `rightMotor` fields. Callbacks include their player slot, so the
network layer does not infer phone ownership from connection order.

The project references HIDMaestro source under `../third_party`. Follow its
build instructions first; its SDK project embeds compiled native driver
payloads and cannot build from a source-only checkout without those assets.
