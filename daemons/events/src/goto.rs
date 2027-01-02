// SPDX-License-Identifier: GPL-3.0-or-later
//! Event constructors for the goto area. See the crate README for the conventions.
use serde_json::{json, Value};

fn failed(mut v: Value, failure: Option<(i64, &str)>) -> Value {
    if let Some((code, error)) = failure {
        v["code"] = json!(code);
        v["error"] = json!(error);
    }
    v
}

/// The overall `AutoGoto` event (`working`, `complete`, `fail` or `cancel`).
pub fn auto_goto(state: &str, lapse_ms: u64, count: u64) -> Value {
    json!({"Event": "AutoGoto", "state": state, "lapse_ms": lapse_ms, "count": count, "hint": false, "route": ["View"]})
}

/// The `AutoGoto` preview page's event; `failure` is `code` and `error`.
pub fn auto_goto_page(state: &str, failure: Option<(i64, &str)>) -> Value {
    failed(json!({"Event": "AutoGoto", "page": "preview", "tag": "Exposure", "func": "goto_ra_dec", "state": state}), failure)
}

/// `AutoGotoStep fail` after a solve that found nothing.
pub fn auto_goto_step_failed(lapse_ms: u64, count: u64) -> Value {
    json!({"Event": "AutoGotoStep", "state": "fail", "lapse_ms": lapse_ms, "error": "solve failed", "code": 251, "count": count, "func": "AutoGoto",
        "page": "preview", "tag": "AutoGoto"})
}

/// The whole `PlateSolve` of a goto; `failure` is `code` and `error`.
pub fn plate_solve(state: &str, failure: Option<(i64, &str)>) -> Value {
    failed(json!({"Event": "PlateSolve", "state": state, "lapse_ms": 0, "route": ["View", "AutoGoto"]}), failure)
}

/// The `PlateSolve` preview page of a goto; `failure` is `code` and `error`.
pub fn plate_solve_page(state: &str, ac_count: u64, failure: Option<(i64, &str)>) -> Value {
    failed(json!({"Event": "PlateSolve", "page": "preview", "tag": "Exposure-AutoGoto", "ac_count": ac_count, "state": state}), failure)
}

/// The `PlateSolve` of the app's `start_solve`: `more` is the `result`, or the `code` and `error`.
pub fn plate_solve_requested(state: &str, more: Value) -> Value {
    let mut v = json!({"Event": "PlateSolve", "page": "preview", "tag": "Solve", "state": state});
    v.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
    v
}

/// `ScopeGoto working` through a slew: where the mount is now (`cur_ra_dec`, as in `complete`) and how far it has to go. Stock
/// sends one about once a second, and the app draws the pointing from them.
pub fn scope_goto_working(lapse_ms: u64, ra: f64, dec: f64, dist_deg: f64) -> Value {
    json!({"Event": "ScopeGoto", "state": "working", "lapse_ms": lapse_ms, "cur_ra_dec": [ra, dec], "dist_deg": dist_deg, "route": ["View", "AutoGoto"]})
}

/// `ScopeGoto complete`: the mount is where the goto asked (`cur_ra_dec` in degrees of date, as stock reports it).
pub fn scope_goto_complete(lapse_ms: u64, ra: f64, dec: f64) -> Value {
    json!({"Event": "ScopeGoto", "state": "complete", "lapse_ms": lapse_ms, "cur_ra_dec": [ra, dec], "dist_deg": 0.0, "route": ["View", "AutoGoto"]})
}

/// `Initialise`: `working` (with `lapse_ms` 0) as the camera's initialize sequence starts, `complete` (none) when it ends.
pub fn initialise(state: &str, lapse_ms: Option<u64>) -> Value {
    let mut v = json!({"Event": "Initialise", "state": state});
    if let Some(l) = lapse_ms {
        v["lapse_ms"] = json!(l);
    }
    v["route"] = json!(["View"]);
    v
}

/// A view plan's `Target` event; `failure` is `code` and `error`.
pub fn target(state: &str, lapse_ms: u64, failure: Option<(i64, &str)>) -> Value {
    failed(json!({"Event": "Target", "state": state, "lapse_ms": lapse_ms, "route": ["ViewPlan"]}), failure)
}

/// A view plan's own `ViewPlan` event.
pub fn view_plan(state: &str, lapse_ms: u64) -> Value {
    json!({"Event": "ViewPlan", "state": state, "lapse_ms": lapse_ms, "route": []})
}
