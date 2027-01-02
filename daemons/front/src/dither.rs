// SPDX-License-Identifier: GPL-3.0-or-later
//! The stack's dither, as stock does it: with the app's `stack_dither` on, the mount takes a small step (`scope_fine_move`) every
//! `interval` good frames, so the fixed pattern of the sensor does not line up from frame to frame. Under the hand-over the stack
//! daemon runs the stack and the mount is the guider's, so the front reads the setting from stock when a stack starts, watches the
//! stack's good-frame count and sends the steps.
//!
//! How a distance in pixels becomes a `scope_fine_move` speed was measured on the sky (`docs/superpowers/specs/2026-12-22-stack-dither-design.md`):
//! it is `dither_speed_per_pixel` in `front.json` (0.15 unless set; 0 never moves the mount).
//!
//! The declination gears have about 15 arcmin of play that is there on some nights and not on others, and the mount reports the move
//! either way (D110). So a declination step is checked against the stars: the stack daemon says where each frame lies, and while the
//! sky has not moved, the mount is pushed further the same way.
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
    /// See `wobble.rs`; 0 for none.
    pub(crate) wobble_period: f64,
}

/// A watch ends once the stack has not been running this many looks in a row.
const GONE_LOOKS: u32 = 5;
const POLL: Duration = Duration::from_secs(1);
/// A step is over when the mount has stopped, which takes seconds; the same limit as an aborted slew.
const STEP_LIMIT: Duration = crate::mount::IDLE_LIMIT;

/// A push while the declination play is being taken up: 3 arcmin, in pixels.
const PUSH_PX: f64 = 75.0;
/// The most pushes after one step, 18 arcmin: a little over the play seen.
const PUSHES: usize = 6;
/// A declination step shorter than this (pixels) is not checked: drift between frames is too near it.
const CHECK_PX: f64 = 15.0;
/// The longest wait for the frames that show where a move left the field.
const FRAME_WAIT: Duration = Duration::from_secs(150);

/// Moves `dy` pixels of declination and, while the field is still within half of it of `from` (where it was), pushes the same way
/// again. `look` is where the field is once a new frame shows it, None if that cannot be told (nothing more is moved then).
/// False if a move failed.
fn take_up(dy: f64, reach: f64, from: (f64, f64), mv: &dyn Fn(f64) -> bool, look: &dyn Fn() -> Option<(f64, f64)>) -> bool {
    if !mv(dy) {
        return false;
    }
    for _ in 0..PUSHES {
        // only the distance is looked at, so how the sensor lies to the mount's axes does not matter
        let Some(at) = look() else { break };
        if (at.0 - from.0).hypot(at.1 - from.1) >= dy.abs().min(PUSH_PX) / 2.0 {
            break;
        }
        if !mv(PUSH_PX.min(reach).copysign(dy)) {
            return false;
        }
    }
    true
}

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

/// The most speed units the guider moves one axis in one `scope_fine_move` (it clamps a move to 16, after scaling x by 1/cos(altitude)),
/// less a margin for its rounding.
const MAX_UNITS: f64 = 15.0;

/// The most pixels a step can go along each axis at this altitude (degrees) before the guider would cut it short: x is scaled by
/// 1/cos(altitude) there, with the factor held at 10 from 85 degrees up.
pub(crate) fn reach(per_pixel: f64, altitude: f64) -> (f64, f64) {
    let c = altitude.abs().min(85.0).to_radians().cos();
    let factor = if c > 0.1 { 1.0 / c } else { 10.0 };
    (MAX_UNITS / (factor * per_pixel), MAX_UNITS / per_pixel)
}

/// A step in pixels as the `speed` pair of `scope_fine_move`; None while there is no calibration.
pub(crate) fn speed(step: (f64, f64), per_pixel: f64) -> Option<[f64; 2]> {
    (per_pixel.is_finite() && per_pixel > 0.0).then_some([step.0 * per_pixel, step.1 * per_pixel])
}

/// Whether the mount's positions (RA hours, Dec degrees) before and after a step are a degree or more apart on either axis: a step is a
/// few arcminutes, so this one did something else.
pub(crate) fn strayed(before: (f64, f64), after: (f64, f64)) -> bool {
    let ra = (after.0 - before.0 + 12.0).rem_euclid(24.0) - 12.0;
    (ra * 15.0).abs() >= 1.0 || (after.1 - before.1).abs() >= 1.0
}

/// Watches the stack and steps: `stacked` is the good-frame count, or None while no stack runs; `step` moves the mount by pixels, waits
/// for it to stop and says how far it went (it may go less than asked), or None if it could not. Each step is asked from where the mount
/// is to the next point of the pattern, so a step that was cut short is made up by the next one and the stack never walks off the target.
/// Ends when the stack has, or when `canceled`.
pub(crate) fn run(settings: Settings, stacked: &dyn Fn() -> Option<u64>, step: &dyn Fn(f64, f64) -> Option<(f64, f64)>, canceled: &dyn Fn() -> bool, poll: Duration) {
    let (mut last, mut steps, mut gone, mut at) = (None::<u64>, 0u64, 0u32, (0.0, 0.0));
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
                if n >= base.saturating_add(settings.interval) {
                    last = Some(n);
                    // a stop that came while the count was read is not stepped after
                    if canceled() {
                        return;
                    }
                    steps += 1;
                    let goal = point(steps, settings.pix);
                    match step(goal.0 - at.0, goal.1 - at.1) {
                        Some((dx, dy)) => at = (at.0 + dx, at.1 + dy),
                        None => crate::warn_once("dither-step", "a dither step did not go through; the stack goes on without it"),
                    }
                }
            }
        }
        std::thread::sleep(poll);
    }
}

