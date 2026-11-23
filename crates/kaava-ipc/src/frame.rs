//! PTY output frames: `[session_id: u32 LE][raw bytes…]`, sent as WebSocket binary messages.
//!
//! A header-only frame (no bytes) is valid: it is the replay of an empty scrollback, which the
//! server always sends after `Attached` so the client knows which frame is the replay.
use crate::SessionId;

pub fn encode_output(session_id: SessionId, data: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(4 + data.len());
    frame.extend_from_slice(&session_id.to_le_bytes());
    frame.extend_from_slice(data);
    frame
}

pub fn decode_output(frame: &[u8]) -> Option<(SessionId, &[u8])> {
    let header: [u8; 4] = frame.get(..4)?.try_into().ok()?;
    Some((SessionId::from_le_bytes(header), &frame[4..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_id_is_little_endian_and_payload_follows() {
        let frame = encode_output(0x0102_0304, b"hi");
        assert_eq!(frame, vec![4, 3, 2, 1, b'h', b'i']);
        assert_eq!(decode_output(&frame), Some((0x0102_0304, &b"hi"[..])));
    }

    #[test]
    fn header_only_frame_is_empty_output() {
        assert_eq!(decode_output(&[7, 0, 0, 0]), Some((7, &[][..])));
    }

    #[test]
    fn frame_shorter_than_header_is_rejected() {
        assert_eq!(decode_output(&[1, 0, 0]), None);
        assert_eq!(decode_output(&[]), None);
    }
}
