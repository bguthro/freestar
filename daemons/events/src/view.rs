// SPDX-License-Identifier: GPL-3.0-or-later
//! Event constructors for the live view and the camera: `View`, `ContinuousExposure`, `RTSP`, `Setting`, `SaveImage`, `DiskSpace`,
//! `FocuserMove`, `AviRecord`. See the crate README for the conventions.
use serde_json::{json, Value};

fn timelapse() -> Value {
    json!({"enable": false, "delay_sec": 1.0, "src_dura_min": -1})
}

/// A star view's `View` event: `state` is `working` or `cancel`; stock reports gain 0 at the start and its own gain at a stop.
pub fn star(state: &str, lapse_ms: u64, mode: &str, gain: u64, lp_filter: bool) -> Value {
    json!({"Event": "View", "state": state, "lapse_ms": lapse_ms, "mode": mode, "cam_id": 0, "lp_filter": lp_filter, "gain": gain, "route": []})
}

/// The `View working` event of a goto's view, which carries the target (`target_ra_dec` and `target_name` as the app sent them); the Moon's
/// has `target_type` `moon`.
pub fn star_target(mode: &str, target_ra_dec: &Value, target_name: &Value, lp_filter: bool, moon: bool) -> Value {
    let mut v = json!({"Event": "View", "state": "working", "lapse_ms": 0, "mode": mode, "cam_id": 0, "target_ra_dec": target_ra_dec,
        "target_name": target_name, "lp_filter": lp_filter, "gain": 80, "route": []});
    if moon {
        v["target_type"] = json!("moon");
    }
    v
}

/// The `View` event of a star view that failed (ours; stock's failure shape is not known).
pub fn star_fail(lapse_ms: u64, mode: &str, gain: u64, error: &str, code: i64) -> Value {
    json!({"Event": "View", "state": "fail", "error": error, "code": code, "lapse_ms": lapse_ms, "mode": mode, "cam_id": 0, "lp_filter": false,
        "gain": gain, "route": []})
}

/// What a scenery or Moon view's `View` event holds besides its fixed members.
#[derive(Default)]
pub struct Scenery<'a> {
    pub state: &'a str,
    pub lapse_ms: u64,
    pub mode: &'a str,
    pub manual_exp: bool,
    /// The Moon view's target type (`planet_correction` and `scan_planet_tip` come with it).
    pub solar_target: Option<&'a str>,
    /// The exposure in ms and the port, while the view is starting or restarting.
    pub running: Option<(f64, u64)>,
    /// `error` and `code`, at a failure.
    pub failure: Option<(&'a str, i64)>,
}

/// A scenery or Moon view's `View` event.
pub fn scenery(s: &Scenery) -> Value {
    let mut v = json!({"Event": "View", "state": s.state, "lapse_ms": s.lapse_ms, "mode": s.mode, "cam_id": 0, "manual_exp": s.manual_exp,
        "timelapse": timelapse(), "route": []});
    if let Some(t) = s.solar_target {
        v["target_type"] = json!(t);
        v["planet_correction"] = json!(false);
        v["scan_planet_tip"] = json!(true);
    }
    if let Some((exp_ms, port)) = s.running {
        v["exp_ms"] = json!(exp_ms);
        v["port"] = json!(port);
    }
    if let Some((error, code)) = s.failure {
        v["error"] = json!(error);
        v["code"] = json!(code);
    }
    v
}

/// The `RTSP` event of a scenery or Moon view; `failure` is `error` and `code`.
pub fn rtsp(state: &str, lapse_ms: u64, roi_index: u64, port: u64, failure: Option<(&str, i64)>) -> Value {
    let mut v = json!({"Event": "RTSP", "state": state, "lapse_ms": lapse_ms, "roi_index": roi_index, "port": port, "route": ["View"]});
    if let Some((error, code)) = failure {
        v["error"] = json!(error);
        v["code"] = json!(code);
    }
    v
}

/// The `ContinuousExposure` event of a star view: `working` or `cancel`.
pub fn continuous_exposure(state: &str, lapse_ms: u64, fps: f64) -> Value {
    json!({"Event": "ContinuousExposure", "state": state, "lapse_ms": lapse_ms, "fps": fps, "route": ["View"]})
}

/// The `ContinuousExposure` event of a camera failure (ours).
pub fn continuous_exposure_fail(lapse_ms: u64, error: &str, code: i64) -> Value {
    json!({"Event": "ContinuousExposure", "state": "fail", "error": error, "code": code, "lapse_ms": lapse_ms, "route": ["View"]})
}

/// `Setting` with the stack look (`brightness`, `contrast`, `saturation`, `dbe_enable`), sent between the two `View` cancels of a stop.
pub fn setting_stack(stack: &Value) -> Value {
    json!({"Event": "Setting", "wide_cam": false, "stack": stack})
}

/// `Setting` with the scenery brightness the app set.
pub fn setting_ae_bri(percent: f64) -> Value {
    json!({"Event": "Setting", "wide_cam": false, "ae_bri_percent": percent})
}

/// `Setting` with the zoom a scenery view now streams at.
pub fn setting_rtsp_roi(roi_index: u64) -> Value {
    json!({"Event": "Setting", "wide_cam": false, "rtsp_roi_index": roi_index})
}

/// `SaveImage`: `working` at the start; `complete` or `fail` when the photo is written (`fullname` on success).
pub fn save_image(state: &str, lapse_ms: u64, fullname: Option<&str>) -> Value {
    let mut v = json!({"Event": "SaveImage", "state": state, "lapse_ms": lapse_ms, "route": []});
    if let Some(name) = fullname {
        v["fullname"] = json!(name);
    }
    v
}

/// `DiskSpace`: how full the album's disk is.
pub fn disk_space(used_percent: u64) -> Value {
    json!({"Event": "DiskSpace", "used_percent": used_percent})
}

/// `FocuserMove`: `working` where the focuser was, `complete` where it went.
pub fn focuser_move(state: &str, lapse_ms: u64, position: i64) -> Value {
    json!({"Event": "FocuserMove", "state": state, "lapse_ms": lapse_ms, "position": position, "route": ["View", "AutoFocus"]})
}

/// `AviRecord` (stock's name for the mp4 recording): `working` with `saved_frames` 0, `fail` with only `file_saved`, `cancel` with the
/// summary (`duration_sec` and `name` set).
pub fn avi_record(state: &str, lapse_ms: u64, saved_frames: Option<u64>, file_saved: bool, summary: Option<(f64, &str)>) -> Value {
    let mut v = json!({"Event": "AviRecord", "state": state, "lapse_ms": lapse_ms, "timelapse": timelapse(), "note": "mp4 record", "raw": false,
        "file_saved": file_saved, "route": ["View"]});
    if let Some(n) = saved_frames {
        v["saved_frames"] = json!(n);
    }
    if let Some((duration_sec, name)) = summary {
        v["duration_sec"] = json!(duration_sec);
        v["name"] = json!(name);
    }
    v
}
