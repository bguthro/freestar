// SPDX-License-Identifier: GPL-3.0-or-later
//! Event constructors for the stack, exposure, dark library and focus. See the crate README for the conventions.
use serde_json::{json, Value};

/// What an `AutoFocus` event holds: `state` always, the rest by which outcome and which daemon sends it.
#[derive(Default)]
pub struct AutoFocus<'a> {
    pub state: &'a str,
    /// The route, when the event has one (the view daemon's carry `["View"]`).
    pub route: Option<Value>,
    pub lapse_ms: Option<u64>,
    pub center_xy: Option<[u32; 2]>,
    pub error: Option<&'a str>,
    pub code: Option<i64>,
    /// The focus graph (`x_scale`, `y_scale`, `points`, `status_flag`).
    pub result: Option<Value>,
    pub position: Option<i64>,
    /// The measured `(position, sharpness)` points.
    pub samples: Option<Vec<(i64, f64)>>,
    pub detail: Option<&'a str>,
}

/// An `AutoFocus` event, from the view daemon (camera) or the stack daemon (imaging).
pub fn auto_focus(a: &AutoFocus) -> Value {
    let mut v = json!({"Event": "AutoFocus", "state": a.state});
    let m = v.as_object_mut().expect("an object");
    if let Some(x) = a.lapse_ms {
        m.insert("lapse_ms".into(), json!(x));
    }
    if let Some(x) = a.center_xy {
        m.insert("center_xy".into(), json!(x));
    }
    if let Some(r) = &a.route {
        m.insert("route".into(), r.clone());
    }
    if let Some(x) = a.code {
        m.insert("code".into(), json!(x));
    }
    if let Some(x) = a.error {
        m.insert("error".into(), json!(x));
    }
    if let Some(x) = &a.result {
        m.insert("result".into(), x.clone());
    }
    if let Some(x) = a.position {
        m.insert("position".into(), json!(x));
    }
    if let Some(x) = &a.samples {
        m.insert("samples".into(), json!(x));
    }
    if let Some(x) = a.detail {
        m.insert("detail".into(), json!(x));
    }
    v
}

/// `Stack start`, the second of the two events that open a stack.
pub fn stack_start() -> Value {
    json!({"Event": "Stack", "state": "start"})
}

/// `Stack working` of a continuous capture: the opening one has `lapse_ms` 0, the per-frame one none.
pub fn stack_working_continuous(lapse_ms: Option<u64>, cont_capt_frame: u64) -> Value {
    let mut v = json!({"Event": "Stack", "state": "working", "cont_capt_frame": cont_capt_frame, "route": ["View"]});
    if let Some(l) = lapse_ms {
        v["lapse_ms"] = json!(l);
    }
    v
}

/// `Stack working` (the opening one has `frame_errcode` -1) or `cancel` of a stack; a cancel names the saved file when there is one.
pub fn stack_report(state: &str, lapse_ms: u64, frame_errcode: i64, stacked_frame: u64, dropped_frame: u64, can_annotate: bool, file_name: Option<&str>) -> Value {
    let mut v = json!({"Event": "Stack", "state": state, "lapse_ms": lapse_ms, "frame_errcode": frame_errcode, "stacked_frame": stacked_frame,
        "dropped_frame": dropped_frame, "can_annotate": can_annotate, "route": ["View"]});
    if let Some(n) = file_name {
        v["file_name"] = json!(n);
    }
    v
}

/// The stack's report after one frame; `dropped_reason` is ours (null when the frame was stacked).
pub fn stack_frame_report(state: &str, lapse_ms: u64, frame_errcode: i64, stacked_frame: u64, dropped_frame: u64, can_annotate: bool, dropped_reason: Option<&str>) -> Value {
    json!({"Event": "Stack", "state": state, "lapse_ms": lapse_ms, "frame_errcode": frame_errcode, "stacked_frame": stacked_frame,
        "dropped_frame": dropped_frame, "can_annotate": can_annotate, "dropped_reason": dropped_reason, "route": ["View"]})
}

/// `Stack frame_complete` of a light frame. A normal stack's has the processing time (`lapse_ms`) and no route; a continuous capture's has
/// the route `["View"]` (`lapse_ms` None). `too_few_stars` adds the error 263 stock reports for a dropped frame.
pub fn stack_frame_complete(stacked_frame: u64, dropped_frame: u64, total_frame: u64, lapse_ms: Option<u64>, too_few_stars: bool) -> Value {
    let mut v = json!({"Event": "Stack", "state": "frame_complete", "frame_type": "light", "stacked_frame": stacked_frame,
        "dropped_frame": dropped_frame, "total_frame": total_frame});
    match lapse_ms {
        Some(l) => v["lapse_ms"] = json!(l),
        None => v["route"] = json!(["View"]),
    }
    if too_few_stars {
        v["error"] = json!("stack error, too few stars");
        v["code"] = json!(263);
    }
    v
}

/// `Stack fail` after the camera failed (ours).
pub fn stack_fail_camera(lapse_ms: u64, stacked_frame: u64, dropped_frame: u64, can_annotate: bool) -> Value {
    json!({"Event": "Stack", "state": "fail", "error": "camera failed", "code": 207, "lapse_ms": lapse_ms, "stacked_frame": stacked_frame,
        "dropped_frame": dropped_frame, "can_annotate": can_annotate})
}

/// `Stack fail` at the end of a continuous capture that stacked nothing.
pub fn stack_fail_continuous(cont_capt_frame: u64) -> Value {
    json!({"Event": "Stack", "state": "fail", "error": "stack error, too few stars", "code": 263, "cont_capt_frame": cont_capt_frame, "route": ["View"]})
}

