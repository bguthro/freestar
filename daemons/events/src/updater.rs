// SPDX-License-Identifier: GPL-3.0-or-later
//! Event constructors for the updater area. See the crate README for the conventions.
use serde_json::{json, Value};

/// `Version`: the updater's greeting on a new connection.
pub fn version(name: &str) -> Value {
    json!({"Event": "Version", "name": name})
}

/// `Receive`: the state of the package upload (`complete`, or why it failed).
pub fn receive(state: &str) -> Value {
    json!({"Event": "Receive", "state": state, "route": []})
}

/// `Update`: `working` with a description, or `fail` with `desc` "error" and the `code` and `error` text.
pub fn update(state: &str, desc: &str, failure: Option<(i64, &str)>) -> Value {
    let mut v = json!({"Event": "Update", "state": state, "desc": desc});
    if let Some((code, error)) = failure {
        v["code"] = json!(code);
        v["error"] = json!(error);
    }
    v["route"] = json!([]);
    v
}
