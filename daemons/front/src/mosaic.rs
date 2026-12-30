// SPDX-License-Identifier: GPL-3.0-or-later
//! The app's mosaic under the hand-over (design `2026-12-21-mosaic-design.md`): the centers of a canvas of the frame times `scale`, turned by `angle`,
//! and the plan that visits them.
use serde_json::{json, Value};

/// The frame on the sky, degrees: 1080 by 1920 pixels at 2.39 arcsec.
const FRAME_W_DEG: f64 = 0.717;
const FRAME_H_DEG: f64 = 1.275;
/// Every footprint, whatever the field rotation of the alt-az mount turns it to, contains this disk (half the short side).
const DISK_RADIUS: f64 = FRAME_W_DEG / 2.0;
/// The center spacing that covers a canvas whatever the rotation: a square cell of this side sits inside the disk.
const PITCH: f64 = 0.5;
/// The largest canvas the app offers, in frames.
const MAX_SCALE: f64 = 2.0;
/// The frames stacked at each center (stock's `per_position`).
pub(crate) const FRAMES_PER_CENTER: u64 = 4;
/// The stack exposure when the app's setting cannot be read: its default.
const EXPOSURE_MS: u64 = 10_000;
/// An always-open window for the plan's items (two days, in minutes from the plan's local midnight): a mosaic runs when it is started, not at a clock time.
const WINDOW_MIN: u64 = 2880;

/// The app's `mosaic` object, when it is on.
#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) struct Mosaic {
    pub(crate) scale: f64,
    /// Position angle of the canvas, degrees from north through east.
    pub(crate) angle: f64,
}

/// `Some` when the request's `mosaic` is enabled as the firmware enables it: `|scale| > 1.01` or `|angle| > 0.1`, with both given (a missing `scale` or a
/// missing `angle` after it is the firmware's 102, here no mosaic).
pub(crate) fn parse(params: &Value) -> Option<Mosaic> {
    let m = params.get("mosaic")?;
    let scale = m.get("scale")?.as_f64().filter(|s| s.is_finite())?;
    let angle = m.get("angle")?.as_f64().filter(|a| a.is_finite())?;
    // the app offers 1.0 to 2.0: more would plan thousands of centers, and the compositor's canvas would not fit in memory
    (scale.abs() > 1.01 || angle.abs() > 0.1).then_some(Mosaic { scale: scale.abs().clamp(1.0, MAX_SCALE), angle })
}

/// Sky position (RA hours, Dec degrees) `east` and `north` degrees from a center, on the tangent plane.
fn offset(ra_hours: f64, dec: f64, east: f64, north: f64) -> (f64, f64) {
    let (xi, eta) = (east.to_radians(), north.to_radians());
    let (ra0, dec0) = ((ra_hours * 15.0).to_radians(), dec.to_radians());
    let rho = xi.hypot(eta);
    if rho == 0.0 {
        return (ra_hours, dec);
    }
    let c = rho.atan();
    let d = (c.cos() * dec0.sin() + eta * c.sin() * dec0.cos() / rho).asin();
    let ra = ra0 + (xi * c.sin()).atan2(rho * dec0.cos() * c.cos() - eta * dec0.sin() * c.sin());
    ((ra.to_degrees() / 15.0).rem_euclid(24.0), d.to_degrees())
}

/// Lattice points along an axis of half-extent `half` (degrees), `PITCH` apart: the fewest that reach both ends, any slack going
/// outward so the canvas corners are covered when the field is turned (D75).
fn lattice(half: f64) -> Vec<f64> {
    let n = (2.0 * half.max(0.0) / PITCH).ceil() as usize + 1;
    (0..n).map(|i| (i as f64 - (n - 1) as f64 / 2.0) * PITCH).collect()
}

