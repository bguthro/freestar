// SPDX-License-Identifier: GPL-3.0-or-later
//! The guiding methods of the 4400 server (spec `guider/guiding.md` R23 to R34a), backed by `guiding::Engine`.

use super::*;
use crate::guiding::{SetError, SettleSpec};

fn is_bool_or_int(v: &Value) -> bool {
    v.is_boolean() || v.is_i64() || v.is_u64()
}

fn truthy(v: &Value) -> bool {
    v.as_bool().unwrap_or_else(|| v.as_i64().map(|n| n != 0).unwrap_or(false))
}

/// `settle`: an object with `pixels` (arcseconds), `time` and `timeout` (whole seconds), all required (102).
fn settle_of(v: &Value) -> Result<SettleSpec, Failure> {
    let o = v.as_object().ok_or((107, "expected object param".to_string()))?;
    let get = |k: &str| o.get(k).and_then(|x| x.as_f64()).ok_or((102, "invalid params".to_string()));
    Ok(SettleSpec { arcsec: get("pixels")?, time: get("time")?.floor(), timeout: get("timeout")?.floor() })
}

/// The members of a positional or keyed request, by name or index.
fn arg<'a>(p: &'a Value, name: &str, index: usize) -> Option<&'a Value> {
    match p {
        Value::Object(o) => o.get(name),
        Value::Array(a) => a.get(index),
        _ => None,
    }
}

