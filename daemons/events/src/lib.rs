// SPDX-License-Identifier: GPL-3.0-or-later
//! One constructor per event shape the daemons send. A constructor returns the event as a `serde_json::Value` without `Timestamp`:
//! the sender adds it. `samples()` builds one event per constructor from made-up arguments; `tools/tests/test_events_crate.py` checks
//! each against the spec's schema, and the test below makes sure no constructor lacks a sample.
use serde_json::Value;

pub mod goto;
pub mod guiding;
pub mod optics;
pub mod polar;
pub mod stack;
pub mod system;
pub mod updater;
pub mod view;

/// One sample per constructor: `("module::function", event)`.
pub fn samples() -> Vec<(&'static str, Value)> {
    use serde_json::json;
    let curve = json!({"x_scale": [1500, 1600], "y_scale": [10.0, 40.0], "points": [[1550, 20.0]], "status_flag": 1});
    vec![
        ("view::star", view::star("working", 0, "star", 0, false)),
        ("view::star", view::star("cancel", 5000, "none", 80, true)),
        ("view::star_target", view::star_target("star", &json!([1.5, 2.5]), &json!("M 1"), false, false)),
        ("view::star_target", view::star_target("solar_sys", &json!([1.5, 2.5]), &json!("moon"), true, true)),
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
        ("optics::focuser_move", optics::focuser_move("working", 0, 1500, None)),
        ("optics::focuser_move", optics::focuser_move("fail", 400, 1510, Some(("fail to operate", 207)))),
        ("optics::wheel_move", optics::wheel_move("start", None, None)),
        ("optics::wheel_move", optics::wheel_move("complete", Some(1), None)),
        ("optics::wheel_move", optics::wheel_move("fail", None, Some(("fail to operate", 207)))),
        ("view::avi_record", view::avi_record("working", 0, Some(0), false, None)),
        ("view::avi_record", view::avi_record("fail", 0, None, false, None)),
        ("view::avi_record", view::avi_record("cancel", 9000, Some(90), true, Some((9.0, "2026-01-01-000000.mp4")))),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "working", route: Some(json!(["View"])), lapse_ms: Some(0), center_xy: Some([540, 960]), ..Default::default() })),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "start", ..Default::default() })),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "working", result: Some(curve.clone()), ..Default::default() })),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "working", route: Some(json!(["View"])), lapse_ms: Some(1200), result: Some(curve.clone()), ..Default::default() })),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "fail", route: Some(json!(["View"])), lapse_ms: Some(300), center_xy: Some([540, 960]), error: Some("focuser"), code: Some(207), ..Default::default() })),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "complete", position: Some(1580), samples: Some(vec![(1560, 12.5), (1580, 30.0)]), ..Default::default() })),
        ("stack::auto_focus", stack::auto_focus(&stack::AutoFocus { state: "fail", error: Some("no_minimum"), detail: Some("sweep"), ..Default::default() })),
        ("stack::stack_start", stack::stack_start()),
        ("stack::stack_working_continuous", stack::stack_working_continuous(Some(0), 0)),
        ("stack::stack_working_continuous", stack::stack_working_continuous(None, 3)),
        ("stack::stack_report", stack::stack_report("working", 0, -1, 0, 0, false, None)),
        ("stack::stack_report", stack::stack_report("cancel", 9000, -1, 3, 1, true, Some("Stacked_3_M 1_10.0s_IRCUT_2026-01-01-000000.jpg"))),
        ("stack::stack_frame_report", stack::stack_frame_report("working", 9000, 0, 3, 1, true, None)),
        ("stack::stack_frame_report", stack::stack_frame_report("working", 9000, 263, 3, 2, true, Some("no_solve"))),
        ("stack::stack_frame_complete", stack::stack_frame_complete(3, 1, 4, Some(800), false)),
        ("stack::stack_frame_complete", stack::stack_frame_complete(3, 2, 5, None, true)),
        ("stack::stack_fail_camera", stack::stack_fail_camera(1200, 2, 0, true)),
        ("stack::stack_fail_continuous", stack::stack_fail_continuous(3)),
        ("stack::stack_complete_continuous", stack::stack_complete_continuous(3, 3, 0)),
        ("stack::exposure_run", stack::exposure_run("working", 0, 10000.0)),
        ("stack::exposure_run", stack::exposure_run("complete", 10010, 10000.0)),
        ("stack::exposure_cancel", stack::exposure_cancel()),
        ("stack::exposure_page", stack::exposure_page("downloading")),
        ("stack::exposure_page_start", stack::exposure_page_start(10_000_000, 80)),
        ("stack::exposure_page_fail", stack::exposure_page_fail("interrupt", 514)),
        ("stack::exposure_single", stack::exposure_single("working", 0, None)),
        ("stack::exposure_single", stack::exposure_single("complete", 10010, Some("MyWorks/SingleExposure/Light_10.0s_IRCUT_2026-01-01-000000.fit"))),
        ("stack::exposure_reply", stack::exposure_reply("working")),
        ("stack::dark_library_working", stack::dark_library_working(5, 2, 40.0, 20000)),
        ("stack::dark_library_cancel", stack::dark_library_cancel(20000, 2)),
        ("stack::dark_library_complete", stack::dark_library_complete(50000, "dark_gain_80_10s_5_2026-01-01-000000.fit")),
        ("stack::dark_library_fail", stack::dark_library_fail(1000, "master failed")),
        ("stack::dark_library_progress", stack::dark_library_progress(0, 0.0)),
        ("stack::create_calib_frame", stack::create_calib_frame("working", 5300, Some((20000, 21000, "flat_LP")), None)),
        ("stack::create_calib_frame", stack::create_calib_frame("complete", 64000, None, None)),
        ("stack::create_calib_frame", stack::create_calib_frame("fail", 900, Some((20000, 52000, "flat_IR")), Some((204, "out of limit")))),
        ("stack::create_calib_frame", stack::create_calib_frame("cancel", 900, None, None)),
        ("stack::create_hpc", stack::create_hpc("working", 0, None, None)),
        ("stack::create_hpc", stack::create_hpc("complete", 52000, Some(3), None)),
        ("stack::create_hpc", stack::create_hpc("fail", 900, None, Some((207, "light_in_dark")))),
        ("stack::stack_fail_refused", stack::stack_fail_refused("fail to operate", 207)),
        ("goto::auto_goto", goto::auto_goto("working", 1200, 1)),
        ("goto::auto_goto_page", goto::auto_goto_page("fail", Some((253, "aborted")))),
        ("goto::auto_goto_step_failed", goto::auto_goto_step_failed(3000, 2)),
        ("goto::plate_solve", goto::plate_solve("working", None)),
        ("goto::plate_solve", goto::plate_solve("fail", Some((251, "solve failed")))),
        ("goto::plate_solve_page", goto::plate_solve_page("start", 1, None)),
        ("goto::plate_solve_requested", goto::plate_solve_requested("fail", json!({"code": 251, "error": "solve failed"}))),
        ("goto::scope_goto_working", goto::scope_goto_working(4200, 5.5, 31.0, 1.5)),
        ("goto::scope_goto_complete", goto::scope_goto_complete(8000, 10.5, 20.5)),
        ("goto::initialise", goto::initialise("working", Some(0))),
        ("goto::initialise", goto::initialise("complete", None)),
        ("goto::target", goto::target("working", 0, None)),
        ("goto::target", goto::target("fail", 100, Some((207, "fail to operate")))),
        ("goto::view_plan", goto::view_plan("working", 0)),
        ("polar::eq_mode_pa", polar::eq_mode_pa("working", 0, None, None)),
        ("polar::eq_mode_pa", polar::eq_mode_pa("complete", 76983, Some((-0.25, 0.5)), None)),
        ("polar::eq_mode_pa", polar::eq_mode_pa("fail", 9000, None, Some((251, "solve failed")))),
        ("polar::pa_stage", polar::pa_stage("delay1", 6, 55148, 0, None)),
        ("polar::pa_stage", polar::pa_stage("calc3", 14, 76172, 1, Some((-0.25, 0.5)))),
        ("system::alert_connection_limit", system::alert_connection_limit()),
        ("system::client", system::client(&["Phone".to_owned()], 0, true)),
        ("system::setting_guest_mode", system::setting_guest_mode(true)),
        ("guiding::star_selected", guiding::star_selected(10.5, 20.5)),
        ("guiding::lock_position_set", guiding::lock_position_set(10.0, 20.0)),
        ("guiding::lock_position_lost", guiding::lock_position_lost()),
        ("guiding::move_limit", guiding::move_limit(532)),
        ("guiding::start_calibration", guiding::start_calibration("Sim Mount")),
        ("guiding::calibrating", guiding::calibrating("East")),
        ("guiding::calibration_failed", guiding::calibration_failed("Sim Mount", "star did not move")),
        ("guiding::calibration_complete", guiding::calibration_complete("Sim Mount")),
        ("guiding::calibration_data_flipped", guiding::calibration_data_flipped("Sim Mount")),
        ("guiding::start_guiding", guiding::start_guiding()),
        ("guiding::settle_begin", guiding::settle_begin()),
        ("guiding::guiding_dithered", guiding::guiding_dithered(1.5, -2.0)),
        ("guiding::guiding_stopped", guiding::guiding_stopped()),
        ("guiding::looping_exposures_stopped", guiding::looping_exposures_stopped()),
        ("guiding::paused", guiding::paused()),
        ("guiding::resumed", guiding::resumed()),
        ("guiding::looping_exposures", guiding::looping_exposures(12)),
        ("guiding::star_lost", guiding::star_lost(13, 4.5)),
        ("guiding::guide_star_lost_too_much", guiding::guide_star_lost_too_much()),
        ("guiding::guide_step", guiding::guide_step(&guiding::GuideStep { frame: 14, time: 5.0, mount: "Sim Mount", error: (0.5, -0.25), guide: (0.4, -0.2), ra: Some((120, "West")), dec: Some((80, "North")), is_settle: true, is_dither: false, avg_dist: 0.6 })),
        ("guiding::guide_step", guiding::guide_step(&guiding::GuideStep { frame: 15, time: 6.0, mount: "Sim Mount", error: (0.0, 0.0), guide: (0.0, 0.0), ra: None, dec: None, is_settle: false, is_dither: true, avg_dist: 0.0 })),
        ("guiding::settling", guiding::settling(1.5, 0.0, 10.0)),
        ("guiding::settle_done", guiding::settle_done(0, None, 20, 1)),
        ("guiding::settle_done", guiding::settle_done(1, Some("timeout"), 60, 3)),
        ("guiding::mount_mode", guiding::mount_mode(true)),
        ("guiding::scope_track", guiding::scope_track(true, false, None)),
        ("guiding::scope_track", guiding::scope_track(false, true, Some((270, "below horizon")))),
        ("guiding::scope_home", guiding::scope_home("working", 0, true, None)),
        ("guiding::scope_home", guiding::scope_home("complete", 2531, true, Some(true))),
        ("guiding::scope_move_to_horizon", guiding::scope_move_to_horizon("complete", 3000, false)),
        ("guiding::scope_goto", guiding::scope_goto("complete", 8000, false)),
        ("guiding::move_by_angle", guiding::move_by_angle("start", None)),
        ("guiding::move_by_angle", guiding::move_by_angle("moving", Some(1.5))),
        ("guiding::move_by_angle", guiding::move_by_angle("complete", None)),
        ("updater::version", updater::version("ASI AIR updater")),
        ("updater::receive", updater::receive("complete")),
        ("updater::update", updater::update("working", "install", None)),
        ("updater::update", updater::update("fail", "error", Some((525, "md5 verify_fail")))),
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
            ("polar", include_str!("polar.rs")),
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