/// Puts `setting` into stock's `stack_dither` once stock answers, asking up to `tries` times `wait` apart. Stock does not keep the setting
/// across a restart; what a client sets afterwards stands.
pub fn seed_stock(stock: std::net::SocketAddr, setting: &Value, wait: Duration, tries: u32) {
    for _ in 0..tries {
        if crate::initialize::stock_call(stock, "get_setting", serde_json::json!({})).is_some()
            && crate::initialize::stock_call(stock, "set_setting", serde_json::json!({ "stack_dither": setting })).is_some()
        {
            return;
        }
        std::thread::sleep(wait);
    }
    crate::warn_once("dither-seed", "stock did not take the dither setting; its own stands");
}

impl Dither {
    /// Starts the watch on a thread of its own, if the app has dither on and the mount is calibrated. `stack` is the stack daemon's
    /// socket, `stock` the imager the setting is read from, and `canceled` ends the watch when a client stops the view or a newer watch
    /// replaces it (a stack that ends any other way ends it after a few looks at a stack that is not there).
    pub(crate) fn watch(self, stack: std::path::PathBuf, stock: std::net::SocketAddr, canceled: impl Fn() -> bool + Send + 'static) {
        if speed((1.0, 1.0), self.speed_per_pixel).is_none() {
            return;
        }
        let work = move || {
            let Some(s) = crate::initialize::stock_call(stock, "get_setting", serde_json::json!({})).as_ref().and_then(settings) else { return };
            let state = || {
                let r = crate::backend::call(&stack, "get_stack_state", &serde_json::json!({}), crate::backend::CALL_TIMEOUT).ok()?;
                (r["result"]["stacking"] == true).then(|| r["result"].clone())
            };
            let stacked = || state()?["stacked_frame"].as_u64();
            let offset = |s: &Value| Some((s["offset"][0].as_f64()?, s["offset"][1].as_f64()?));
            let astray = std::cell::Cell::new(false);
            let stopped = || astray.get() || canceled();
            // one move of the mount by pixels, waited for; false if it did not go
            let moves = |dx: f64, dy: f64| {
                let Some(v) = speed((dx, dy), self.speed_per_pixel) else { return false };
                if stopped() {
                    return false;
                }
                let before = self.mount.position();
                // the stack leaves out any frame exposed while the mount moves
                let moving = |m: bool| drop(crate::backend::call(&stack, "mount_moving", &serde_json::json!({ "moving": m }), crate::backend::CALL_TIMEOUT));
                moving(true);
                let moved = self.mount.fine_move(v);
                if moved.is_ok() {
                    // not cut short by a stop: a new stack would take a frame while the mount still moves
                    self.mount.wait_idle(STEP_LIMIT, &|| false);
                }
                moving(false);
                if moved.is_err() {
                    return false;
                }
                // what the mount says it moved by, for the calibration: the difference only, in arcseconds
                if let (Some(a), Some(b)) = (before, self.mount.position()) {
                    eprintln!("freestar-front: dither step of {dx:.1}, {dy:.1} px at speed {:.2}, {:.2}: the mount reports {:.1}, {:.1} arcsec of RA (not scaled by the declination) and Dec", v[0], v[1], (b.0 - a.0) * 54_000.0, (b.1 - a.1) * 3_600.0);
                    if strayed(a, b) {
                        eprintln!("freestar-front: that dither step moved the mount a degree or more: no more steps in this stack");
                        astray.set(true);
                    }
                }
                true
            };
            // where the field is after a move: the second new frame, since the first may have been exposed before it and still been
            // in the works when it was counted from
            let look = || {
                let (first, end) = (stacked()?, std::time::Instant::now() + FRAME_WAIT);
                while !stopped() && std::time::Instant::now() < end {
                    std::thread::sleep(POLL);
                    let s = state()?;
                    if s["stacked_frame"].as_u64()? >= first + 2 {
                        return offset(&s);
                    }
                }
                None
            };
            let step = |dx: f64, dy: f64| {
                // the guider clamps a move, so a step is cut to what it will take at this altitude, and the rest is left to the next step
                let (rx, ry) = reach(self.speed_per_pixel, self.mount.altitude()?);
                let (dx, dy) = (dx.clamp(-rx, rx), dy.clamp(-ry, ry));
                // declination goes on its own first when it is to be checked against the stars
                let from = (dy.abs() >= CHECK_PX).then(|| offset(&state()?)).flatten();
                let went = match from {
                    Some(from) => take_up(dy, ry, from, &|v| moves(0.0, v), &look) && (dx == 0.0 || moves(dx, 0.0)),
                    None => moves(dx, dy),
                };
                went.then_some((dx, dy))
            };
            run(s, &stacked, &step, &stopped, POLL);
        };
        if std::thread::Builder::new().name("front-dither".into()).spawn(work).is_err() {
            crate::warn_once("dither-thread", "the dither watch could not start");
        }
    }
}

#[cfg(test)]
#[path = "dither_tests.rs"]
mod tests;
