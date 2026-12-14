// SPDX-License-Identifier: GPL-3.0-or-later
//! The guiding methods' parameter handling and their effect on the engine, through `Guider::call`.
use super::*;
use crate::guiding::{Engine, SimCfg};
use crate::mount::Mount;
use serde_json::json;
use std::time::Duration;

fn rig() -> (Guider, Arc<Engine>, Arc<Hub>) {
    let hub = Hub::new();
    let e = Engine::new(SimCfg { frame: Duration::ZERO, ..SimCfg::default() }, hub.clone());
    let g = Guider::new(Arc::new(Mount::new(None)), "Seestar S50").with_engine(e.clone());
    (g, e, hub)
}

fn run(g: &Guider, hub: &Arc<Hub>, method: &str, params: serde_json::Value) -> Result<String, Failure> {
    g.call(&Request { method: method.into(), id: json!(1), params }, hub).map(|s| s.result)
}

fn code(r: Result<String, Failure>) -> i64 {
    r.unwrap_err().0
}

#[test]
fn set_connected_wants_an_object_and_only_a_json_boolean_acts() {
    let (g, e, hub) = rig();
    assert_eq!(code(run(&g, &hub, "set_connected", json!([true]))), 107);
    assert!(!e.camera_connected());
    run(&g, &hub, "set_connected", json!({"camera": 1})).unwrap();
    assert!(!e.camera_connected(), "an integer is not a boolean");
    run(&g, &hub, "set_connected", json!({"camera": true})).unwrap();
    assert!(e.camera_connected());
    run(&g, &hub, "set_connected", json!({"camera": false})).unwrap();
    assert!(!e.camera_connected());
}

#[test]
fn set_all_connected_takes_a_bare_boolean_or_the_first_array_member() {
    let (g, e, hub) = rig();
    run(&g, &hub, "set_all_connected", json!(true)).unwrap();
    assert!(e.camera_connected());
    run(&g, &hub, "set_all_connected", json!([false])).unwrap();
    assert!(!e.camera_connected());
    run(&g, &hub, "set_all_connected", json!(["no"])).unwrap();
    assert!(!e.camera_connected(), "a non-boolean changes nothing");
}

#[test]
fn set_lock_position_validates_then_sets_and_get_lock_position_reads_it_back() {
    let (g, e, hub) = rig();
    assert_eq!(run(&g, &hub, "get_lock_position", json!(null)).unwrap(), "null");
    assert_eq!(code(run(&g, &hub, "set_lock_position", json!(["a", 2.0]))), 108);
    assert_eq!(code(run(&g, &hub, "set_lock_position", json!({"x": 1.0}))), 108);
    assert_eq!(code(run(&g, &hub, "set_lock_position", json!([1.0, 2.0, "yes"]))), 106);
    assert_eq!(e.lock_position(), None, "a refused request sets nothing");
    run(&g, &hub, "set_lock_position", json!([10.5, 20.25, true])).unwrap();
    assert_eq!(e.lock_position(), Some((10.5, 20.25)));
    assert_eq!(run(&g, &hub, "get_lock_position", json!(null)).unwrap(), "[10.500000,20.250000]");
    run(&g, &hub, "set_lock_position", json!({"x": 3.0, "y": 4.0})).unwrap();
    assert_eq!(e.lock_position(), Some((3.0, 4.0)));
    run(&g, &hub, "deselect_star", json!(null)).unwrap();
    assert_eq!(run(&g, &hub, "get_lock_position", json!(null)).unwrap(), "null");
}

#[test]
fn loop_needs_a_camera_and_find_star_needs_a_frame() {
    let (g, e, hub) = rig();
    assert_eq!(code(run(&g, &hub, "loop", json!(null))), 303);
    e.set_camera_connected(true);
    run(&g, &hub, "loop", json!(null)).unwrap();
    assert_eq!(code(run(&g, &hub, "find_star", json!(null))), 316);
}

#[test]
fn set_paused_takes_a_bool_or_int_and_a_string_type_only_when_pausing() {
    let (g, e, hub) = rig();
    assert_eq!(code(run(&g, &hub, "set_paused", json!(["x"]))), 106);
    assert_eq!(code(run(&g, &hub, "set_paused", json!([true, 5]))), 105);
    assert!(!e.paused(), "a refused request pauses nothing");
    run(&g, &hub, "set_paused", json!([true, "full"])).unwrap();
    assert!(e.paused());
    assert_eq!(run(&g, &hub, "get_paused", json!(null)).unwrap(), "true");
    run(&g, &hub, "set_paused", json!({"paused": 0})).unwrap();
    assert_eq!(run(&g, &hub, "get_paused", json!(null)).unwrap(), "false");
    run(&g, &hub, "set_paused", json!([1, null])).unwrap();
    assert!(e.paused());
    run(&g, &hub, "set_paused", json!([false, 5])).unwrap();
    assert!(!e.paused(), "the type member is ignored when resuming");
}

#[test]
fn clear_calibration_checks_its_targets_and_leaves_the_ao_alone() {
    let (g, e, hub) = rig();
    assert_eq!(code(run(&g, &hub, "clear_calibration", json!(["sensor"]))), 109);
    assert_eq!(run(&g, &hub, "get_calibrated", json!(null)).unwrap(), "false");
    // reach a calibrated state through the engine, then clear it by each target
    e.set_camera_connected(true);
    for target in [json!(null), json!(["both"]), json!(["Mount"]), json!([])] {
        assert!(calibrate(&e), "the simulator calibrates");
        run(&g, &hub, "clear_calibration", target).unwrap();
        assert!(!e.calibrated());
    }
    assert!(calibrate(&e));
    run(&g, &hub, "clear_calibration", json!(["ao"])).unwrap();
    assert!(e.calibrated(), "clearing only the AO keeps the mount calibration");
}

