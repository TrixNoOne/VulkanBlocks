use serde::{de::DeserializeOwned, Serialize};

pub const MAX_FRAME_BYTES: usize = 1_048_576;
const FRAME_HEADER_BYTES: usize = 4;

pub fn encode_frame<T: Serialize>(message: &T) -> Result<Vec<u8>, String> {
    let payload = serde_json::to_vec(message)
        .map_err(|error| format!("could not encode peer message: {error}"))?;
    if payload.is_empty() || payload.len() > MAX_FRAME_BYTES {
        return Err("peer message frame size is outside limits".to_owned());
    }
    let length = u32::try_from(payload.len()).map_err(|_| "peer message frame too large")?;
    let mut frame = Vec::with_capacity(FRAME_HEADER_BYTES + payload.len());
    frame.extend_from_slice(&length.to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

pub fn decode_frame<T: DeserializeOwned>(frame: &[u8]) -> Result<T, String> {
    if frame.len() < FRAME_HEADER_BYTES {
        return Err("peer frame header is truncated".to_owned());
    }
    let mut length_bytes = [0; FRAME_HEADER_BYTES];
    length_bytes.copy_from_slice(&frame[..FRAME_HEADER_BYTES]);
    let length = u32::from_le_bytes(length_bytes) as usize;
    if length == 0 || length > MAX_FRAME_BYTES {
        return Err("peer message frame size is outside limits".to_owned());
    }
    let expected_length = FRAME_HEADER_BYTES
        .checked_add(length)
        .ok_or_else(|| "peer frame length overflow".to_owned())?;
    if frame.len() != expected_length {
        return Err("peer frame length does not match payload".to_owned());
    }
    serde_json::from_slice(&frame[FRAME_HEADER_BYTES..])
        .map_err(|error| format!("invalid peer message payload: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
    struct TestMessage {
        network: String,
        nonce: u64,
    }

    #[test]
    fn frames_roundtrip_and_reject_length_mismatches() {
        let message = TestMessage {
            network: "earth".to_owned(),
            nonce: 42,
        };
        let frame = encode_frame(&message).unwrap();
        assert_eq!(decode_frame::<TestMessage>(&frame).unwrap(), message);

        let mut truncated = frame;
        truncated.pop();
        assert!(decode_frame::<TestMessage>(&truncated).is_err());
    }

    #[test]
    fn frames_reject_oversized_and_empty_payloads() {
        assert!(encode_frame(&"x".repeat(MAX_FRAME_BYTES)).is_err());
        assert!(decode_frame::<TestMessage>(&[0, 0, 0, 0]).is_err());
        assert!(decode_frame::<TestMessage>(&u32::MAX.to_le_bytes()).is_err());
    }
}
