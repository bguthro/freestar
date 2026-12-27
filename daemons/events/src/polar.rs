// SPDX-License-Identifier: GPL-3.0-or-later
//! Event constructors for equatorial polar alignment, in the shape stock sent on the unit (a run recorded 2026-12-27). See the crate
//! README for the conventions.
use serde_json::{json, Value};

/// `EqModePA`: `working`, `complete` with the error (`x`, `y` in degrees, as stock signs them) or `fail`.
pub fn eq_mode_pa(state: &str, lapse_ms: u64, error: Option<(f64, f64)>, failure: Option<(i64, &str)>) -> Value {
    let mut v = json!({"Event": "EqModePA", "state": state, "lapse_ms": lapse_ms});
    if let Some((x, y)) = error {
        v["total"] = json!(x.hypot(y));
        v["x"] = json!(x);
        v["y"] = json!(y);
    }
    if let Some((code, error)) = failure {
        v["code"] = json!(code);
        v["error"] = json!(error);
    }
    v["route"] = json!([]);
    v
}

/// The `3PPA` status of a run: the stage and its number, the 4 s settle's `detail` on the delay stages, and the error once known.
pub fn pa_stage(state: &str, state_code: u8, lapse_ms: u64, retry_cnt: u32, error: Option<(f64, f64)>) -> Value {
    let detail = if state.starts_with("delay") { json!({"lapse_ms": 0, "total_ms": 4000}) } else { json!({}) };
    let mut v = json!({"Event": "3PPA", "state": state, "state_code": state_code, "auto_move": true, "auto_update": false, "paused": false, "detail": detail});
    if let Some((x, y)) = error {
        let total = x.hypot(y);
        v["pa_error"] = json!({"total": total, "x": x, "y": y, "total_arcsec": total * 3600.0, "x_arcsec": x * 3600.0, "y_arcsec": y * 3600.0});
    }
    v["lapse_ms"] = json!(lapse_ms);
    v["retry_cnt"] = json!(retry_cnt);
    v
}