impl Guider {
    /// `None` when `req` is not a guiding method (the caller answers 103).
    pub(super) fn guiding_call(&self, req: &Request) -> Option<Result<Success, Failure>> {
        let e = self.engine.as_ref()?;
        let p = &req.params;
        let ok = |r: &str| Ok(Success::new(r));
        let yes_no = |b: bool| Ok(Success::new(if b { "true" } else { "false" }));
        Some(match req.method.as_str() {
            "set_connected" => {
                let o = match p.as_object() {
                    Some(o) => o,
                    None => return Some(Err((107, "expected object param".into()))),
                };
                // only JSON booleans act (R23)
                if let Some(b) = o.get("camera").and_then(|v| v.as_bool()) {
                    e.set_camera_connected(b);
                }
                ok("0")
            }
            "set_all_connected" => {
                let b = match p {
                    Value::Array(a) => a.first().and_then(|v| v.as_bool()),
                    v => v.as_bool(),
                };
                if let Some(b) = b {
                    e.set_camera_connected(b);
                }
                ok("0")
            }
            "loop" => e.r#loop().map(|_| Success::new("0")),
            "find_star" => e.find_star().map(|(x, y)| Success::new(format!("[{},{}]", f6(x), f6(y)))),
            "set_lock_position" => {
                let n = |i: usize, k: &str| arg(p, k, i).and_then(|v| v.as_f64()).ok_or((108, "expected float param".to_string()));
                let (x, y) = match (n(0, "x"), n(1, "y")) {
                    (Ok(x), Ok(y)) => (x, y),
                    (Err(e), _) | (_, Err(e)) => return Some(Err(e)),
                };
                if let Some(v) = arg(p, "exact", 2) {
                    if !v.is_boolean() {
                        return Some(Err((106, "expected bool param".into())));
                    }
                }
                e.set_lock_position(x, y).map(|_| Success::new("0"))
            }
            "get_lock_position" => ok(&e.lock_position().map(|(x, y)| format!("[{},{}]", f6(x), f6(y))).unwrap_or_else(|| "null".into())),
            "deselect_star" => {
                e.deselect_star();
                ok("0")
            }
            "guide" => {
                // keyed {"recalibrate":..,"settle":{..}}, or positional; the imager sends [settle, recalibrate]
                // and the spec lists [recalibrate, settle], so the settle object is found by its type.
                let (settle, recal) = match p {
                    Value::Object(o) => (o.get("settle"), o.get("recalibrate")),
                    Value::Array(a) => (a.iter().find(|v| v.is_object()), a.iter().find(|v| !v.is_object())),
                    _ => (None, None),
                };
                let settle = match settle {
                    Some(s) => match settle_of(s) {
                        Ok(s) => s,
                        Err(f) => return Some(Err(f)),
                    },
                    None => return Some(Err((107, "expected object param".into()))),
                };
                if let Some(r) = recal {
                    if !is_bool_or_int(r) {
                        return Some(Err((106, "expected bool param".into())));
                    }
                }
                e.guide(recal.map(truthy).unwrap_or(false), settle).map(|_| Success::new("0"))
            }
            "dither" => {
                let (amount, settle) = match p {
                    Value::Object(o) => (o.get("amount"), o.get("settle")),
                    Value::Array(a) => (a.first(), a.get(1)),
                    _ => (None, None),
                };
                let amount = match amount.and_then(|v| v.as_f64()) {
                    Some(a) => a,
                    None => return Some(Err((108, "expected float param".into()))),
                };
                let settle = match settle.map(settle_of) {
                    Some(Ok(s)) => s,
                    Some(Err(f)) => return Some(Err(f)),
                    None => return Some(Err((107, "expected object param".into()))),
                };
                e.dither(amount, settle).map(|_| Success::new("0"))
            }
            "set_paused" => {
                let paused = match arg(p, "paused", 0) {
                    Some(v) if is_bool_or_int(v) => truthy(v),
                    _ => return Some(Err((106, "expected bool param".into()))),
                };
                let mut full = false;
                if paused {
                    match arg(p, "type", 1) {
                        None | Some(Value::Null) => {}
                        Some(Value::String(t)) => full = t == "full",
                        Some(_) => return Some(Err((105, "expected string param".into()))),
                    }
                }
                e.set_paused(paused, full);
                ok("0")
            }
            "get_paused" => yes_no(e.paused()),
            "stop_capture" => {
                e.stop_capture();
                ok("0")
            }
            "clear_calibration" => {
                let which: Vec<String> = match p {
                    Value::Array(a) => a.iter().map(|v| v.as_str().unwrap_or("").to_ascii_lowercase()).collect(),
                    _ => vec!["both".into()],
                };
                if which.iter().any(|w| !matches!(w.as_str(), "mount" | "ao" | "both")) {
                    return Some(Err((109, "invalid calibration target".into())));
                }
                if which.is_empty() || which.iter().any(|w| w != "ao") {
                    e.clear_calibration();
                }
                ok("0")
            }
            "flip_calibration" => e.flip_calibration().map(|_| Success::new("0")),
            "get_calibrated" => yes_no(e.calibrated()),
            "set_auto_load_calibration" => match arg(p, "enable", 0).or(Some(p)).filter(|v| is_bool_or_int(v)) {
                Some(v) => {
                    e.set_auto_load(truthy(v));
                    ok("0")
                }
                None => Err((106, "expected bool param".into())),
            },
            "get_auto_load_calibration" => yes_no(e.auto_load()),
            "set_dec_guide_mode" => match arg(p, "mode", 0).or(Some(p)).and_then(|v| v.as_str()) {
                Some(m) => {
                    e.set_dec_mode(m);
                    ok("0")
                }
                None => Err((105, "expected string param".into())),
            },
            "get_dec_guide_mode" => ok(&format!("\"{}\"", e.dec_mode())),
            "get_algo_param_names" => match arg(p, "axis", 0).or(Some(p)).and_then(|v| v.as_str()).and_then(|a| e.algo_names(a)) {
                Some(n) => ok(&format!("[{}]", n.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join(","))),
                None => Err((105, "expected string param".into())),
            },
            "get_algo_param" => {
                let (axis, name) = match (arg(p, "axis", 0).and_then(|v| v.as_str()), arg(p, "name", 1).and_then(|v| v.as_str())) {
                    (Some(a), Some(n)) => (a, n),
                    _ => return Some(Err((105, "expected string param".into()))),
                };
                match e.algo_get(axis, name) {
                    Ok(v) => ok(&f6(v)),
                    Err(None) => Err((105, "expected string param".into())),
                    Err(Some(())) => Err((323, "get algo param failed".into())),
                }
            }
            "set_algo_param" => {
                let (axis, name) = match (arg(p, "axis", 0).and_then(|v| v.as_str()), arg(p, "name", 1).and_then(|v| v.as_str())) {
                    (Some(a), Some(n)) => (a, n),
                    _ => return Some(Err((105, "expected string param".into()))),
                };
                let value = match arg(p, "value", 2).and_then(|v| v.as_f64()) {
                    Some(v) => v,
                    None => return Some(Err((108, "expected float param".into()))),
                };
                match e.algo_set(axis, name, value) {
                    Ok(()) => ok("0"),
                    Err(None) => Err((105, "expected string param".into())),
                    Err(Some(SetError::OutOfRange)) | Err(Some(SetError::Unknown)) => Err((322, "set algo param failed".into())),
                }
            }
            _ => return None,
        })
    }
}
