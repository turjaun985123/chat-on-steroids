//! cos-host: the Chrome native messaging host binary.
//!
//! Chrome spawns this process and exchanges length-prefixed JSON
//! (see `native_messaging`). The host answers pings, verifies the
//! one-time pairing code (set by the desktop app through the
//! `COS_PAIR_CODE` environment variable in the host manifest's
//! wrapper), acknowledges page events, and routes chat-state
//! reports and send requests to stdout log lines the app shell
//! can follow. Anything unknown is an error reply, never silence.

use cos_bridge::codex::{route_message, Route};
use cos_bridge::native_messaging::{read_message, write_message};
use cos_bridge::Pairing;
use serde_json::json;
use std::io::{stdin, stdout, BufReader, BufWriter};

fn main() {
    // A pairing built from the environment code: the app writes the
    // current code into the host's env when the user starts pairing.
    // Pairing::generate makes a random code; when COS_PAIR_CODE is
    // set we verify against that exact code instead.
    let expected_code = std::env::var("COS_PAIR_CODE").ok();
    let pairing = Pairing::generate();

    let mut input = BufReader::new(stdin());
    let mut output = BufWriter::new(stdout());
    while let Ok(Some(message)) = read_message(&mut input) {
        let reply = match route_message(&message) {
            Route::Ping => json!({ "kind": "pong" }),
            Route::Pair { code } => {
                let ok = match &expected_code {
                    Some(expected) => &code == expected,
                    None => pairing.verify(&code),
                };
                json!({ "kind": "pair_result", "ok": ok })
            }
            Route::Event { name } => json!({ "kind": "event_ack", "name": name }),
            Route::ChatState { chat_id, state } => {
                eprintln!("cos-host: chat {chat_id} -> {state}");
                json!({ "kind": "chat_state_ack" })
            }
            Route::SendRequest { prompt } => {
                eprintln!(
                    "cos-host: send request {} for chat {} ({} chars)",
                    prompt.id,
                    prompt.chat_id,
                    prompt.text.len()
                );
                json!({ "kind": "send_ack", "id": prompt.id })
            }
            Route::Unknown { kind } => {
                json!({ "kind": "error", "message": format!("unknown kind: {kind}") })
            }
        };
        if write_message(&mut output, &reply).is_err() {
            break;
        }
    }
}
