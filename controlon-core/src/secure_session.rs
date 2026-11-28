//! Authenticated per-connection framing shared by the Windows host and Android
//! client through the C ABI. Pairing and device-secret storage belong to the
//! application layer; this module accepts only an already-authenticated secret.

use ring::{
    aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM},
    hkdf::{self, HKDF_SHA256},
};

pub const MAX_PLAINTEXT_BYTES: usize = 16 * 1024;
const SEQUENCE_BYTES: usize = 8;
const TAG_BYTES: usize = 16;
const PREFIX_BYTES: usize = SEQUENCE_BYTES + TAG_BYTES;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionError {
    InvalidInput,
    InvalidPacket,
    AuthenticationFailed,
    WrongSequence,
    SequenceExhausted,
    MessageTooLarge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionRole {
    Host,
    Phone,
}

/// Derive the long-lived per-phone authentication key from the one-time
/// pairing secret. Store this key in the OS credential store on the host and
/// Android Keystore on the phone; do not serialize it in a plaintext pairing
/// snapshot.
pub fn derive_device_secret(
    pairing_secret: &[u8; 32],
    phone_id: &[u8; 16],
) -> Result<[u8; 32], SessionError> {
    let extracted = hkdf::Salt::new(HKDF_SHA256, phone_id).extract(pairing_secret);
    derive_key(&extracted, b"ControlON/device/v1")
}

pub struct SessionCipher {
    send_key: LessSafeKey,
    receive_key: LessSafeKey,
    send_sequence: u64,
    receive_sequence: u64,
}

impl SessionCipher {
    /// Derive independent host→phone and phone→host AES-256-GCM keys from a
    /// 256-bit paired-device secret and fresh connection nonces.
    pub fn new(
        master_secret: &[u8; 32],
        host_nonce: &[u8; 32],
        phone_nonce: &[u8; 32],
        phone: &[u8; 16],
        role: SessionRole,
    ) -> Result<Self, SessionError> {
        let mut salt = [0u8; 80];
        salt[..32].copy_from_slice(host_nonce);
        salt[32..64].copy_from_slice(phone_nonce);
        salt[64..].copy_from_slice(phone);
        let extracted = hkdf::Salt::new(HKDF_SHA256, &salt).extract(master_secret);

        let host_to_phone = derive_key(&extracted, b"ControlON/session/v1/host-to-phone")?;
        let phone_to_host = derive_key(&extracted, b"ControlON/session/v1/phone-to-host")?;

        let (send, receive) = match role {
            SessionRole::Host => (host_to_phone, phone_to_host),
            SessionRole::Phone => (phone_to_host, host_to_phone),
        };
        Ok(Self {
            send_key: LessSafeKey::new(
                UnboundKey::new(&AES_256_GCM, &send).map_err(|_| SessionError::InvalidInput)?,
            ),
            receive_key: LessSafeKey::new(
                UnboundKey::new(&AES_256_GCM, &receive).map_err(|_| SessionError::InvalidInput)?,
            ),
            send_sequence: 0,
            receive_sequence: 0,
        })
    }

    /// Seal one frame. The packet is `sequence:u64-be || ciphertext || tag`.
    /// The sequence bytes are authenticated as associated data and the key is
    /// unique to this connection and direction.
    pub fn seal(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, SessionError> {
        if plaintext.len() > MAX_PLAINTEXT_BYTES {
            return Err(SessionError::MessageTooLarge);
        }
        let sequence = self.send_sequence;
        let next = sequence
            .checked_add(1)
            .ok_or(SessionError::SequenceExhausted)?;
        let sequence_bytes = sequence.to_be_bytes();
        let mut ciphertext = plaintext.to_vec();
        self.send_key
            .seal_in_place_append_tag(
                nonce_for(sequence),
                Aad::from(&sequence_bytes),
                &mut ciphertext,
            )
            .map_err(|_| SessionError::AuthenticationFailed)?;

        let mut packet = Vec::with_capacity(PREFIX_BYTES + plaintext.len());
        packet.extend_from_slice(&sequence_bytes);
        packet.extend_from_slice(&ciphertext);
        self.send_sequence = next;
        Ok(packet)
    }

    /// Open one ordered frame. Replayed, skipped, reordered, or modified
    /// packets are rejected and do not advance the receive sequence.
    pub fn open(&mut self, packet: &[u8]) -> Result<Vec<u8>, SessionError> {
        if packet.len() < PREFIX_BYTES {
            return Err(SessionError::InvalidPacket);
        }
        let mut sequence_bytes = [0u8; SEQUENCE_BYTES];
        sequence_bytes.copy_from_slice(&packet[..SEQUENCE_BYTES]);
        let sequence = u64::from_be_bytes(sequence_bytes);
        if sequence != self.receive_sequence {
            return Err(SessionError::WrongSequence);
        }
        let next = sequence
            .checked_add(1)
            .ok_or(SessionError::SequenceExhausted)?;
        if packet.len() - PREFIX_BYTES > MAX_PLAINTEXT_BYTES {
            return Err(SessionError::MessageTooLarge);
        }
        let mut ciphertext = packet[SEQUENCE_BYTES..].to_vec();
        let plaintext = self
            .receive_key
            .open_in_place(
                nonce_for(sequence),
                Aad::from(&sequence_bytes),
                &mut ciphertext,
            )
            .map_err(|_| SessionError::AuthenticationFailed)?
            .to_vec();
        self.receive_sequence = next;
        Ok(plaintext)
    }

    pub fn next_send_sequence(&self) -> u64 {
        self.send_sequence
    }

    pub fn next_receive_sequence(&self) -> u64 {
        self.receive_sequence
    }
}

fn derive_key(prk: &hkdf::Prk, label: &'static [u8]) -> Result<[u8; 32], SessionError> {
    let info = [label];
    let okm = prk
        .expand(&info, KeyLength)
        .map_err(|_| SessionError::InvalidInput)?;
    let mut key = [0u8; 32];
    okm.fill(&mut key).map_err(|_| SessionError::InvalidInput)?;
    Ok(key)
}

struct KeyLength;

impl hkdf::KeyType for KeyLength {
    fn len(&self) -> usize {
        32
    }
}

fn nonce_for(sequence: u64) -> Nonce {
    let mut nonce = [0u8; 12];
    nonce[4..].copy_from_slice(&sequence.to_be_bytes());
    Nonce::assume_unique_for_key(nonce)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paired_sessions() -> (SessionCipher, SessionCipher) {
        let secret = [0xA5; 32];
        let host_nonce = [0x13; 32];
        let phone_nonce = [0x57; 32];
        let phone = [0xC2; 16];
        (
            SessionCipher::new(
                &secret,
                &host_nonce,
                &phone_nonce,
                &phone,
                SessionRole::Host,
            )
            .unwrap(),
            SessionCipher::new(
                &secret,
                &host_nonce,
                &phone_nonce,
                &phone,
                SessionRole::Phone,
            )
            .unwrap(),
        )
    }

    #[test]
    fn host_and_phone_exchange_encrypted_frames_both_directions() {
        let (mut host, mut phone) = paired_sessions();
        let outbound = host.seal(b"host rumble to phone two").unwrap();
        assert_eq!(phone.open(&outbound).unwrap(), b"host rumble to phone two");
        let response = phone.seal(b"phone two input").unwrap();
        assert_eq!(host.open(&response).unwrap(), b"phone two input");
    }

    #[test]
    fn tampered_and_replayed_frames_are_rejected_without_advancing_state() {
        let (mut host, mut phone) = paired_sessions();
        let packet = host.seal(b"input").unwrap();
        let mut tampered = packet.clone();
        *tampered.last_mut().unwrap() ^= 0x80;
        assert_eq!(
            phone.open(&tampered),
            Err(SessionError::AuthenticationFailed)
        );
        assert_eq!(phone.next_receive_sequence(), 0);
        assert_eq!(phone.open(&packet).unwrap(), b"input");
        assert_eq!(phone.open(&packet), Err(SessionError::WrongSequence));
    }

    #[test]
    fn different_phone_ids_and_secrets_cannot_open_another_sessions_frames() {
        let (mut host, _) = paired_sessions();
        let packet = host.seal(b"player one").unwrap();
        let mut other = SessionCipher::new(
            &[0xA5; 32],
            &[0x13; 32],
            &[0x57; 32],
            &[0xC3; 16],
            SessionRole::Phone,
        )
        .unwrap();
        assert_eq!(other.open(&packet), Err(SessionError::AuthenticationFailed));
    }

    #[test]
    fn oversized_payloads_are_rejected() {
        let (mut host, _) = paired_sessions();
        let too_large = vec![0; MAX_PLAINTEXT_BYTES + 1];
        assert_eq!(host.seal(&too_large), Err(SessionError::MessageTooLarge));
        assert_eq!(host.next_send_sequence(), 0);
    }

    #[test]
    fn pairing_secret_derives_a_stable_phone_specific_authentication_key() {
        let pairing_secret = [0x4D; 32];
        let phone_one = [0x71; 16];
        let phone_two = [0x72; 16];
        let one_first = derive_device_secret(&pairing_secret, &phone_one).unwrap();
        let one_again = derive_device_secret(&pairing_secret, &phone_one).unwrap();
        let two = derive_device_secret(&pairing_secret, &phone_two).unwrap();
        assert_eq!(one_first, one_again);
        assert_ne!(one_first, two);
        assert_ne!(
            one_first,
            derive_device_secret(&[0x4E; 32], &phone_one).unwrap()
        );
    }
}
