//! Platform-independent controller routing for ControlON.
//!
//! A host adapter owns one virtual gamepad per occupied slot. Phone identity
//! stays attached to that slot across input frames, so driver output such as
//! rumble can be sent back to the same phone. Network authentication and the
//! Android vibration API belong in their respective platform layers.

use std::collections::HashSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};

mod ffi;
pub mod peer;
pub mod secure_session;
pub mod wire;

pub const MAX_CONTROLLERS: usize = 4;

/// Stable identity assigned to a paired phone by the application layer.
/// Persist it on both devices. It identifies a phone but does not authenticate it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct PhoneId(pub [u8; 16]);

/// Zero-based virtual gamepad slot.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SlotId(u8);

impl SlotId {
    pub fn new(index: usize) -> Option<Self> {
        (index < MAX_CONTROLLERS).then_some(Self(index as u8))
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Unforgeable-in-process generation for one live phone connection. Include it
/// in every received frame and disconnect callback so delayed events from an
/// older socket cannot affect a newer session for the same paired phone.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SessionId(u64);

/// Normalized gamepad state. Axes use the full signed 16-bit range;
/// triggers use 0..=u16::MAX. Button meanings are defined in `buttons`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GamepadState {
    pub buttons: u32,
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
    pub left_trigger: u16,
    pub right_trigger: u16,
}

impl GamepadState {
    pub const NEUTRAL: Self = Self {
        buttons: 0,
        left_x: 0,
        left_y: 0,
        right_x: 0,
        right_y: 0,
        left_trigger: 0,
        right_trigger: 0,
    };

    pub const fn is_neutral(self) -> bool {
        self.buttons == 0
            && self.left_x == 0
            && self.left_y == 0
            && self.right_x == 0
            && self.right_y == 0
            && self.left_trigger == 0
            && self.right_trigger == 0
    }
}

pub mod buttons {
    pub const A: u32 = 1 << 0;
    pub const B: u32 = 1 << 1;
    pub const X: u32 = 1 << 2;
    pub const Y: u32 = 1 << 3;
    pub const LEFT_BUMPER: u32 = 1 << 4;
    pub const RIGHT_BUMPER: u32 = 1 << 5;
    pub const BACK: u32 = 1 << 6;
    pub const START: u32 = 1 << 7;
    pub const LEFT_STICK: u32 = 1 << 8;
    pub const RIGHT_STICK: u32 = 1 << 9;
    pub const GUIDE: u32 = 1 << 10;
    pub const DPAD_UP: u32 = 1 << 11;
    pub const DPAD_DOWN: u32 = 1 << 12;
    pub const DPAD_LEFT: u32 = 1 << 13;
    pub const DPAD_RIGHT: u32 = 1 << 14;
}

/// One phone's input update. Sequence numbers must increase for each phone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputFrame {
    pub sequence: u32,
    pub state: GamepadState,
}

