// SPDX-License-Identifier: GPL-3.0-or-later
//! Event constructors for the system area. See the crate README for the conventions.
use serde_json::{json, Value};

/// `Alert` sent to a client refused for the connection limit (spec `session-handshake.md` R4), the `Msg`/`Type` shape.
pub fn alert_connection_limit() -> Value {
    json!({"Event": "Alert", "code": 429, "Type": "error", "Msg": "Exceed the maximum number of connections"})
}

/// `Client` (guest mode): who is connected and whether the receiving socket is the master. `connected` is in the order the clients came.
pub fn client(connected: &[String], master_index: i64, is_master: bool) -> Value {
    json!({"Event": "Client", "connected": connected, "master_index": master_index, "is_master": is_master})
}

/// `Setting` after guest mode is switched.
pub fn setting_guest_mode(on: bool) -> Value {
    json!({"Event": "Setting", "guest_mode": on})
}
