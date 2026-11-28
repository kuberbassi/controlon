//! Authenticated host-side phone session state machine.
//!
//! Socket framing is kept outside this module. The caller passes one complete
//! encrypted packet at a time and writes returned encrypted packets unchanged.

use crate::{
    secure_session::{SessionCipher, SessionError, SessionRole},
    wire::{self, WireError, WireMessage},
    ControllerRouter, InputFrame, PhoneId, RoutedInput, RouterError, Rumble, SessionId, SlotId,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeerError {
    Session(SessionError),
    Wire(WireError),
    Router(RouterError),
    ExpectedHello,
    UnexpectedMessage,
    StaleRumbleRoute,
}

impl From<SessionError> for PeerError {
    fn from(value: SessionError) -> Self {
        Self::Session(value)
    }
}

impl From<WireError> for PeerError {
    fn from(value: WireError) -> Self {
        Self::Wire(value)
    }
}

impl From<RouterError> for PeerError {
    fn from(value: RouterError) -> Self {
        Self::Router(value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeerEvent {
    Input(RoutedInput),
    Heartbeat,
}

/// One authenticated phone bound to one stable player slot and a globally
/// unique live session ID.
pub struct HostPeer {
    phone: PhoneId,
    slot: SlotId,
    session: SessionId,
    cipher: SessionCipher,
}

impl HostPeer {
    /// Authenticate the first encrypted `Hello` and bind this socket to an
    /// already-paired phone. Pairing and secret storage belong to the host UI.
    pub fn accept(
        router: &mut ControllerRouter,
        phone: PhoneId,
        device_secret: &[u8; 32],
        host_nonce: &[u8; 32],
        phone_nonce: &[u8; 32],
        first_packet: &[u8],
        now_ms: u64,
    ) -> Result<(Self, Vec<u8>), PeerError> {
        Self::accept_with_pairing(
            router,
            phone,
            device_secret,
            host_nonce,
            phone_nonce,
            first_packet,
            now_ms,
            false,
        )
    }

    /// Accept a phone with the same handshake while reporting whether this
    /// socket completed the one-time first pairing.
    #[allow(clippy::too_many_arguments)]
    pub fn accept_with_pairing(
        router: &mut ControllerRouter,
        phone: PhoneId,
        device_secret: &[u8; 32],
        host_nonce: &[u8; 32],
        phone_nonce: &[u8; 32],
        first_packet: &[u8],
        now_ms: u64,
        newly_paired: bool,
    ) -> Result<(Self, Vec<u8>), PeerError> {
        let mut cipher = SessionCipher::new(
            device_secret,
            host_nonce,
            phone_nonce,
            &phone.0,
            SessionRole::Host,
        )?;
        let plaintext = cipher.open(first_packet)?;
        let WireMessage::Hello { display_name } = wire::decode(&plaintext)? else {
            return Err(PeerError::ExpectedHello);
        };

        router.rename(phone, display_name)?;
        let slot = router.slot_for(phone).ok_or(RouterError::PhoneNotPaired)?;
        let session = router.connect(phone, now_ms)?;
        let mut peer = Self {
            phone,
            slot,
            session,
            cipher,
        };
        let welcome = WireMessage::Welcome {
            slot,
            newly_paired,
            player_label: format!("Player {}", slot.index() + 1),
        };
        let welcome_packet = peer.seal_message(&welcome)?;
        Ok((peer, welcome_packet))
    }

    pub const fn phone(&self) -> PhoneId {
        self.phone
    }

    pub const fn slot(&self) -> SlotId {
        self.slot
    }

    pub const fn session(&self) -> SessionId {
        self.session
    }

    /// Authenticate and process one phone-originated message.
    pub fn receive(
        &mut self,
        router: &mut ControllerRouter,
        packet: &[u8],
        now_ms: u64,
    ) -> Result<PeerEvent, PeerError> {
        match wire::decode(&self.cipher.open(packet)?)? {
            WireMessage::Input(frame) => Ok(PeerEvent::Input(router.submit(
                self.phone,
                self.session,
                frame,
                now_ms,
            )?)),
            WireMessage::Heartbeat { counter } => {
                router.heartbeat(self.phone, self.session, counter, now_ms)?;
                Ok(PeerEvent::Heartbeat)
            }
            _ => Err(PeerError::UnexpectedMessage),
        }
    }

    /// Seal an input or heartbeat acknowledgement-free host message.
    pub fn send_rumble(
        &mut self,
        router: &mut ControllerRouter,
        rumble: Rumble,
    ) -> Result<Vec<u8>, PeerError> {
        let route = router
            .route_rumble(self.slot, rumble)
            .ok_or(PeerError::StaleRumbleRoute)?;
        if route.phone != self.phone || route.session != self.session {
            return Err(PeerError::StaleRumbleRoute);
        }
        self.seal_message(&WireMessage::Rumble(rumble))
    }

    /// Release this phone's gamepad. A stale peer cannot detach a newer socket.
    pub fn disconnect(self, router: &mut ControllerRouter) -> Option<RoutedInput> {
        router.detach(self.phone, self.session)
    }

    fn seal_message(&mut self, message: &WireMessage) -> Result<Vec<u8>, PeerError> {
        Ok(self.cipher.seal(&wire::encode(message)?)?)
    }
}

/// Phone-side cipher/message helper used by the Android transport and tests.
pub struct PhonePeer {
    phone: PhoneId,
    cipher: SessionCipher,
}

impl PhonePeer {
    pub fn new(
        phone: PhoneId,
        device_secret: &[u8; 32],
        host_nonce: &[u8; 32],
        phone_nonce: &[u8; 32],
    ) -> Result<Self, SessionError> {
        Ok(Self {
            phone,
            cipher: SessionCipher::new(
                device_secret,
                host_nonce,
                phone_nonce,
                &phone.0,
                SessionRole::Phone,
            )?,
        })
    }

    pub const fn phone(&self) -> PhoneId {
        self.phone
    }

    pub fn send_hello(&mut self, display_name: &str) -> Result<Vec<u8>, PeerError> {
        self.send_message(&WireMessage::Hello {
            display_name: display_name.to_owned(),
        })
    }

    pub fn send_input(&mut self, frame: InputFrame) -> Result<Vec<u8>, PeerError> {
        self.send_message(&WireMessage::Input(frame))
    }

    pub fn send_heartbeat(&mut self, counter: u32) -> Result<Vec<u8>, PeerError> {
        self.send_message(&WireMessage::Heartbeat { counter })
    }

    pub fn receive(&mut self, packet: &[u8]) -> Result<WireMessage, PeerError> {
        Ok(wire::decode(&self.cipher.open(packet)?)?)
    }

    fn send_message(&mut self, message: &WireMessage) -> Result<Vec<u8>, PeerError> {
        Ok(self.cipher.seal(&wire::encode(message)?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{buttons, GamepadState};

    #[test]
    fn simultaneous_phones_keep_input_and_rumble_on_their_own_authenticated_slots() {
        let phone_one = PhoneId([1; 16]);
        let phone_two = PhoneId([2; 16]);
        let secret_one = [11; 32];
        let secret_two = [22; 32];
        let host_nonce_one = [31; 32];
        let host_nonce_two = [32; 32];
        let phone_nonce_one = [41; 32];
        let phone_nonce_two = [42; 32];
        let mut router = ControllerRouter::default();
        router.pair(phone_one, "Phone One", None).unwrap();
        router.pair(phone_two, "Phone Two", None).unwrap();

        let mut phone_client_one =
            PhonePeer::new(phone_one, &secret_one, &host_nonce_one, &phone_nonce_one).unwrap();
        let mut phone_client_two =
            PhonePeer::new(phone_two, &secret_two, &host_nonce_two, &phone_nonce_two).unwrap();
        let (mut host_one, welcome_one) = HostPeer::accept(
            &mut router,
            phone_one,
            &secret_one,
            &host_nonce_one,
            &phone_nonce_one,
            &phone_client_one.send_hello("Phone One").unwrap(),
            1,
        )
        .unwrap();
        let (mut host_two, welcome_two) = HostPeer::accept(
            &mut router,
            phone_two,
            &secret_two,
            &host_nonce_two,
            &phone_nonce_two,
            &phone_client_two.send_hello("Phone Two").unwrap(),
            1,
        )
        .unwrap();
        assert_ne!(host_one.session(), host_two.session());
        assert_eq!(
            phone_client_one.receive(&welcome_one).unwrap(),
            WireMessage::Welcome {
                slot: host_one.slot(),
                newly_paired: false,
                player_label: "Player 1".into(),
            }
        );
        assert_eq!(
            phone_client_two.receive(&welcome_two).unwrap(),
            WireMessage::Welcome {
                slot: host_two.slot(),
                newly_paired: false,
                player_label: "Player 2".into(),
            }
        );

        let routed_one = host_one
            .receive(
                &mut router,
                &phone_client_one
                    .send_input(InputFrame {
                        sequence: 1,
                        state: GamepadState {
                            buttons: buttons::A,
                            ..GamepadState::NEUTRAL
                        },
                    })
                    .unwrap(),
                2,
            )
            .unwrap();
        let routed_two = host_two
            .receive(
                &mut router,
                &phone_client_two
                    .send_input(InputFrame {
                        sequence: 1,
                        state: GamepadState {
                            buttons: buttons::B,
                            ..GamepadState::NEUTRAL
                        },
                    })
                    .unwrap(),
                2,
            )
            .unwrap();
        let PeerEvent::Input(input_one) = routed_one else {
            panic!("expected player one's input");
        };
        let PeerEvent::Input(input_two) = routed_two else {
            panic!("expected player two's input");
        };
        assert_ne!(input_one.slot, input_two.slot);
        assert_eq!(input_one.state.buttons, buttons::A);
        assert_eq!(input_two.state.buttons, buttons::B);

        let rumble_one = host_one
            .send_rumble(
                &mut router,
                Rumble {
                    low_frequency: 1000,
                    high_frequency: 2000,
                },
            )
            .unwrap();
        let rumble_two = host_two
            .send_rumble(
                &mut router,
                Rumble {
                    low_frequency: 3000,
                    high_frequency: 4000,
                },
            )
            .unwrap();
        assert_eq!(
            phone_client_one.receive(&rumble_one).unwrap(),
            WireMessage::Rumble(Rumble {
                low_frequency: 1000,
                high_frequency: 2000,
            })
        );
        assert_eq!(
            phone_client_two.receive(&rumble_two).unwrap(),
            WireMessage::Rumble(Rumble {
                low_frequency: 3000,
                high_frequency: 4000,
            })
        );
    }
}