/// The game's rumble request as surfaced by the Windows virtual controller.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rumble {
    pub low_frequency: u16,
    pub high_frequency: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RoutedInput {
    pub phone: PhoneId,
    pub slot: SlotId,
    pub session: SessionId,
    pub state: GamepadState,
    pub released: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RoutedRumble {
    pub phone: PhoneId,
    pub slot: SlotId,
    pub session: SessionId,
    pub rumble: Rumble,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouterError {
    NoFreeSlot,
    RequestedSlotBusy(SlotId),
    PhoneNotPaired,
    PhoneConnected,
    PhoneAlreadyConnected,
    PhoneBoundToDifferentSlot(SlotId),
    PhoneNotConnected,
    StaleSession,
    StaleSequence,
    StaleHeartbeat,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotStatus {
    pub slot: SlotId,
    pub phone: Option<PhoneId>,
    pub display_name: Option<String>,
    pub connected: bool,
    pub last_seen_ms: Option<u64>,
    pub accepted_frames: u64,
    pub rejected_frames: u64,
    pub rumble_packets: u64,
}

/// Portable pairing data. Persist this snapshot in the Windows companion's
/// per-user application data; never put authentication secrets in this file.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PairingRecord {
    pub slot: u8,
    pub phone: PhoneId,
    pub display_name: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PairingSnapshot {
    pub format_version: u16,
    pub pairings: Vec<PairingRecord>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PairingSnapshotError {
    UnsupportedVersion,
    InvalidSlot,
    DuplicatePhone,
    DuplicateSlot,
}

impl PairingSnapshot {
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

#[derive(Clone, Debug)]
struct Device {
    phone: PhoneId,
    display_name: String,
    accepted_frames: u64,
    rejected_frames: u64,
    rumble_packets: u64,
}

#[derive(Clone, Copy, Debug)]
struct Connection {
    session: SessionId,
    last_sequence: Option<u32>,
    last_heartbeat: Option<u32>,
    last_seen_ms: u64,
}

/// Owns the mapping between paired phones and virtual gamepad slots.
///
/// The caller supplies monotonic milliseconds from one host clock. Expiring a
/// phone or explicitly detaching it returns a neutral frame so the gamepad adapter
/// can release held buttons and avoid stuck inputs.
#[derive(Debug)]
pub struct ControllerRouter {
    slots: [Option<Device>; MAX_CONTROLLERS],
    connections: [Option<Connection>; MAX_CONTROLLERS],
    next_session_id: u64,
}

impl Default for ControllerRouter {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
            connections: [None; MAX_CONTROLLERS],
            next_session_id: 1,
        }
    }
}

impl ControllerRouter {
    pub fn snapshot(&self) -> PairingSnapshot {
        let pairings = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(slot, device)| {
                device.as_ref().map(|device| PairingRecord {
                    slot: slot as u8,
                    phone: device.phone,
                    display_name: device.display_name.clone(),
                })
            })
            .collect();
        PairingSnapshot {
            format_version: 1,
            pairings,
        }
    }

    pub fn from_snapshot(snapshot: PairingSnapshot) -> Result<Self, PairingSnapshotError> {
        if snapshot.format_version != 1 {
            return Err(PairingSnapshotError::UnsupportedVersion);
        }
        let mut router = Self::default();
        let mut phones = HashSet::new();
        let mut slots = HashSet::new();
        for record in snapshot.pairings {
            let slot = record.slot as usize;
            if SlotId::new(slot).is_none() {
                return Err(PairingSnapshotError::InvalidSlot);
            }
            if !phones.insert(record.phone) {
                return Err(PairingSnapshotError::DuplicatePhone);
            }
            if !slots.insert(slot) {
                return Err(PairingSnapshotError::DuplicateSlot);
            }
            router.slots[slot] = Some(Device {
                phone: record.phone,
                display_name: record.display_name,
                accepted_frames: 0,
                rejected_frames: 0,
                rumble_packets: 0,
            });
        }
        Ok(router)
    }

    /// Pair a phone to a stable player slot. Pairing reservations survive
    /// disconnects; call `forget` explicitly to release one.
    pub fn pair(
        &mut self,
        phone: PhoneId,
        display_name: impl Into<String>,
        requested_slot: Option<SlotId>,
    ) -> Result<SlotId, RouterError> {
        if let Some(index) = self.find_phone(phone) {
            if requested_slot.is_some_and(|slot| slot.index() != index) {
                return Err(RouterError::PhoneBoundToDifferentSlot(SlotId(index as u8)));
            }
            return Ok(SlotId(index as u8));
        }

        let index = match requested_slot {
            Some(slot) if self.slots[slot.index()].is_some() => {
                return Err(RouterError::RequestedSlotBusy(slot));
            }
            Some(slot) => slot.index(),
            None => self
                .slots
                .iter()
                .position(Option::is_none)
                .ok_or(RouterError::NoFreeSlot)?,
        };
        self.slots[index] = Some(Device {
            phone,
            display_name: display_name.into(),
            accepted_frames: 0,
            rejected_frames: 0,
            rumble_packets: 0,
        });
        Ok(SlotId(index as u8))
    }

    /// Connect a paired phone. Its original slot is restored even when phones
    /// reconnect in a different order.
    pub fn connect(&mut self, phone: PhoneId, now_ms: u64) -> Result<SessionId, RouterError> {
        let index = self.find_phone(phone).ok_or(RouterError::PhoneNotPaired)?;
        if self.connections[index].is_some() {
            return Err(RouterError::PhoneAlreadyConnected);
        }
        let session = SessionId(self.next_session_id);
        self.next_session_id = self.next_session_id.wrapping_add(1).max(1);
        self.connections[index] = Some(Connection {
            session,
            last_sequence: None,
            last_heartbeat: None,
            last_seen_ms: now_ms,
        });
        Ok(session)
    }

    /// Move an offline phone to another slot. An existing offline occupant is
    /// swapped atomically so assignments cannot be accidentally overwritten.
    pub fn reassign(&mut self, phone: PhoneId, target: SlotId) -> Result<(), RouterError> {
        let source = self.find_phone(phone).ok_or(RouterError::PhoneNotPaired)?;
        if source == target.index() {
            return Ok(());
        }
        if self.connections[source].is_some() || self.connections[target.index()].is_some() {
            return Err(RouterError::PhoneConnected);
        }
        self.slots.swap(source, target.index());
        Ok(())
    }

    pub fn forget(&mut self, phone: PhoneId) -> Result<(), RouterError> {
        let index = self.find_phone(phone).ok_or(RouterError::PhoneNotPaired)?;
        if self.connections[index].is_some() {
            return Err(RouterError::PhoneConnected);
        }
        self.slots[index] = None;
        Ok(())
    }

    pub fn rename(
        &mut self,
        phone: PhoneId,
        display_name: impl Into<String>,
    ) -> Result<(), RouterError> {
        let index = self.find_phone(phone).ok_or(RouterError::PhoneNotPaired)?;
        self.slots[index]
            .as_mut()
            .expect("slot was just found")
            .display_name = display_name.into();
        Ok(())
    }

    pub fn attach(
        &mut self,
        phone: PhoneId,
        requested_slot: Option<SlotId>,
        now_ms: u64,
    ) -> Result<SlotId, RouterError> {
        let default_index = requested_slot
            .map(SlotId::index)
            .or_else(|| self.slots.iter().position(Option::is_none))
            .unwrap_or(0);
        let slot = self.pair(
            phone,
            format!("Player {}", default_index + 1),
            requested_slot,
        )?;
        self.connect(phone, now_ms)?;
        Ok(slot)
    }

    pub fn submit(
        &mut self,
        phone: PhoneId,
        session: SessionId,
        frame: InputFrame,
        now_ms: u64,
    ) -> Result<RoutedInput, RouterError> {
        let index = self.find_phone(phone).ok_or(RouterError::PhoneNotPaired)?;
        let connection = self.connections[index]
            .as_mut()
            .ok_or(RouterError::PhoneNotConnected)?;
        if connection.session != session {
            self.slots[index]
                .as_mut()
                .expect("slot was just found")
                .rejected_frames += 1;
            return Err(RouterError::StaleSession);
        }
        if let Some(previous) = connection.last_sequence {
            if !sequence_is_newer(frame.sequence, previous) {
                self.slots[index]
                    .as_mut()
                    .expect("slot was just found")
                    .rejected_frames += 1;
                return Err(RouterError::StaleSequence);
            }
        }
        connection.last_sequence = Some(frame.sequence);
        connection.last_seen_ms = now_ms;
        let device = self.slots[index].as_mut().expect("slot was just found");
        device.accepted_frames += 1;

        Ok(RoutedInput {
            phone,
            slot: SlotId(index as u8),
            session,
            state: frame.state,
            released: false,
        })
    }

    /// Refresh an idle controller's lease. Input frames and heartbeats have
    /// independent counters, so a paused touch surface does not disconnect a
    /// phone and replayed heartbeat packets cannot keep an old session alive.
    pub fn heartbeat(
        &mut self,
        phone: PhoneId,
        session: SessionId,
        counter: u32,
        now_ms: u64,
    ) -> Result<(), RouterError> {
        let index = self.find_phone(phone).ok_or(RouterError::PhoneNotPaired)?;
        let connection = self.connections[index]
            .as_mut()
            .ok_or(RouterError::PhoneNotConnected)?;
        if connection.session != session {
            return Err(RouterError::StaleSession);
        }
        if connection
            .last_heartbeat
            .is_some_and(|previous| !sequence_is_newer(counter, previous))
        {
            return Err(RouterError::StaleHeartbeat);
        }
        connection.last_heartbeat = Some(counter);
        connection.last_seen_ms = now_ms;
        Ok(())
    }

    pub fn detach(&mut self, phone: PhoneId, session: SessionId) -> Option<RoutedInput> {
        let index = self.find_phone(phone)?;
        if self.connections[index]?.session != session {
            return None;
        }
        self.connections[index].take()?;
        Some(RoutedInput {
            phone,
            slot: SlotId(index as u8),
            session,
            state: GamepadState::NEUTRAL,
            released: true,
        })
    }

    /// Expire phones that have missed their heartbeat deadline.
    pub fn expire(&mut self, now_ms: u64, timeout: Duration) -> Vec<RoutedInput> {
        let timeout_ms = timeout.as_millis().min(u64::MAX as u128) as u64;
        let mut expired = Vec::new();
        for index in 0..MAX_CONTROLLERS {
            let timed_out = self.connections[index]
                .map(|connection| now_ms.saturating_sub(connection.last_seen_ms) >= timeout_ms)
                .unwrap_or(false);
            if timed_out {
                if let (Some(device), Some(connection)) =
                    (self.slots[index].as_ref(), self.connections[index].take())
                {
                    expired.push(RoutedInput {
                        phone: device.phone,
                        slot: SlotId(index as u8),
                        session: connection.session,
                        state: GamepadState::NEUTRAL,
                        released: true,
                    });
                }
            }
        }
        expired
    }

    /// Route a per-slot game rumble request back to the owning phone.
    pub fn route_rumble(&mut self, slot: SlotId, rumble: Rumble) -> Option<RoutedRumble> {
        let session = self.connections[slot.index()]?.session;
        let device = self.slots[slot.index()].as_mut()?;
        device.rumble_packets += 1;
        Some(RoutedRumble {
            phone: device.phone,
            slot,
            session,
            rumble,
        })
    }

    pub fn slot_for(&self, phone: PhoneId) -> Option<SlotId> {
        self.find_phone(phone).map(|index| SlotId(index as u8))
    }

    pub fn status(&self, slot: SlotId) -> SlotStatus {
        match self.slots[slot.index()].as_ref() {
            Some(device) => SlotStatus {
                slot,
                phone: Some(device.phone),
                display_name: Some(device.display_name.clone()),
                connected: self.connections[slot.index()].is_some(),
                last_seen_ms: self.connections[slot.index()].map(|c| c.last_seen_ms),
                accepted_frames: device.accepted_frames,
                rejected_frames: device.rejected_frames,
                rumble_packets: device.rumble_packets,
            },
            None => SlotStatus {
                slot,
                phone: None,
                display_name: None,
                connected: false,
                last_seen_ms: None,
                accepted_frames: 0,
                rejected_frames: 0,
                rumble_packets: 0,
            },
        }
    }

    pub fn connected_count(&self) -> usize {
        self.connections
            .iter()
            .filter(|connection| connection.is_some())
            .count()
    }

    fn find_phone(&self, phone: PhoneId) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|device| device.phone == phone))
    }
}

