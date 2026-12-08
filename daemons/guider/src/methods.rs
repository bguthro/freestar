// SPDX-License-Identifier: GPL-3.0-or-later
//! The 4400 method table. Reply texts are those observed on a stock guider (`docs/validation/guider-reference.md`).
use crate::mount::{Mount, MountError};
use crate::protocol::{self, Request};
use crate::server::{Failure, Handler, Hub, Success};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const SLEW_RATES: [&str; 8] = ["1X", "2X", "4X", "8X", "20X", "60X", "MAX/2", "MAX"];
const TRACK_MODES: [&str; 3] = ["Sidereal", "Solar", "Lunar"];

pub struct Guider {
    pub mount: Arc<Mount>,
    /// The mount's marketing name, from the model table (`get_connected` reports it as `mount_name`).
    pub mount_name: String,
    slew_index: AtomicUsize,
    state: Mutex<State>,
}

/// What the imager writes into the guider and the guider remembers.
#[derive(Default)]
struct State {
    guest_mode: bool,
    /// Pixel scale (arcsec per pixel) for camera slots 0 and 1, from `speed_move_ratio`.
    pix_scale: [Option<f64>; 2],
    /// The speed-move ratio: -1 unless `sel_wide_cam`, then tele scale over wide scale (INFERRED).
    ratio: f64,
}

const SETTINGS: &str = "{\"focallength\":0,\"cali_dur\":2000,\"max_dec_dur\":2000,\"max_ra_dur\":2000,\"max_cali_dist\":25,\"subframe\":false,\"lock_pos_sticky\":true,\"auto_load_calibration\":false,\"requires_dec_flip\":false,\"min_star_hfd\":1.000000,\"multi_star_mode\":true,\"use_dark\":false,\"snap_mode\":false}";

/// An object's params (the only shape the imager sends for these), or 107.
fn object(p: &Value) -> Result<&serde_json::Map<String, Value>, Failure> {
    p.as_object().ok_or((107, "expected object param".into()))
}

fn number(o: &serde_json::Map<String, Value>, k: &str) -> Result<f64, Failure> {
    o.get(k).and_then(|v| v.as_f64()).ok_or((108, "expected float param".into()))
}

fn f6(v: f64) -> String {
    format!("{v:.6}")
}

fn fail(e: MountError) -> Failure {
    e.failure()
}

impl Guider {
    pub fn new(mount: Arc<Mount>, mount_name: &str) -> Guider {
        Guider { mount, mount_name: mount_name.to_owned(), slew_index: AtomicUsize::new(SLEW_RATES.len() - 1), state: Mutex::new(State { ratio: -1.0, ..State::default() }) }
    }

    /// `ScopeTrack` as the stock guider sends it after a coordinate read when the tracking reason is an error.
    fn emit_track_event(&self, hub: &Hub) {
        if self.mount.status().is_err() {
            return;
        }
        if let Ok(Err((code, text))) = self.mount.tracking_reason() {
            hub.broadcast(&protocol::event(
                "ScopeTrack",
                &[
                    ("state", "\"off\""),
                    ("tracking", "false"),
                    ("manual", "false"),
                    ("error", &format!("\"{text}\"")),
                    ("code", &code.to_string()),
                    ("route", "[]"),
                ],
            ));
        }
    }

    fn move_name(status: &str) -> &'static str {
        match status.chars().last() {
            Some('2') => "ScopeGoto",
            Some('3') | Some('5') => "move",
            Some('4') => "ScopeHome",
            Some('6') => "clear_backlash",
            _ => "none",
        }
    }
}

