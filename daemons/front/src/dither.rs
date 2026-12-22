// SPDX-License-Identifier: GPL-3.0-or-later
//! The stack's dither, as stock does it: with the app's `stack_dither` on, the mount takes a small step (`scope_fine_move`) every
//! `interval` good frames, so the fixed pattern of the sensor does not line up from frame to frame. Under the hand-over the stack
//! daemon runs the stack and the mount is the guider's, so the front reads the setting from stock when a stack starts, watches the
//! stack's good-frame count and sends the steps.
//!
//! How a distance in pixels becomes a `scope_fine_move` speed is not known yet (night work, `docs/superpowers/specs/2026-12-22-stack-dither-design.md`):
//! it is `dither_speed_per_pixel` in `front.json`, and while that is 0 the mount is never moved.
use crate::mount::Mount;
use serde_json::Value;
use std::time::Duration;

/// What the app asked for: the distance in pixels and the good frames between two steps.
#[derive(Debug, PartialEq)]
pub(crate) struct Settings {
    pub(crate) pix: f64,
    pub(crate) interval: u64,
}

/// The calibration and the mount the steps go to.
#[derive(Clone, Copy)]
pub(crate) struct Dither {
    pub(crate) mount: Mount,
    pub(crate) speed_per_pixel: f64,
}

/// A watch ends once the stack has not been running this many looks in a row.
const GONE_LOOKS: u32 = 5;
const POLL: Duration = Duration::from_secs(1);
/// A step is over when the mount has stopped, which takes seconds; the same limit as an aborted slew.
const STEP_LIMIT: Duration = crate::mount::IDLE_LIMIT;

/// The member `stack_dither` of stock's `get_setting`, if it is on and asks for a step.
pub(crate) fn settings(setting: &Value) -> Option<Settings> {
    let d = setting.get("stack_dither")?;
    let pix = d["pix"].as_f64().filter(|p| p.is_finite() && *p > 0.0)?;
    let interval = d["interval"].as_u64().filter(|i| *i > 0)?;
    (d["enable"] == true).then_some(Settings { pix, interval })
}

/// Point `n` of the pattern, in pixels from the target: the target itself first, then a spiral at the golden angle whose radius wanders
/// between half the distance and all of it, so no two points are alike and none is further than the distance.
pub(crate) fn point(n: u64, pix: f64) -> (f64, f64) {
    if n == 0 {
        return (0.0, 0.0);
    }
    let angle = n as f64 * 2.399_963_229_728_653;
    let radius = pix * (0.5 + 0.5 * (n as f64 * 0.618_033_988_749_895).fract());
    (radius * angle.cos(), radius * angle.sin())
}

/// The step from point `n - 1` to point `n`: steps from point to point, not from the target, keep the stack on the target.
pub(crate) fn delta(n: u64, pix: f64) -> (f64, f64) {
    let (a, b) = (point(n - 1, pix), point(n, pix));
    (b.0 - a.0, b.1 - a.1)
}

/// A step in pixels as the `speed` pair of `scope_fine_move`; None while there is no calibration.
pub(crate) fn speed(step: (f64, f64), per_pixel: f64) -> Option<[f64; 2]> {
    (per_pixel.is_finite() && per_pixel > 0.0).then_some([step.0 * per_pixel, step.1 * per_pixel])
}

/// Watches the stack and steps: `stacked` is the good-frame count, or None while no stack runs; `step` moves the mount by pixels and
/// waits for it to stop, false if it could not. Ends when the stack has, or when `canceled`.
pub(crate) fn run(settings: Settings, stacked: &dyn Fn() -> Option<u64>, step: &dyn Fn(f64, f64) -> bool, canceled: &dyn Fn() -> bool, poll: Duration) {
    let (mut last, mut steps, mut gone) = (None::<u64>, 0u64, 0u32);
    loop {
        if canceled() {
            return;
        }
        match stacked() {
            None => {
                gone += 1;
                if gone >= GONE_LOOKS {
                    return;
                }
            }
            Some(n) => {
                gone = 0;
                // counted from the first look, and from the start again when the stack has started over
                let base = last.filter(|l| n >= *l).unwrap_or(n);
                last = Some(base);
                if n >= base + settings.interval {
                    last = Some(n);
                    steps += 1;
                    let (dx, dy) = delta(steps, settings.pix);
                    if !step(dx, dy) {
                        crate::warn_once("dither-step", "a dither step did not go through; the stack goes on without it");
                    }
                }
            }
        }
        std::thread::sleep(poll);
    }
}

impl Dither {
    /// Starts the watch on a thread of its own, if the app has dither on and the mount is calibrated. `stack` is the stack daemon's
    /// socket, `stock` the imager the setting is read from, and `canceled` ends the watch when a client stops the capture.
    pub(crate) fn watch(self, stack: std::path::PathBuf, stock: std::net::SocketAddr, canceled: impl Fn() -> bool + Send + 'static) {
        if speed((1.0, 1.0), self.speed_per_pixel).is_none() {
            return;
        }
        let work = move || {
            let Some(s) = crate::initialize::stock_call(stock, "get_setting", serde_json::json!({})).as_ref().and_then(settings) else { return };
            let stacked = || {
                let r = crate::backend::call(&stack, "get_stack_state", &serde_json::json!({}), crate::backend::CALL_TIMEOUT).ok()?;
                (r["result"]["stacking"] == true).then(|| r["result"]["stacked_frame"].as_u64()).flatten()
            };
            let step = |dx: f64, dy: f64| {
                let Some(v) = speed((dx, dy), self.speed_per_pixel) else { return false };
                let before = self.mount.position();
                if self.mount.fine_move(v).is_err() {
                    return false;
                }
                self.mount.wait_idle(STEP_LIMIT, &canceled);
                // what the mount says it moved by, for the calibration: the difference only, in arcseconds
                if let (Some(a), Some(b)) = (before, self.mount.position()) {
                    eprintln!("freestar-front: dither step of {dx:.1}, {dy:.1} px at speed {:.2}, {:.2}: the mount reports {:.1}, {:.1} arcsec of RA (not scaled by the declination) and Dec", v[0], v[1], (b.0 - a.0) * 54_000.0, (b.1 - a.1) * 3_600.0);
                }
                true
            };
            run(s, &stacked, &step, &canceled, POLL);
        };
        if std::thread::Builder::new().name("front-dither".into()).spawn(work).is_err() {
            crate::warn_once("dither-thread", "the dither watch could not start");
        }
    }
}

#[cfg(test)]
#[path = "dither_tests.rs"]
mod tests;
