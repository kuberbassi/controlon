# ControlON local controller protocol (CON1 v1)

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

Each `Input` frame contains the complete current controller state, including
neutral state when all controls are released. The Android client sends an input
frame when the state changes and a heartbeat while idle. The host heartbeat
deadline releases the virtual pad before marking the phone disconnected; this
send behavior is not a measured end-to-end latency figure.

## Implementation status

The Windows host and Android client implement the CON1 TCP handshake, encrypted
framed messages, first-time pairing and persistent device identity. The host
protects paired-phone secrets with Windows DPAPI; Android stores its device
secret through Android Keystore. UDP discovery is a separate local-network
request/response path and is not used to carry controller state.

The shared Rust core implements the session cipher, message codec, peer
validation and four-slot router. The Windows host routes accepted input to the
ViGEm bridge and sends each bridge rumble event to the phone session owning that
slot. Android converts received rumble values to phone vibration. Rust tests
cover protocol and router behavior in process; they do not replace a real
phone-to-PC gameplay check.

The phone sends an input frame when its complete gamepad state changes and
sends a heartbeat while idle. A closed or expired session causes the host to
release that virtual controller's inputs while keeping the paired slot
reserved. The app currently reports the disconnect; it does not silently retry
the connection in the background.

No end-to-end latency benchmark is published. The phone's input cadence must
not be presented as a measured latency result.
