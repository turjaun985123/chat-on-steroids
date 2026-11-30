//! Integration: the MCP wire protocol end to end — initialize,
//! tools/list, a granted write/read round-trip, and a denied call
//! outside the grants. This is the exact surface ChatGPT speaks.

use cos_core::{CapabilitySet, FolderGrant};
use cos_mcp::ToolServer;
use serde_json::{json, Value};

fn call(server: &ToolServer, id: u64, method: &str, params: Value) -> Value {
    let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    let raw = server.handle_line(&line.to_string());
    serde_json::from_str(&raw).expect("response is JSON")
}

fn tool_text(resp: &Value) -> String {
    resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn protocol_flow_with_grants_and_denial() {
    let dir = std::env::temp_dir().join(format!("cos-mcp-it-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let dir_str = dir.to_string_lossy().into_owned();

    let mut caps = CapabilitySet::new();
    caps.grant(FolderGrant::new(&dir, true, true));
    let server = ToolServer::new(caps);

    // initialize
    let init = call(&server, 1, "initialize", json!({}));
    assert!(init["result"]["serverInfo"]["name"].is_string());

    // tools/list: the full 35-tool surface (31 + stash/tag/clipboard x2).
    let list = call(&server, 2, "tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 35, "expected the full tool surface");

    // granted write + read round-trip
    let file = format!("{dir_str}/note.txt");
    let wrote = call(
        &server,
        3,
        "tools/call",
        json!({ "name": "fs_write", "arguments": { "path": file, "content": "hello protocol" } }),
    );
    assert_eq!(wrote["result"]["isError"], json!(false), "write: {wrote}");
    let read = call(
        &server,
        4,
        "tools/call",
        json!({ "name": "fs_read", "arguments": { "path": file } }),
    );
    assert_eq!(tool_text(&read), "hello protocol");

    // outside the grants: denied, never silent
    let denied = call(
        &server,
        5,
        "tools/call",
        json!({ "name": "fs_read", "arguments": { "path": "/etc/hostname" } }),
    );
    assert_eq!(denied["result"]["isError"], json!(true), "denial: {denied}");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn unknown_method_is_a_jsonrpc_error() {
    let server = ToolServer::new(CapabilitySet::new());
    let resp = call(&server, 9, "bogus/method", json!({}));
    assert!(resp["error"].is_object(), "expected error object: {resp}");
}
