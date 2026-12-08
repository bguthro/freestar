// SPDX-License-Identifier: GPL-3.0-or-later
//! The 4400 method table. Reply texts are those observed on a stock guider (`docs/validation/guider-reference.md`).
use crate::mount::{Mount, MountError};
use crate::protocol::{self, Request};
use crate::server::{Failure, Handler, Hub, Success};
use std::sync::atomic::{AtomicUsize, Ordering};

const SLEW_RATES: [&str; 8] = ["1X", "2X", "4X", "8X", "20X", "60X", "MAX/2", "MAX"];
const TRACK_MODES: [&str; 3] = ["Sidereal", "Solar", "Lunar"];

pub struct Guider {
    pub mount: Mount,
    /// The mount's marketing name, from the model table (`get_connected` reports it as `mount_name`).
    pub mount_name: String,
    slew_index: AtomicUsize,
}

fn f6(v: f64) -> String {
    format!("{v:.6}")
}

fn fail(e: MountError) -> Failure {
    e.failure()
}

impl Guider {
    pub fn new(mount: Mount, mount_name: &str) -> Guider {
        Guider { mount, mount_name: mount_name.to_owned(), slew_index: AtomicUsize::new(SLEW_RATES.len() - 1) }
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
            _ => Err((103, "method not found".into())),
        }
    }
}

#[cfg(test)]
#[path = "methods_tests.rs"]
mod tests;
