//! SSE frame encoding for JSON-RPC notifications.
//!
//! Each frame is a single `data: {json}` line followed by a blank line, matching
//! the add-in client's parser (`Accept: text/event-stream`).

use bytes::Bytes;
use serde_json::{json, Value};

pub fn frame(value: &Value) -> Bytes {
    let mut out = String::with_capacity(256);
    out.push_str("data: ");
    out.push_str(&serde_json::to_string(value).unwrap_or_else(|_| "{}".into()));
    out.push_str("\n\n");
    Bytes::from(out)
}

pub fn notification(method: &str, params: Value) -> Bytes {
    frame(&json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": params,
    }))
}

pub fn result(id: &Value, result: Value) -> Bytes {
    frame(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    }))
}

pub fn error(id: &Value, code: i64, message: &str, data: Option<Value>) -> Bytes {
    let mut err = json!({ "code": code, "message": message });
    if let Some(data) = data {
        err["data"] = data;
    }
    frame(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": err,
    }))
}