// SPDX-License-Identifier: GPL-3.0-or-later
//! Event constructors for the stack, exposure, dark library and focus. See the crate README for the conventions.
use serde_json::{json, Value};

/// What an `AutoFocus` event holds: `state` always, the rest by which outcome and which daemon sends it.
#[derive(Default)]
pub struct AutoFocus<'a> {
    pub state: &'a str,
    /// The route, when the event has one (the view daemon's carry `["View"]`).
    pub route: Option<&'a [&'a str]>,
    pub lapse_ms: Option<u64>,
    pub center_xy: Option<[u32; 2]>,
    pub error: Option<&'a str>,
    pub code: Option<i64>,
    /// The focus graph (`x_scale`, `y_scale`, `points`, `status_flag`).
    pub result: Option<Value>,
    pub position: Option<i64>,
    pub samples: Option<u64>,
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
    if let Some(x) = a.error {
        m.insert("error".into(), json!(x));
    }
    if let Some(x) = a.code {
        m.insert("code".into(), json!(x));
    }
    if let Some(x) = &a.result {
        m.insert("result".into(), x.clone());
    }
    if let Some(x) = a.position {
        m.insert("position".into(), json!(x));
    }
    if let Some(x) = a.samples {
        m.insert("samples".into(), json!(x));
    }
    if let Some(x) = a.detail {
        m.insert("detail".into(), json!(x));
    }
    if let Some(r) = a.route {
        m.insert("route".into(), json!(r));
    }
    v
}
