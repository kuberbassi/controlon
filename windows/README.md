# Windows ViGEm host

`ViGEmPadHost` owns one ViGEmBus Xbox 360 virtual controller per player slot.
The host calls `Initialize` once, then for each authenticated phone:

1. `ConnectPlayer(slot, stablePhoneKey)` after assigning its player slot.
2. `Submit(slot, frame)` with the phone's complete current controller state.
3. Forward `RumbleReceived` values only to the phone assigned to that slot.
4. Call `DisconnectPlayer(slot)` when the phone disconnects; the helper releases
   the virtual controller state before removing the device.

The .NET helper process is named `ControlON.ViGEmHost.exe`. It exchanges the
existing local bridge messages with the Tauri host and uses
`Nefarius.ViGEm.Client` to talk to ViGEmBus. Install the ViGEmBus driver
separately; see [`../docs/THIRD_PARTY.md`](../docs/THIRD_PARTY.md) for notices.