/// Drives the simulator to a calibrated state; false if it never gets there.
fn calibrate(e: &Arc<Engine>) -> bool {
    e.stop_capture();
    e.set_camera_connected(true);
    e.r#loop().unwrap();
    e.step();
    e.find_star().unwrap();
    e.guide(true, crate::guiding::SettleSpec { arcsec: 3.75, time: 3.0, timeout: 60.0 }).unwrap();
    for _ in 0..2000 {
        e.step();
        if e.calibrated() {
            return true;
        }
    }
    false
}

#[test]
fn auto_load_and_dec_mode_validate_and_read_back() {
    let (g, e, hub) = rig();
    assert_eq!(code(run(&g, &hub, "set_auto_load_calibration", json!("yes"))), 106);
    assert_eq!(run(&g, &hub, "get_auto_load_calibration", json!(null)).unwrap(), "false");
    run(&g, &hub, "set_auto_load_calibration", json!([true])).unwrap();
    assert!(e.auto_load());
    run(&g, &hub, "set_auto_load_calibration", json!(0)).unwrap();
    assert!(!e.auto_load());
    assert_eq!(code(run(&g, &hub, "set_dec_guide_mode", json!([7]))), 105);
    assert_eq!(run(&g, &hub, "get_dec_guide_mode", json!(null)).unwrap(), "\"auto\"");
    run(&g, &hub, "set_dec_guide_mode", json!(["north"])).unwrap();
    assert_eq!(run(&g, &hub, "get_dec_guide_mode", json!(null)).unwrap(), "\"north\"");
    run(&g, &hub, "set_dec_guide_mode", json!({"mode": "south"})).unwrap();
    assert_eq!(e.dec_mode(), "south");
}

#[test]
fn algo_params_list_get_and_set_with_the_spec_error_codes() {
    let (g, e, hub) = rig();
    assert_eq!(run(&g, &hub, "get_algo_param_names", json!(["ra"])).unwrap(), "[\"minMove\",\"hysteresis\",\"aggression\"]");
    assert_eq!(code(run(&g, &hub, "get_algo_param_names", json!(["sideways"]))), 105);
    assert_eq!(code(run(&g, &hub, "get_algo_param_names", json!([3]))), 105);
    assert_eq!(run(&g, &hub, "get_algo_param", json!(["ra", "aggression"])).unwrap(), "0.700000");
    assert_eq!(code(run(&g, &hub, "get_algo_param", json!(["sideways", "aggression"]))), 105);
    assert_eq!(code(run(&g, &hub, "get_algo_param", json!(["ra"]))), 105);
    assert_eq!(code(run(&g, &hub, "get_algo_param", json!(["ra", "nope"]))), 323);
    assert_eq!(code(run(&g, &hub, "set_algo_param", json!(["ra"]))), 105);
    assert_eq!(code(run(&g, &hub, "set_algo_param", json!(["ra", "aggression", "high"]))), 108);
    assert_eq!(code(run(&g, &hub, "set_algo_param", json!(["sideways", "aggression", 1.0]))), 105);
    assert_eq!(code(run(&g, &hub, "set_algo_param", json!(["ra", "nope", 1.0]))), 322);
    assert_eq!(code(run(&g, &hub, "set_algo_param", json!(["ra", "aggression", 9.0]))), 322);
    assert_eq!(e.algo_get("ra", "aggression").unwrap(), 2.0, "an out of range value is replaced by its substitute");
    run(&g, &hub, "set_algo_param", json!({"axis": "dec", "name": "minMove", "value": 0.4})).unwrap();
    assert_eq!(e.algo_get("dec", "minMove").unwrap(), 0.4);
}

#[test]
fn guide_and_dither_read_a_settle_object_by_type_and_position() {
    let (g, e, hub) = rig();
    let settle = json!({"pixels": 1.5, "time": 10.9, "timeout": 60.2});
    // refused before the engine is touched
    assert_eq!(code(run(&g, &hub, "guide", json!({"recalibrate": true}))), 107);
    assert_eq!(code(run(&g, &hub, "guide", json!([true, {"pixels": 1.0}]))), 102);
    assert_eq!(code(run(&g, &hub, "guide", json!([settle.clone(), "yes"]))), 106);
    assert_eq!(code(run(&g, &hub, "dither", json!([settle.clone()]))), 108);
    assert_eq!(code(run(&g, &hub, "dither", json!([3.0]))), 107);
    assert_eq!(code(run(&g, &hub, "dither", json!([3.0, {"pixels": 1.0}]))), 102);
    // a well-formed request reaches the engine, which refuses for its own reasons
    assert_eq!(code(run(&g, &hub, "guide", json!([settle.clone(), true]))), 318, "no camera");
    e.set_camera_connected(true);
    assert_eq!(code(run(&g, &hub, "guide", json!({"settle": settle.clone(), "recalibrate": 1}))), 316, "no star selected");
    e.set_lock_position(50.0, 60.0).unwrap();
    run(&g, &hub, "guide", json!([settle.clone(), false])).unwrap();
    assert_eq!(code(run(&g, &hub, "guide", json!([settle.clone()]))), 300, "already running");
    assert_eq!(code(run(&g, &hub, "dither", json!([2.0, settle.clone()]))), 300, "calibrating, not guiding");
    assert_eq!(code(run(&g, &hub, "set_lock_position", json!([1.0, 2.0]))), 304, "the lock cannot move while calibrating");
    run(&g, &hub, "stop_capture", json!(null)).unwrap();
    run(&g, &hub, "set_lock_position", json!([1.0, 2.0])).unwrap();
}
