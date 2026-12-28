// SPDX-License-Identifier: GPL-3.0-or-later
//! Event constructors for the guiding area. See the crate README for the conventions.
use serde_json::{json, Value};

/// A number as the guider has always written it: a whole value without a fraction, anything not finite as 0.
fn n(v: f64) -> Value {
    if !v.is_finite() {
        json!(0)
    } else if v.fract() == 0.0 && v.abs() < 1e15 {
        json!(v as i64)
    } else {
        json!(v)
    }
}

/// `StarSelected`: the guide star's position in pixels.
pub fn star_selected(x: f64, y: f64) -> Value {
    json!({"Event": "StarSelected", "X": n(x), "Y": n(y)})
}

/// `LockPositionSet`: the lock position in pixels.
pub fn lock_position_set(x: f64, y: f64) -> Value {
    json!({"Event": "LockPositionSet", "X": n(x), "Y": n(y)})
}

/// `LockPositionLost`.
pub fn lock_position_lost() -> Value {
    json!({"Event": "LockPositionLost"})
}

/// `StartCalibration`.
pub fn start_calibration(mount: &str) -> Value {
    json!({"Event": "StartCalibration", "Mount": mount})
}

/// `Calibrating`: `state` is `East` or `North`.
pub fn calibrating(state: &str) -> Value {
    json!({"Event": "Calibrating", "State": state})
}

/// `CalibrationFailed`.
pub fn calibration_failed(mount: &str, reason: &str) -> Value {
    json!({"Event": "CalibrationFailed", "Mount": mount, "Reason": reason})
}

/// `CalibrationComplete`.
pub fn calibration_complete(mount: &str) -> Value {
    json!({"Event": "CalibrationComplete", "Mount": mount})
}

/// `CalibrationDataFlipped`.
pub fn calibration_data_flipped(mount: &str) -> Value {
    json!({"Event": "CalibrationDataFlipped", "Mount": mount})
}

/// `StartGuiding`.
pub fn start_guiding() -> Value {
    json!({"Event": "StartGuiding"})
}

/// `SettleBegin`.
pub fn settle_begin() -> Value {
    json!({"Event": "SettleBegin"})
}

/// `GuidingDithered`: the offset in pixels.
pub fn guiding_dithered(dx: f64, dy: f64) -> Value {
    json!({"Event": "GuidingDithered", "dx": n(dx), "dy": n(dy)})
}

/// `GuidingStopped`.
pub fn guiding_stopped() -> Value {
    json!({"Event": "GuidingStopped"})
}

/// `LoopingExposuresStopped`.
pub fn looping_exposures_stopped() -> Value {
    json!({"Event": "LoopingExposuresStopped"})
}

/// `Paused`.
pub fn paused() -> Value {
    json!({"Event": "Paused"})
}

/// `Resumed`.
pub fn resumed() -> Value {
    json!({"Event": "Resumed"})
}

/// `LoopingExposures`: one frame of the guide camera's loop.
pub fn looping_exposures(frame: u64) -> Value {
    json!({"Event": "LoopingExposures", "Frame": frame})
}

/// `StarLost`: a frame in which the guide star was not found.
pub fn star_lost(frame: u64, time: f64) -> Value {
    json!({"Event": "StarLost", "Frame": frame, "Time": n(time), "StarMass": 0, "SNR": 0, "AvgDist": 0, "Status": "star lost", "ErrorCode": 1})
}

/// `GuideStarLostTooMuch`.
pub fn guide_star_lost_too_much() -> Value {
    json!({"Event": "GuideStarLostTooMuch"})
}