impl Handler for Guider {
    fn call(&self, req: &Request, hub: &Hub) -> Result<Success, Failure> {
        let m = &self.mount;
        match req.method.as_str() {
            "scope_get_equ_coord" => {
                let (ra, dec) = m.equ_coord().map_err(fail)?;
                self.emit_track_event(hub);
                Ok(Success::new(format!("{{\"ra\":{},\"dec\":{}}}", f6(ra), f6(dec))))
            }
            "scope_get_state" => {
                let (alt, az) = m.horiz_coord().map_err(fail)?;
                let (ra, dec) = m.equ_coord().map_err(fail)?;
                Ok(Success::new(format!("{{\"alt\":{},\"az\":{},\"ra\":{},\"dec\":{}}}", f6(alt), f6(az), f6(ra), f6(dec))))
            }
            "scope_get_horiz_coord" => {
                let (alt, az) = m.horiz_coord().map_err(fail)?;
                Ok(Success::new(format!("[{},{}]", f6(alt), f6(az))))
            }
            "scope_is_moving" => {
                let s = m.status().map_err(fail)?;
                Ok(Success::new(format!("\"{}\"", Self::move_name(&s))))
            }
            "scope_get_mode" => {
                let s = m.status().map_err(fail)?;
                let mode = if s.contains('G') {
                    "eq"
                } else if s.contains('Z') {
                    "az"
                } else {
                    "none"
                };
                Ok(Success::new(format!("\"{mode}\"")))
            }
            "scope_get_track_state" => {
                let tracking = !m.status().map_err(fail)?.contains('n');
                let mut ok = Success::new(if tracking { "true" } else { "false" });
                if !tracking {
                    if let Ok(Err((code, text))) = m.tracking_reason() {
                        ok = ok.with("track_error", format!("\"{text}\"")).with("track_code", code.to_string());
                    }
                }
                Ok(ok)
            }
            "scope_get_pierside" => {
                let side = match m.pier_side().map_err(fail)? {
                    Some(false) => "east",
                    Some(true) => "west",
                    None => "unknown",
                };
                Ok(Success::new(format!("\"{side}\"")))
            }
            "scope_get_track_mode" => {
                let i = m.tracking_mode_index().map_err(fail)?.min(TRACK_MODES.len() - 1);
                let list: Vec<String> = TRACK_MODES.iter().map(|n| format!("\"{n}\"")).collect();
                Ok(Success::new(format!("{{\"name\":\"{}\",\"list\":[{}],\"index\":{}}}", TRACK_MODES[i], list.join(","), i)))
            }
            "scope_get_slew_rate" => {
                let list: Vec<String> = SLEW_RATES.iter().map(|n| format!("\"{n}\"")).collect();
                Ok(Success::new(format!("{{\"list\":[{}],\"index\":{}}}", list.join(","), self.slew_index.load(Ordering::Relaxed))))
            }
            "scope_abort_slew" => {
                m.send_only(":Q#").map_err(fail)?;
                Ok(Success::new("0"))
            }
            "test_connection" => Ok(Success::new("\"server connected!\"")),
            "get_connected" => Ok(Success::new(if m.is_connected() {
                format!("{{\"mount\":0,\"mount_name\":\"{}\"}}", self.mount_name)
            } else {
                "{}".to_owned()
            })),
            "get_app_state" => Ok(Success::new("\"Stopped\"")),
            "get_setting" => Ok(Success::new(SETTINGS)),
            "set_setting" => {
                let o = object(&req.params)?;
                let g = o.get("guest_mode").and_then(|v| v.as_bool()).ok_or((106, "expected bool param".to_string()))?;
                self.state.lock().unwrap_or_else(|e| e.into_inner()).guest_mode = g;
                Ok(Success::new("0"))
            }
            "speed_move_ratio" => {
                let o = object(&req.params)?;
                let cam = number(o, "cam_id")?;
                let scale = number(o, "pix_scale")?;
                let wide = match o.get("sel_wide_cam") {
                    Some(Value::Bool(b)) => *b,
                    Some(v) => v.as_f64().map(|n| n != 0.0).ok_or((106, "expected bool param".to_string()))?,
                    None => return Err((106, "expected bool param".into())),
                };
                if cam != 0.0 && cam != 1.0 {
                    return Err((109, "unexpected param".into()));
                }
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.pix_scale[cam as usize] = Some(scale);
                st.ratio = match (wide, st.pix_scale[0], st.pix_scale[1]) {
                    (true, Some(t), Some(w)) if w > 0.0 => t / w,
                    (true, _, _) => return Err((300, "internal error".into())),
                    _ => -1.0,
                };
                Ok(Success::new("0"))
            }
            "scan_am5" => Err((210, "not supported".into())),
            "get_mount_list" => Ok(Success::new(format!("[\"{}\"]", self.mount_name))),
            "can_goto" => Ok(Success::new("true")),
            "get_pixel_scale" => Ok(Success::new("null")),
            "scope_get_cap" => Ok(Success::new(
                "[\"position\",\"park\",\"sync\",\"time\",\"location\",\"move\",\"move_timed\",\"ctrl_track\",\"goto\",\"track_mode\",\"horiz_coord\"]",
            )),
            _ => Err((103, "method not found".into())),
        }
    }
}

#[cfg(test)]
#[path = "methods_tests.rs"]
mod tests;
