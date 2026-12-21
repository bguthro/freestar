// SPDX-License-Identifier: GPL-3.0-or-later
//! Event constructors for the system area. See the crate README for the conventions.
use serde_json::{json, Value};

/// `Alert` sent to a client refused for the connection limit (spec `session-handshake.md` R4), the `Msg`/`Type` shape.
pub fn alert_connection_limit() -> Value {
    json!({"Event": "Alert", "code": 429, "Type": "error", "Msg": "Exceed the maximum number of connections"})
}
