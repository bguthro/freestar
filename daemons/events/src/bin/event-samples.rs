// SPDX-License-Identifier: GPL-3.0-or-later
//! Prints one JSON line per constructor: `{"fn": "view::working", "event": {...}}`. Used by tools/tests/test_events_crate.py.
fn main() {
    for (name, event) in freestar_events::samples() {
        println!("{}", serde_json::json!({"fn": name, "event": event}));
    }
}
