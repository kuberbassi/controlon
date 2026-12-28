# Security

ControlON is designed for a local connection between a paired phone and the
Windows PC. It has no telemetry service.

## Core protections

- Each phone has a persistent random ID and a one-time pairing secret.
- The pairing secret derives a phone-specific key through HKDF-SHA256.
- Session packets use AES-256-GCM with separate keys in each direction.
- Ordered counters reject replayed, skipped, and reordered packets.
- Each phone has a stable player slot and a unique live session ID.
- A lost or expired connection releases its virtual gamepad to neutral.

## Device key storage

Windows stores paired-phone keys using DPAPI and Android protects pairing data
with Android Keystore. The network and pairing flow are documented in
[ARCHITECTURE.md](ARCHITECTURE.md) and [PROTOCOL.md](PROTOCOL.md).

For vulnerability reporting, follow the [security policy](../SECURITY.md).
