# ControlON local controller protocol (v1 draft)

This protocol is local-network only. The host must accept controller input only
after authenticating the phone and must bind one live session to one stable
phone ID. A TCP socket is used per phone; the PC's player slot is assigned from
the paired identity, never from accept order.

## Pairing and identity

- A phone ID is 16 random bytes generated once and persisted on the phone.
- A new phone is paired with a 32-byte random, one-time pairing secret shown by
  the PC as a QR code. The secret is entered out of band and is never sent in
  plaintext over the socket.
- The phone derives its long-lived device secret as
  `HKDF-Expand(HKDF-Extract(phone_id, pairing_secret),
  "ControlON/device/v1", 32)`. The PC derives and stores the same value when
  first pairing succeeds. The one-time pairing secret is then consumed.
- The PC persists phone ID, player slot, friendly name, and device secret. On
  Windows, the secret file must be protected with DPAPI and restricted to the
  current user. The Android client stores its key through Android Keystore.

## Connection handshake

1. PC sends the 4-byte ASCII magic `CON1` followed by a fresh 32-byte host
   nonce.
2. Phone sends the 16-byte phone ID, one mode byte (`0` paired device secret,
   `1` first-pair secret), a fresh 32-byte phone nonce, then one encrypted
   `Hello` frame. For mode 0 the host looks up that phone ID; for mode 1 it uses
   the active one-time pairing secret.
3. Both sides derive connection-specific directional keys from the secret and
   `host_nonce || phone_nonce || phone_id`:
   - `ControlON/session/v1/host-to-phone`
   - `ControlON/session/v1/phone-to-host`
4. Host authenticates and validates `Hello`, reserves a player slot, then sends
   encrypted `Welcome`. A successful first-pair welcome causes the phone to
   replace the one-time pairing secret with its derived device secret.

Each `Hello` and subsequent frame is prefixed on TCP by a 4-byte big-endian
length. The length excludes the prefix and is at most 16,408 bytes.

## Encrypted frames

`controlon-core::secure_session` and its C ABI implement the frame cipher:

- HKDF-SHA256 extract with the connection salt above.
- Independent AES-256-GCM keys for each direction.
- Packet bytes: `sequence:u64-be || ciphertext || tag:16 bytes`.
- Nonce: four zero bytes followed by `sequence:u64-be`; using distinct
  direction keys prevents cross-direction nonce reuse.
- Associated data: the 8 sequence bytes.
- Sequence starts at zero and must increase exactly by one. Duplicate,
  skipped, reordered, tampered, and oversized frames are rejected.
- Ciphertext cannot exceed 16 KiB of plaintext plus the 24-byte sequence/tag
  overhead.

## Message payloads

All multi-byte values are big-endian. Unknown message types or incorrect
payload lengths close the connection.

| Type | Payload | Purpose |
|---|---|---|
| `0x01 Hello` | protocol version `u8`, UTF-8 name length `u8`, name bytes | First authenticated phone message |
| `0x02 Input` | input sequence `u32`, buttons `u32`, four axes `i16`, two triggers `u16` | Full current gamepad state |
| `0x03 Heartbeat` | monotonic phone counter `u32` | Keeps a connected idle controller alive |
| `0x81 Welcome` | slot `u8`, paired flag `u8`, player label length `u8`, label bytes | Host confirms distinct player assignment |
| `0x82 Rumble` | low-frequency motor `u16`, high-frequency motor `u16` | Per-slot game vibration sent to its owning phone |
| `0xFF Reject` | error code `u8` | Pairing/authentication/slot failure |

The mobile client should send complete input frames at a steady cadence (60 Hz
initial target), including neutral state. The host heartbeat deadline releases
the virtual pad before marking the phone disconnected.

## Delivery status

The Rust AES-GCM primitive, C ABI, wire codec, and host/phone peer state
machines are implemented. In-process tests cover two-phone input and rumble
routing, tampering, replay, and stale sessions. The TCP listener, pairing UI,
DPAPI store, and Android client do not yet implement this contract, so the app
is not yet an end-to-end encrypted controller.
