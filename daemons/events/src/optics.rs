// SPDX-License-Identifier: GPL-3.0-or-later
//! The events of the wheel's and the focuser's own moves (`freestar-optics`). An autofocus sweep's `FocuserMove` is `view::focuser_move`.
use serde_json::{json, Value};

/// `FocuserMove` of a move the app asked for: no `route` (that names the function a move is part of).
pub fn focuser_move(state: &str, lapse_ms: u64, position: i64, failure: Option<(&str, i64)>) -> Value {
    let mut v = json!({"Event": "FocuserMove", "state": state, "lapse_ms": lapse_ms, "position": position});
    if let Some((error, code)) = failure {
        v["error"] = json!(error);
        v["code"] = json!(code);
    }
    v
}

/// `WheelMove`: `start`, `complete` with the position, or `fail`.
pub fn wheel_move(state: &str, position: Option<u32>, failure: Option<(&str, i64)>) -> Value {
    let mut v = json!({"Event": "WheelMove", "state": state});
    if let Some(p) = position {
        v["position"] = json!(p);
    }
    if let Some((error, code)) = failure {
        v["error"] = json!(error);
        v["code"] = json!(code);
    }
    v
}
