//! Version 1 binary message codec. Transport framing and AES-GCM are handled
//! by `secure_session`; this module validates decrypted payloads.

use crate::{GamepadState, InputFrame, Rumble, SlotId};

pub const PROTOCOL_VERSION: u8 = 1;
pub const MAX_PLAYER_LABEL_BYTES: usize = 64;

const HELLO: u8 = 0x01;
const INPUT: u8 = 0x02;
const HEARTBEAT: u8 = 0x03;
const WELCOME: u8 = 0x81;
const RUMBLE: u8 = 0x82;
const REJECT: u8 = 0xFF;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WireMessage {
    Hello {
        display_name: String,
    },
    Input(InputFrame),
    Heartbeat {
        counter: u32,
    },
    Welcome {
        slot: SlotId,
        newly_paired: bool,
        player_label: String,
    },
    Rumble(Rumble),
    Reject {
        reason: u8,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WireError {
    Empty,
    UnknownType,
    WrongLength,
    UnsupportedVersion,
    InvalidSlot,
    InvalidFlag,
    InvalidUtf8,
    InvalidLabel,
    MessageTooLarge,
}

pub fn encode(message: &WireMessage) -> Result<Vec<u8>, WireError> {
    let mut out = Vec::with_capacity(32);
    match message {
        WireMessage::Hello { display_name } => {
            let name = validate_label(display_name)?;
            out.extend_from_slice(&[HELLO, PROTOCOL_VERSION, name.len() as u8]);
            out.extend_from_slice(name);
        }
        WireMessage::Input(frame) => {
            out.push(INPUT);
            out.extend_from_slice(&frame.sequence.to_be_bytes());
            out.extend_from_slice(&frame.state.buttons.to_be_bytes());
            for axis in [
                frame.state.left_x,
                frame.state.left_y,
                frame.state.right_x,
                frame.state.right_y,
            ] {
                out.extend_from_slice(&axis.to_be_bytes());
            }
            out.extend_from_slice(&frame.state.left_trigger.to_be_bytes());
            out.extend_from_slice(&frame.state.right_trigger.to_be_bytes());
        }
        WireMessage::Heartbeat { counter } => {
            out.push(HEARTBEAT);
            out.extend_from_slice(&counter.to_be_bytes());
        }
        WireMessage::Welcome {
            slot,
            newly_paired,
            player_label,
        } => {
            let label = validate_label(player_label)?;
            out.extend_from_slice(&[
                WELCOME,
                slot.index() as u8,
                u8::from(*newly_paired),
                label.len() as u8,
            ]);
            out.extend_from_slice(label);
        }
        WireMessage::Rumble(rumble) => {
            out.push(RUMBLE);
            out.extend_from_slice(&rumble.low_frequency.to_be_bytes());
            out.extend_from_slice(&rumble.high_frequency.to_be_bytes());
        }
        WireMessage::Reject { reason } => out.extend_from_slice(&[REJECT, *reason]),
    }
    if out.len() > crate::secure_session::MAX_PLAINTEXT_BYTES {
        return Err(WireError::MessageTooLarge);
    }
    Ok(out)
}

pub fn decode(payload: &[u8]) -> Result<WireMessage, WireError> {
    let (&kind, rest) = payload.split_first().ok_or(WireError::Empty)?;
    match kind {
        HELLO => {
            if rest.len() < 2 {
                return Err(WireError::WrongLength);
            }
            if rest[0] != PROTOCOL_VERSION {
                return Err(WireError::UnsupportedVersion);
            }
            let name_len = rest[1] as usize;
            if name_len > MAX_PLAYER_LABEL_BYTES || rest.len() != name_len + 2 {
                return Err(WireError::WrongLength);
            }
            let display_name = decode_label(&rest[2..])?;
            Ok(WireMessage::Hello { display_name })
        }
        INPUT => {
            if rest.len() != 20 {
                return Err(WireError::WrongLength);
            }
            let sequence = read_u32(&rest[0..4]);
            let buttons = read_u32(&rest[4..8]);
            let state = GamepadState {
                buttons,
                left_x: read_i16(&rest[8..10]),
                left_y: read_i16(&rest[10..12]),
                right_x: read_i16(&rest[12..14]),
                right_y: read_i16(&rest[14..16]),
                left_trigger: read_u16(&rest[16..18]),
                right_trigger: read_u16(&rest[18..20]),
            };
            Ok(WireMessage::Input(InputFrame { sequence, state }))
        }
        HEARTBEAT => {
            if rest.len() != 4 {
                return Err(WireError::WrongLength);
            }
            Ok(WireMessage::Heartbeat {
                counter: read_u32(rest),
            })
        }
        WELCOME => {
            if rest.len() < 3 {
                return Err(WireError::WrongLength);
            }
            let slot = SlotId::new(rest[0] as usize).ok_or(WireError::InvalidSlot)?;
            let newly_paired = match rest[1] {
                0 => false,
                1 => true,
                _ => return Err(WireError::InvalidFlag),
            };
            let label_len = rest[2] as usize;
            if label_len > MAX_PLAYER_LABEL_BYTES || rest.len() != label_len + 3 {
                return Err(WireError::WrongLength);
            }
            let player_label = decode_label(&rest[3..])?;
            Ok(WireMessage::Welcome {
                slot,
                newly_paired,
                player_label,
            })
        }
        RUMBLE => {
            if rest.len() != 4 {
                return Err(WireError::WrongLength);
            }
            Ok(WireMessage::Rumble(Rumble {
                low_frequency: read_u16(&rest[..2]),
                high_frequency: read_u16(&rest[2..]),
            }))
        }
        REJECT => {
            if rest.len() != 1 {
                return Err(WireError::WrongLength);
            }
            Ok(WireMessage::Reject { reason: rest[0] })
        }
        _ => Err(WireError::UnknownType),
    }
}

fn validate_label(label: &str) -> Result<&[u8], WireError> {
    let bytes = label.as_bytes();
    if bytes.is_empty()
        || bytes.len() > MAX_PLAYER_LABEL_BYTES
        || label.trim() != label
        || bytes.iter().any(|byte| *byte < 0x20 || *byte == 0x7f)
    {
        return Err(WireError::InvalidLabel);
    }
    Ok(bytes)
}

fn decode_label(bytes: &[u8]) -> Result<String, WireError> {
    let label = std::str::from_utf8(bytes).map_err(|_| WireError::InvalidUtf8)?;
    validate_label(label)?;
    Ok(label.to_owned())
}

fn read_u16(bytes: &[u8]) -> u16 {
    u16::from_be_bytes([bytes[0], bytes[1]])
}

fn read_i16(bytes: &[u8]) -> i16 {
    i16::from_be_bytes([bytes[0], bytes[1]])
}

fn read_u32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_round_trip_preserves_every_control_value() {
        let message = WireMessage::Input(InputFrame {
            sequence: 0x1020_3040,
            state: GamepadState {
                buttons: 0x0102_0304,
                left_x: -32768,
                left_y: -1234,
                right_x: 2345,
                right_y: 32767,
                left_trigger: 1234,
                right_trigger: 65535,
            },
        });
        assert_eq!(decode(&encode(&message).unwrap()).unwrap(), message);
    }

    #[test]
    fn player_labels_and_rumble_round_trip() {
        for message in [
            WireMessage::Hello {
                display_name: "Phone One".into(),
            },
            WireMessage::Welcome {
                slot: SlotId::new(1).unwrap(),
                newly_paired: true,
                player_label: "Player 2".into(),
            },
            WireMessage::Rumble(Rumble {
                low_frequency: 12000,
                high_frequency: 53000,
            }),
            WireMessage::Heartbeat { counter: u32::MAX },
            WireMessage::Reject { reason: 4 },
        ] {
            assert_eq!(decode(&encode(&message).unwrap()).unwrap(), message);
        }
    }

    #[test]
    fn malformed_messages_fail_closed() {
        assert_eq!(decode(&[]), Err(WireError::Empty));
        assert_eq!(decode(&[INPUT]), Err(WireError::WrongLength));
        assert_eq!(decode(&[0x77]), Err(WireError::UnknownType));
        assert_eq!(
            decode(&[HELLO, PROTOCOL_VERSION + 1, 0]),
            Err(WireError::UnsupportedVersion)
        );
        assert_eq!(
            decode(&[WELCOME, crate::MAX_CONTROLLERS as u8, 0, 0]),
            Err(WireError::InvalidSlot)
        );
        assert_eq!(decode(&[WELCOME, 0, 2, 0]), Err(WireError::InvalidFlag));
    }

    #[test]
    fn labels_reject_control_characters_empty_values_and_oversize_names() {
        assert_eq!(
            encode(&WireMessage::Hello {
                display_name: "\nInjected".into(),
            }),
            Err(WireError::InvalidLabel)
        );
        assert_eq!(
            encode(&WireMessage::Hello {
                display_name: "x".repeat(MAX_PLAYER_LABEL_BYTES + 1),
            }),
            Err(WireError::InvalidLabel)
        );
    }
}