/// The centers (RA hours, Dec degrees) to visit, row by row along the canvas's long side, each row reversed from the last.
pub(crate) fn centers(ra_hours: f64, dec: f64, m: &Mosaic) -> Vec<(f64, f64)> {
    // a canvas of one frame (only turned) is the frame itself: the mount's own field rotation turns it anyway
    if m.scale <= 1.01 {
        return vec![(ra_hours, dec)];
    }
    let us = lattice(FRAME_W_DEG * m.scale / 2.0 - DISK_RADIUS);
    let vs = lattice(FRAME_H_DEG * m.scale / 2.0 - DISK_RADIUS);
    let pa = m.angle.to_radians();
    // canvas axes in (east, north): `v` points at position angle `pa`, `u` is a quarter turn clockwise from it
    let (ve, vn) = (pa.sin(), pa.cos());
    let (ue, un) = (pa.cos(), -pa.sin());
    let mut out = Vec::new();
    for (row, v) in vs.iter().enumerate() {
        let mut row_us: Vec<f64> = us.clone();
        if row % 2 == 1 {
            row_us.reverse();
        }
        for u in row_us {
            out.push(offset(ra_hours, dec, u * ue + v * ve, u * un + v * vn));
        }
    }
    out
}

/// A center's time in a plan, seconds: its stacked frames and two more for getting there.
fn center_sec(exposure_ms: u64) -> u64 {
    ((FRAMES_PER_CENTER + 2) * exposure_ms).div_ceil(1000)
}

/// The app's `set_setting {mosaic: {scale, angle}}`, sent alone: stock only calculates from it. `None` for any other request.
pub(crate) fn asks_estimate(request: &Value) -> Option<(f64, f64)> {
    let params = request["params"].as_object().filter(|p| request["method"] == "set_setting" && p.len() == 1)?;
    let m = params.get("mosaic")?;
    Some((m["scale"].as_f64()?, m["angle"].as_f64()?))
}

/// The hours one round of our centers takes, at the app's exposure. Stock refuses the question with no camera (318), as under the hand-over.
pub(crate) fn estimated_hours(scale: f64, angle: f64, setting: Option<u64>) -> f64 {
    let m = Mosaic { scale: scale.abs().clamp(1.0, MAX_SCALE), angle };
    (centers(0.0, 0.0, &m).len() as u64 * center_sec(exposure(setting))) as f64 / 3600.0
}

fn exposure(setting: Option<u64>) -> u64 {
    setting.filter(|e| (1..=600_000).contains(e)).unwrap_or(EXPOSURE_MS)
}

/// The `set_view_plan` the app's mosaic start becomes: one item per center, each stacked in its own `<name>_tile_<n>` folder for the compositor.
/// `None` for anything but a star view start with a target and an enabled mosaic. `setting` reads the app's stack exposure in ms, and is
/// asked only for a mosaic.
pub(crate) fn plan_request(request: &Value, setting: &dyn Fn() -> Option<u64>) -> Option<Value> {
    if request["method"] != "iscope_start_view" || request["params"]["mode"] != "star" {
        return None;
    }
    let mosaic = parse(&request["params"])?;
    let t = request["params"]["target_ra_dec"].as_array()?;
    let (ra, dec) = (t.first()?.as_f64()?, t.get(1)?.as_f64()?);
    if ra == -1.0 && dec == -1.0 {
        return None;
    }
    let name = request["params"]["target_name"].as_str().unwrap_or("Mosaic");
    let lp = request["params"]["lp_filter"] == true;
    let exposure_ms = exposure(setting());
    let list: Vec<Value> = centers(ra, dec, &mosaic)
        .iter()
        .enumerate()
        .map(|(i, (cra, cdec))| {
            json!({"target_name": format!("{name}_tile_{i}"), "target_ra_dec": [cra, cdec], "lp_filter": lp, "camera_mode": "tele", "skip": false,
                "camera": {"exp_ms": {"stack_l": exposure_ms}}, "start_min": 0, "duration_min": WINDOW_MIN,
                "stack_total_sec": center_sec(exposure_ms)})
        })
        .collect();
    Some(json!({"id": request["id"], "method": "set_view_plan", "params": {"list": list, "viewplan_gohome": false, "plan_target_af": false, "freestar_mosaic": name}}))
}

#[cfg(test)]
#[path = "mosaic_tests.rs"]
mod tests;
