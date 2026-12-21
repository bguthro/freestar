// SPDX-License-Identifier: GPL-3.0-or-later
//! One constructor per event shape the daemons send. A constructor returns the event as a `serde_json::Value` without `Timestamp`:
//! the sender adds it. `samples()` builds one event per constructor from made-up arguments; `tools/tests/test_events_crate.py` checks
//! each against the spec's schema, and the test below makes sure no constructor lacks a sample.
use serde_json::Value;

pub mod goto;
pub mod guiding;
pub mod stack;
pub mod system;
pub mod updater;
pub mod view;

/// One sample per constructor: `("module::function", event)`.
pub fn samples() -> Vec<(&'static str, Value)> {
    use serde_json::json;
    let curve = json!({"x_scale": [1500, 1600], "y_scale": [10.0, 40.0], "points": [[1550, 20.0]], "status_flag": 1});
    vec![
        ("view::star", view::star("working", 0, "star", 0)),
        ("view::star", view::star("cancel", 5000, "none", 80)),
        ("view::star_fail", view::star_fail(1200, "star", 80, "camera failed", 207)),
        ("view::scenery", view::scenery(&view::Scenery { state: "working", lapse_ms: 0, mode: "scenery", manual_exp: false, running: Some((10.0, 4700)), ..Default::default() })),
        ("view::scenery", view::scenery(&view::Scenery { state: "cancel", lapse_ms: 4000, mode: "solar_sys", manual_exp: true, solar_target: Some("moon"), ..Default::default() })),
        ("view::scenery", view::scenery(&view::Scenery { state: "fail", lapse_ms: 400, mode: "scenery", manual_exp: false, failure: Some(("camera failed", 207)), ..Default::default() })),
        ("view::rtsp", view::rtsp("working", 0, 0, 4554, None)),
        ("view::rtsp", view::rtsp("fail", 400, 1, 4554, Some(("camera failed", 207)))),
        ("view::continuous_exposure", view::continuous_exposure("working", 0, 0.0)),
        ("view::continuous_exposure_fail", view::continuous_exposure_fail(1200, "camera failed", 207)),
        ("view::setting_stack", view::setting_stack(&json!({"brightness": 0.0, "contrast": 0.0, "saturation": 0.0, "dbe_enable": false}))),
        ("view::setting_ae_bri", view::setting_ae_bri(40.0)),
        ("view::setting_rtsp_roi", view::setting_rtsp_roi(1)),
        ("view::save_image", view::save_image("working", 0, None)),
        ("view::save_image", view::save_image("complete", 800, Some("2026-01-01-000000.jpg"))),
        ("view::disk_space", view::disk_space(42)),
        ("view::focuser_move", view::focuser_move("complete", 30, 1580)),
        ("view::avi_record", view::avi_record("working", 0, Some(0), false, None)),
        ("view::avi_record", view::avi_record("fail", 0, None, false, None)),
        ("view::avi_record", view::avi_record("cancel", 9000, Some(90), true, Some((9.0, "2026-01-01-000000.mp4")))),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "working", route: Some(&["View"]), lapse_ms: Some(0), center_xy: Some([540, 960]), ..Default::default() })),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "start", ..Default::default() })),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "working", result: Some(curve), ..Default::default() })),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "fail", route: Some(&["View"]), lapse_ms: Some(300), center_xy: Some([540, 960]), error: Some("focuser"), code: Some(207), ..Default::default() })),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "complete", position: Some(1580), samples: Some(12), ..Default::default() })),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "fail", error: Some("no_minimum"), detail: Some("sweep"), ..Default::default() })),
    ]
}

#[cfg(test)]
mod tests {
    use super::samples;

    #[test]
    fn every_constructor_has_a_sample() {
        let names: Vec<&str> = samples().iter().map(|(n, _)| *n).collect();
        for (module, src) in [
            ("goto", include_str!("goto.rs")),
            ("guiding", include_str!("guiding.rs")),
            ("stack", include_str!("stack.rs")),
            ("system", include_str!("system.rs")),
            ("updater", include_str!("updater.rs")),
            ("view", include_str!("view.rs")),
        ] {
            for line in src.lines().filter(|l| l.starts_with("pub fn ")) {
                let name = line["pub fn ".len()..].split(['(', '<']).next().unwrap();
                assert!(names.contains(&format!("{module}::{name}").as_str()), "{module}::{name} has no sample");
            }
        }
    }
}
