//! Chrome native messaging framing.
//!
//! Chrome native messaging hosts exchange JSON messages framed as a
//! 4-byte little-endian length followed by the JSON bytes. This is
//! the exact wire format the upstream extension expects, so the kept
//! extension can talk to the Rust host unchanged.

use serde_json::Value;
use std::io::{Read, Write};

/// Chrome caps native messages at 1 MB from the host's perspective
/// for browser→host traffic; enforce the same bound when reading.
pub const MAX_MESSAGE_BYTES: u32 = 1024 * 1024;

pub fn write_message(out: &mut impl Write, message: &Value) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(message)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let len = u32::try_from(bytes.len())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "message too large"))?;
    out.write_all(&len.to_le_bytes())?;
    out.write_all(&bytes)?;
    out.flush()
}

/// Read one framed message. Ok(None) is a clean EOF before any byte.
pub fn read_message(input: &mut impl Read) -> std::io::Result<Option<Value>> {
    let mut len_buf = [0u8; 4];
    match input.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len_buf);
    if len > MAX_MESSAGE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("message too large: {len} bytes"),
        ));
    }
    let mut buf = vec![0u8; len as usize];
    input.read_exact(&mut buf)?;
    let value = serde_json::from_slice(&buf)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(Some(value))
}

/// Handle one bridge message from the extension and produce the reply.
/// Kinds: `ping` (liveness), `pair` (with a pairing `code`), and
/// `event` (a page observation, acknowledged and recorded by callers
/// through the returned echo). Unknown kinds are errors, not silence.
pub fn handle_message(message: &Value, pairing: &crate::pairing::Pairing) -> Value {
    let kind = message.get("kind").and_then(Value::as_str).unwrap_or("");
    match kind {
        "ping" => serde_json::json!({ "kind": "pong" }),
        "pair" => {
            let code = message.get("code").and_then(Value::as_str).unwrap_or("");
            serde_json::json!({ "kind": "pair_result", "ok": pairing.verify(code) })
        }
        "event" => serde_json::json!({ "kind": "event_ack" }),
        other => {
            serde_json::json!({ "kind": "error", "message": format!("unknown kind: {other}") })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;

    #[test]
    fn framing_roundtrips() {
        let mut buf: Vec<u8> = Vec::new();
        write_message(&mut buf, &json!({ "kind": "ping" })).expect("write");
        let declared = u32::from_le_bytes(buf[0..4].try_into().expect("len bytes"));
        assert_eq!(declared as usize, buf.len() - 4);
        let mut cursor = Cursor::new(buf);
        let back = read_message(&mut cursor).expect("read").expect("some");
        assert_eq!(back, json!({ "kind": "ping" }));
        assert_eq!(read_message(&mut cursor).expect("eof"), None);
    }

    #[test]
    fn oversized_message_is_rejected() {
        let mut buf = (MAX_MESSAGE_BYTES + 1).to_le_bytes().to_vec();
        buf.extend_from_slice(b"{}");
        let mut cursor = Cursor::new(buf);
        assert!(read_message(&mut cursor).is_err());
    }

    #[test]
    fn handle_ping_and_unknown() {
        let pairing = crate::pairing::Pairing::generate();
        assert_eq!(
            handle_message(&json!({ "kind": "ping" }), &pairing),
            json!({ "kind": "pong" })
        );
        let err = handle_message(&json!({ "kind": "wat" }), &pairing);
        assert_eq!(err["kind"], "error");
    }
}