/// What a `GuideStep` event reports for one frame.
pub struct GuideStep<'a> {
    pub frame: u64,
    pub time: f64,
    pub mount: &'a str,
    /// The star's error in pixels (`dx`, `dy`, `RADistanceRaw` and `DECDistanceRaw` all carry it).
    pub error: (f64, f64),
    /// The error after the guide algorithm (`RADistanceGuide`, `DECDistanceGuide`).
    pub guide: (f64, f64),
    /// The correction pulse in ms and its direction (`East` or `West`; `North` or `South`), when one was sent.
    pub ra: Option<(u32, &'a str)>,
    pub dec: Option<(u32, &'a str)>,
    pub is_settle: bool,
    pub is_dither: bool,
    pub avg_dist: f64,
}

/// `GuideStep`: the per-frame correction report.
pub fn guide_step(g: &GuideStep) -> Value {
    let mut v = json!({"Event": "GuideStep", "Frame": g.frame, "Time": n(g.time), "Mount": g.mount, "dx": n(g.error.0), "dy": n(g.error.1),
        "RADistanceRaw": n(g.error.0), "DECDistanceRaw": n(g.error.1), "RADistanceGuide": n(g.guide.0), "DECDistanceGuide": n(g.guide.1)});
    if let Some((ms, dir)) = g.ra {
        v["RADuration"] = json!(ms);
        v["RADirection"] = json!(dir);
    }
    if let Some((ms, dir)) = g.dec {
        v["DECDuration"] = json!(ms);
        v["DECDirection"] = json!(dir);
    }
    v["IsSettle"] = json!(u8::from(g.is_settle));
    v["IsDither"] = json!(u8::from(g.is_dither));
    v["StarMass"] = json!(1000);
    v["SNR"] = json!(30);
    v["AvgDist"] = n(g.avg_dist);
    v
}

/// `Settling`: the distance from the lock in arcseconds, the time held in range and the time asked.
pub fn settling(distance: f64, time: f64, settle_time: f64) -> Value {
    json!({"Event": "Settling", "Distance": n(distance), "Time": n(time), "SettleTime": n(settle_time), "StarLocked": true})
}

/// `SettleDone`: `status` 0 is settled, 1 timed out (`error` names it).
pub fn settle_done(status: i64, error: Option<&str>, total_frames: u64, dropped_frames: u64) -> Value {
    let mut v = json!({"Event": "SettleDone", "Status": status});
    if let Some(e) = error {
        v["Error"] = json!(e);
    }
    v["TotalFrames"] = json!(total_frames);
    v["DroppedFrames"] = json!(dropped_frames);
    v
}

/// `MountMode`: whether the mount is now equatorial.
pub fn mount_mode(equ_mode: bool) -> Value {
    json!({"Event": "MountMode", "equ_mode": equ_mode})
}

/// `ScopeTrack`: what the mount reports about tracking; `failure` is `code` and the `error` text.
pub fn scope_track(on: bool, manual: bool, failure: Option<(i64, &str)>) -> Value {
    let mut v = json!({"Event": "ScopeTrack", "state": if on { "on" } else { "off" }, "tracking": on, "manual": manual});
    if let Some((code, text)) = failure {
        v["error"] = json!(text);
        v["code"] = json!(code);
    }
    v["route"] = json!([]);
    v
}

fn movement(name: &str, state: &str, lapse_ms: u64, close: bool, equ_mode: Option<bool>) -> Value {
    let mut v = json!({"Event": name, "state": state, "lapse_ms": lapse_ms, "close": close});
    if let Some(b) = equ_mode {
        v["equ_mode"] = json!(b);
    }
    v
}

/// `ScopeHome` (the park worker): `working`, then `complete` or `fail`; `equ_mode` rides on the last one.
pub fn scope_home(state: &str, lapse_ms: u64, close: bool, equ_mode: Option<bool>) -> Value {
    movement("ScopeHome", state, lapse_ms, close, equ_mode)
}

/// `ScopeMoveToHorizon`: `working`, then `complete` or `fail`.
pub fn scope_move_to_horizon(state: &str, lapse_ms: u64, close: bool) -> Value {
    movement("ScopeMoveToHorizon", state, lapse_ms, close, None)
}

/// The mount worker's `ScopeGoto`: `working`, then `complete` or `fail`.
pub fn scope_goto(state: &str, lapse_ms: u64, close: bool) -> Value {
    movement("ScopeGoto", state, lapse_ms, close, None)
}

/// `MoveByAngle` as the guider runs it: `start`, `moving` (with `value`, the degrees moved) and a last state (`complete` or `fail`).
pub fn move_by_angle(state: &str, value: Option<f64>) -> Value {
    let mut v = json!({"Event": "MoveByAngle", "state": state});
    if let Some(x) = value {
        // stock prints six decimals; a JSON number carries no trailing zeros, so the value is rounded to those six places
        v["value"] = n((x * 1e6).round() / 1e6);
    }
    v
}

/// `Alert` when a manual move pushes into a mount limit: 532 upper, 533 lower, 540 and 541 left and right (stock has no text for
/// those two).
pub fn move_limit(code: i64) -> Value {
    let error = match code {
        532 => "move upper limit",
        533 => "move lower limit",
        _ => "fail to operate",
    };
    json!({"Event": "Alert", "code": code, "error": error})
}