/// `Stack complete` at the end of a continuous capture.
pub fn stack_complete_continuous(cont_capt_frame: u64, stacked_frame: u64, dropped_frame: u64) -> Value {
    json!({"Event": "Stack", "state": "complete", "cont_capt_frame": cont_capt_frame, "stacked_frame": stacked_frame, "dropped_frame": dropped_frame,
        "route": ["View"]})
}

/// `Exposure working` or `complete` of a stack's exposure.
pub fn exposure_run(state: &str, lapse_ms: u64, exp_ms: f64) -> Value {
    json!({"Event": "Exposure", "state": state, "lapse_ms": lapse_ms, "exp_ms": exp_ms, "port": 4700, "route": ["View", "Stack"]})
}

/// `Exposure cancel` of a stack's exposure.
pub fn exposure_cancel() -> Value {
    json!({"Event": "Exposure", "state": "cancel", "port": 4700, "route": ["View", "Stack"]})
}

/// `Exposure` on the stack page: `downloading` or `complete`.
pub fn exposure_page(state: &str) -> Value {
    json!({"Event": "Exposure", "page": "stack", "state": state})
}

/// `Exposure` on the stack page as an exposure starts.
pub fn exposure_page_start(exp_us: u64, gain: u64) -> Value {
    json!({"Event": "Exposure", "page": "stack", "state": "start", "exp_us": exp_us, "gain": gain})
}

/// `Exposure` on the stack page when the frame in flight is interrupted.
pub fn exposure_page_fail(error: &str, code: i64) -> Value {
    json!({"Event": "Exposure", "page": "stack", "state": "fail", "error": error, "code": code})
}

/// `Exposure` of a single exposure job: `working`, then `complete` (with the file) or `cancel`.
pub fn exposure_single(state: &str, lapse_ms: u64, file_name: Option<&str>) -> Value {
    let mut v = json!({"Event": "Exposure", "state": state, "lapse_ms": lapse_ms});
    if let Some(n) = file_name {
        v["file_name"] = json!(n);
    }
    v
}

/// The `Exposure working` event in the reply to a single exposure request.
pub fn exposure_reply(state: &str) -> Value {
    json!({"Event": "Exposure", "state": state})
}

/// `DarkLibrary working`: the run's progress.
pub fn dark_library_working(count: u64, frames: u64, percent: f64, lapse_ms: u64) -> Value {
    json!({"Event": "DarkLibrary", "state": "working", "count": count, "frames": frames, "percent": percent, "lapse_ms": lapse_ms, "route": ["View"]})
}

/// `DarkLibrary cancel`, with the frames taken.
pub fn dark_library_cancel(lapse_ms: u64, frames: u64) -> Value {
    json!({"Event": "DarkLibrary", "state": "cancel", "lapse_ms": lapse_ms, "frames": frames, "route": ["View"]})
}

/// `DarkLibrary complete`, with the master's file name.
pub fn dark_library_complete(lapse_ms: u64, file_name: &str) -> Value {
    json!({"Event": "DarkLibrary", "state": "complete", "file_name": file_name, "percent": 100.0, "lapse_ms": lapse_ms, "route": ["View"]})
}

/// `DarkLibrary fail`.
pub fn dark_library_fail(lapse_ms: u64, error: &str) -> Value {
    json!({"Event": "DarkLibrary", "state": "fail", "error": error, "lapse_ms": lapse_ms, "route": ["View"]})
}

/// `CreateCalibFrame`: a bias or flat run. `custom` is the exposure in microseconds, the mean ADU and the type (`bias`, `flat_IR`,
/// `flat_LP`), sent only for a run whose request named a type; `failure` is the code and message of a `fail`.
pub fn create_calib_frame(state: &str, lapse_ms: u64, custom: Option<(u64, u64, &str)>, failure: Option<(i64, &str)>) -> Value {
    let mut v = json!({"Event": "CreateCalibFrame", "state": state, "lapse_ms": lapse_ms});
    if let Some((exp_us, adu, kind)) = custom {
        v["exp_us"] = json!(exp_us);
        v["adu"] = json!(adu);
        v["type"] = json!(kind);
    }
    if let Some((code, error)) = failure {
        v["code"] = json!(code);
        v["error"] = json!(error);
    }
    v
}

/// The hot-pixel run (`start_create_hpc`): `hpc_num` pixels mapped on `complete`, a code and reason on `fail`.
pub fn create_hpc(state: &str, lapse_ms: u64, hpc_num: Option<u64>, failure: Option<(i64, &str)>) -> Value {
    let mut v = json!({"Event": "CreateHPC", "state": state, "lapse_ms": lapse_ms});
    if let Some(n) = hpc_num {
        v["hpc_num"] = json!(n);
    }
    if let Some((code, error)) = failure {
        v["code"] = json!(code);
        v["error"] = json!(error);
    }
    v
}

/// `DarkLibrary working` as the front reports it while the camera's initialize sequence makes its dark.
pub fn dark_library_progress(lapse_ms: u64, percent: f64) -> Value {
    json!({"Event": "DarkLibrary", "state": "working", "lapse_ms": lapse_ms, "percent": percent, "route": ["View"]})
}

/// `Stack fail` from the front when the camera's initialize sequence cannot start (a request refused).
pub fn stack_fail_refused(error: &str, code: i64) -> Value {
    json!({"Event": "Stack", "state": "fail", "error": error, "code": code, "route": ["View"]})
}