fn sequence_is_newer(candidate: u32, previous: u32) -> bool {
    candidate != previous && candidate.wrapping_sub(previous) < (1 << 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone(seed: u8) -> PhoneId {
        PhoneId([seed; 16])
    }

    fn pressed(button: u32) -> GamepadState {
        GamepadState {
            buttons: button,
            ..GamepadState::NEUTRAL
        }
    }

    #[test]
    fn two_phones_have_distinct_inputs_and_independent_rumble_routes() {
        let player_one = phone(1);
        let player_two = phone(2);
        let mut router = ControllerRouter::default();
        let slot_one = router.pair(player_one, "Pixel - Player 1", None).unwrap();
        let slot_two = router.pair(player_two, "Galaxy - Player 2", None).unwrap();
        let session_one = router.connect(player_one, 10).unwrap();
        let session_two = router.connect(player_two, 10).unwrap();
        assert_ne!(session_one, session_two);

        let one = router
            .submit(
                player_one,
                session_one,
                InputFrame {
                    sequence: 1,
                    state: pressed(buttons::A),
                },
                11,
            )
            .unwrap();
        let two = router
            .submit(
                player_two,
                session_two,
                InputFrame {
                    sequence: 1,
                    state: pressed(buttons::B),
                },
                11,
            )
            .unwrap();
        assert_eq!(one.slot, slot_one);
        assert_eq!(one.state.buttons, buttons::A);
        assert_eq!(two.slot, slot_two);
        assert_eq!(two.state.buttons, buttons::B);

        let rumble_one = router
            .route_rumble(
                slot_one,
                Rumble {
                    low_frequency: 1000,
                    high_frequency: 0,
                },
            )
            .unwrap();
        let rumble_two = router
            .route_rumble(
                slot_two,
                Rumble {
                    low_frequency: 0,
                    high_frequency: 2000,
                },
            )
            .unwrap();
        assert_eq!(rumble_one.phone, player_one);
        assert_eq!(rumble_one.session, session_one);
        assert_eq!(rumble_two.phone, player_two);
        assert_eq!(rumble_two.session, session_two);
        assert_eq!(router.status(slot_one).accepted_frames, 1);
        assert_eq!(router.status(slot_two).accepted_frames, 1);
        assert_eq!(router.status(slot_one).rumble_packets, 1);
        assert_eq!(router.status(slot_two).rumble_packets, 1);
    }

    #[test]
    fn phones_reconnect_to_their_reserved_players_even_in_reverse_order() {
        let player_one = phone(1);
        let player_two = phone(2);
        let mut router = ControllerRouter::default();
        let slot_one = router.pair(player_one, "Player One", None).unwrap();
        let slot_two = router.pair(player_two, "Player Two", None).unwrap();
        let old_one = router.connect(player_one, 0).unwrap();
        let old_two = router.connect(player_two, 0).unwrap();
        router.detach(player_one, old_one).unwrap();
        router.detach(player_two, old_two).unwrap();

        let new_two = router.connect(player_two, 50).unwrap();
        let new_one = router.connect(player_one, 51).unwrap();
        assert_ne!(new_one, old_one);
        assert_ne!(new_two, old_two);
        assert_eq!(router.slot_for(player_two), Some(slot_two));
        assert_eq!(router.slot_for(player_one), Some(slot_one));
        assert_eq!(
            router.status(slot_one).display_name.as_deref(),
            Some("Player One")
        );
        assert_eq!(
            router.status(slot_two).display_name.as_deref(),
            Some("Player Two")
        );
    }

    #[test]
    fn idle_heartbeats_keep_only_their_own_player_alive_and_reject_replays() {
        let player_one = phone(1);
        let player_two = phone(2);
        let mut router = ControllerRouter::default();
        let slot_one = router.pair(player_one, "Player One", None).unwrap();
        let slot_two = router.pair(player_two, "Player Two", None).unwrap();
        let session_one = router.connect(player_one, 0).unwrap();
        let session_two = router.connect(player_two, 0).unwrap();
        assert_ne!(session_one, session_two);

        router.heartbeat(player_one, session_one, 10, 250).unwrap();
        assert_eq!(
            router.heartbeat(player_one, session_one, 10, 400),
            Err(RouterError::StaleHeartbeat)
        );
        assert_eq!(
            router.heartbeat(player_one, session_one, 9, 400),
            Err(RouterError::StaleHeartbeat)
        );
        assert_eq!(
            router.heartbeat(player_two, session_one, 11, 400),
            Err(RouterError::StaleSession)
        );

        let released = router.expire(400, Duration::from_millis(200));
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].phone, player_two);
        assert_eq!(released[0].slot, slot_two);
        assert!(released[0].released);
        assert!(router.status(slot_one).connected);
        assert!(!router.status(slot_two).connected);
    }

    #[test]
    fn pairing_snapshot_restores_phone_names_and_player_slots_after_host_restart() {
        let player_one = phone(1);
        let player_two = phone(2);
        let mut router = ControllerRouter::default();
        let slot_one = router
            .pair(player_one, "Pixel 8 - Player One", None)
            .unwrap();
        let slot_two = router
            .pair(player_two, "Galaxy S - Player Two", None)
            .unwrap();

        let json = router.snapshot().to_json().unwrap();
        let restored_snapshot = PairingSnapshot::from_json(&json).unwrap();
        let mut restored = ControllerRouter::from_snapshot(restored_snapshot).unwrap();

        let player_two_session = restored.connect(player_two, 100).unwrap();
        let player_one_session = restored.connect(player_one, 101).unwrap();
        assert_ne!(player_two_session, player_one_session);
        assert_eq!(restored.slot_for(player_one), Some(slot_one));
        assert_eq!(restored.slot_for(player_two), Some(slot_two));
        assert_eq!(
            restored.status(slot_one).display_name.as_deref(),
            Some("Pixel 8 - Player One")
        );
        assert_eq!(
            restored.status(slot_two).display_name.as_deref(),
            Some("Galaxy S - Player Two")
        );
    }

    #[test]
    fn invalid_pairing_snapshots_cannot_alias_one_phone_or_slot() {
        let same_phone = phone(9);
        let duplicate_phone = PairingSnapshot {
            format_version: 1,
            pairings: vec![
                PairingRecord {
                    slot: 0,
                    phone: same_phone,
                    display_name: "A".into(),
                },
                PairingRecord {
                    slot: 1,
                    phone: same_phone,
                    display_name: "B".into(),
                },
            ],
        };
        assert_eq!(
            ControllerRouter::from_snapshot(duplicate_phone).unwrap_err(),
            PairingSnapshotError::DuplicatePhone
        );

        let duplicate_slot = PairingSnapshot {
            format_version: 1,
            pairings: vec![
                PairingRecord {
                    slot: 0,
                    phone: phone(1),
                    display_name: "A".into(),
                },
                PairingRecord {
                    slot: 0,
                    phone: phone(2),
                    display_name: "B".into(),
                },
            ],
        };
        assert_eq!(
            ControllerRouter::from_snapshot(duplicate_slot).unwrap_err(),
            PairingSnapshotError::DuplicateSlot
        );
    }

    #[test]
    fn duplicate_live_session_is_rejected_instead_of_overwriting_the_slot() {
        let phone = phone(1);
        let mut router = ControllerRouter::default();
        router.pair(phone, "Player One", None).unwrap();
        let session = router.connect(phone, 0).unwrap();

        assert_eq!(
            router.connect(phone, 1),
            Err(RouterError::PhoneAlreadyConnected)
        );
        router.detach(phone, session).unwrap();
        let next_session = router.connect(phone, 2).unwrap();
        assert_eq!(
            router.submit(
                phone,
                session,
                InputFrame {
                    sequence: 1,
                    state: pressed(buttons::A),
                },
                3,
            ),
            Err(RouterError::StaleSession)
        );
        assert!(router.detach(phone, session).is_none());
        assert_eq!(router.connected_count(), 1);
        assert_eq!(router.status(SlotId(0)).rejected_frames, 1);
        assert!(router.detach(phone, next_session).unwrap().released);
    }

    #[test]
    fn disconnect_and_timeout_release_controls_but_keep_slot_reservation() {
        let phone = phone(1);
        let mut router = ControllerRouter::default();
        let slot = router.pair(phone, "Player One", None).unwrap();
        let session = router.connect(phone, 100).unwrap();
        router
            .submit(
                phone,
                session,
                InputFrame {
                    sequence: 1,
                    state: pressed(buttons::A),
                },
                101,
            )
            .unwrap();

        let released = router.expire(350, Duration::from_millis(200));
        assert_eq!(released.len(), 1);
        assert!(released[0].released);
        assert!(released[0].state.is_neutral());
        assert_eq!(router.slot_for(phone), Some(slot));
        assert!(!router.status(slot).connected);
        assert!(router.route_rumble(slot, Rumble::default()).is_none());
        assert_ne!(router.connect(phone, 351).unwrap(), session);
    }

    #[test]
    fn a_pairing_cannot_be_silently_replaced_and_offline_reassignment_swaps_players() {
        let player_one = phone(1);
        let player_two = phone(2);
        let mut router = ControllerRouter::default();
        let slot_one = router.pair(player_one, "One", Some(SlotId(0))).unwrap();
        let slot_two = router.pair(player_two, "Two", Some(SlotId(1))).unwrap();

        assert_eq!(
            router.pair(phone(3), "Intruder", Some(slot_one)),
            Err(RouterError::RequestedSlotBusy(slot_one))
        );
        router.reassign(player_two, slot_one).unwrap();
        assert_eq!(router.slot_for(player_two), Some(slot_one));
        assert_eq!(router.slot_for(player_one), Some(slot_two));

        router.connect(player_two, 1).unwrap();
        assert_eq!(
            router.reassign(player_two, slot_two),
            Err(RouterError::PhoneConnected)
        );
    }

    #[test]
    fn stale_frames_are_rejected_and_sequence_wraparound_is_supported() {
        let phone = phone(1);
        let mut router = ControllerRouter::default();
        router.attach(phone, None, 0).unwrap();
        let session = router.connections[0].unwrap().session;
        router
            .submit(
                phone,
                session,
                InputFrame {
                    sequence: u32::MAX,
                    state: pressed(buttons::A),
                },
                1,
            )
            .unwrap();
        assert_eq!(
            router
                .submit(
                    phone,
                    session,
                    InputFrame {
                        sequence: 0,
                        state: pressed(buttons::B),
                    },
                    2,
                )
                .unwrap()
                .state
                .buttons,
            buttons::B
        );
        assert_eq!(
            router.submit(
                phone,
                session,
                InputFrame {
                    sequence: u32::MAX,
                    state: pressed(buttons::A),
                },
                3,
            ),
            Err(RouterError::StaleSequence)
        );
    }

    #[test]
    fn convenience_attach_assigns_distinct_default_player_names() {
        let mut router = ControllerRouter::default();
        let first_slot = router.attach(phone(1), None, 0).unwrap();
        let second_slot = router.attach(phone(2), None, 0).unwrap();
        assert_eq!(
            router.status(first_slot).display_name.as_deref(),
            Some("Player 1")
        );
        assert_eq!(
            router.status(second_slot).display_name.as_deref(),
            Some("Player 2")
        );
    }
}
