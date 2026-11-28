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

## Not finished

The network listener, pairing UI, and secret storage are not implemented. The
Windows app must protect device keys with DPAPI. The Android app must use
Android Keystore. The protocol is not end-to-end deployed yet; do not expose a
network listener or claim the app is secure until those pieces are connected
and verified.

Report security issues privately to the repository owner after the public
project repository is created.
