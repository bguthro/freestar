// SPDX-License-Identifier: GPL-3.0-or-later
//! `merge_view_state`: stock's `get_view_state` (and `iscope_get_app_state`) reply with the `View` member from the daemons.
use freestar_front::backend::merge_view_state;
use serde_json::{json, Value};

fn stock() -> Value {
    serde_json::from_str(
        r#"{"jsonrpc":"2.0","Timestamp":"1.0","method":"get_view_state","result":{"Compass":{"x":1},"View":{"state":"stock"},"Stack":{"state":"stock"},"Focuser":7},"code":0,"id":9}"#,
    )
    .unwrap()
}

fn viewing() -> Value {
    json!({"View": {"state": "working", "mode": "star", "ContinuousExposure": {"state": "working"}, "stage": "ContinuousExposure"}})
}

fn stacking() -> Value {
    json!({"state": "working", "stacking": true, "lapse_ms": 20968, "frame_errcode": 263, "stacked_frame": 0, "dropped_frame": 1, "can_annotate": false, "dark": "x"})
}

#[test]
fn the_view_member_is_the_view_daemons_view() {
    let m = merge_view_state(stock(), Some(json!({"state": "cancel", "stacking": false})), Some(viewing()));
    assert_eq!(m["result"]["View"], viewing()["View"], "not nested one level down");
    assert_eq!((m["result"]["Compass"].clone(), m["result"]["Focuser"].clone(), m["id"].clone()), (json!({"x": 1}), json!(7), json!(9)));
}

#[test]
fn a_stack_is_reported_inside_view_as_stock_does() {
    let m = merge_view_state(stock(), Some(stacking()), Some(viewing()));
    assert_eq!(
        m["result"]["View"],
        json!({"state": "working", "lapse_ms": 20968, "mode": "star", "cam_id": 0, "lp_filter": false, "gain": 80,
               "Stack": {"state": "working", "lapse_ms": 20968, "frame_errcode": 263, "stacked_frame": 0, "dropped_frame": 1, "can_annotate": false},
               "stage": "Stack"})
    );
}

#[test]
fn a_down_view_daemon_leaves_stocks_member_and_one_that_never_ran_drops_it() {
    assert_eq!(merge_view_state(stock(), None, None), stock());
    let m = merge_view_state(stock(), None, Some(json!({})));
    assert!(m["result"].get("View").is_none());
    // a stock reply that is an error, or has no object result, is returned untouched
    let err = json!({"jsonrpc": "2.0", "method": "get_view_state", "error": "x", "code": 207, "id": 1});
    assert_eq!(merge_view_state(err.clone(), Some(stacking()), Some(viewing())), err);
}

#[test]
fn the_merge_does_not_change_key_order() {
    let m = merge_view_state(stock(), None, Some(viewing()));
    let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&m["result"]), keys(&stock()["result"]));
}

// The camera ranges stock leaves out of `get_setting` while it has no camera (the hand-over).
use freestar_front::backend::fill_camera_settings_line;

fn setting(extra: serde_json::Value) -> String {
    let mut result = json!({"lang": "en", "isp_range_exp_us_scenery": [30, 1000000]});
    result.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    json!({"jsonrpc": "2.0", "method": "get_setting", "result": result, "code": 0, "id": 5}).to_string()
}

#[test]
fn the_missing_camera_ranges_are_added_to_get_setting() {
    let out: serde_json::Value = serde_json::from_str(&fill_camera_settings_line(&setting(json!({}))).unwrap()).unwrap();
    assert_eq!(out["result"]["isp_range_exp_us"], json!([30, 1000000]));
    assert_eq!(out["result"]["isp_range_gain"], json!([0, 400]));
    assert_eq!(out["result"]["wide_cam"], json!(false), "this unit has no wide camera; stock says so once its camera is open");
    assert_eq!(out["result"]["lang"], "en");
    assert_eq!(out["id"], 5);
}

#[test]
fn ranges_stock_did_report_are_left_alone() {
    let line = setting(json!({"isp_range_exp_us": [1, 2], "isp_range_gain": [3, 4], "wide_cam": true}));
    assert_eq!(fill_camera_settings_line(&line), None, "nothing to add");
    let part = setting(json!({"isp_range_gain": [3, 4]}));
    let out: serde_json::Value = serde_json::from_str(&fill_camera_settings_line(&part).unwrap()).unwrap();
    assert_eq!((out["result"]["isp_range_gain"].clone(), out["result"]["isp_range_exp_us"].clone()), (json!([3, 4]), json!([30, 1000000])));
}

#[test]
fn other_lines_pass_through_unchanged() {
    for line in [
        r#"{"method":"get_view_state","result":{"a":1},"code":0,"id":1}"#.to_string(),
        r#"{"method":"get_setting","error":"x","code":103,"id":1}"#.to_string(),
        r#"{"method":"get_setting","result":"not an object","code":0,"id":1}"#.to_string(),
        r#"{"Event":"Setting","stack":{}}"#.to_string(),
        "not json".to_string(),
    ] {
        assert_eq!(fill_camera_settings_line(&line), None, "{line}");
    }
}

#[test]
fn the_camera_less_scenery_range_placeholder_is_corrected_and_any_other_value_is_left() {
    let placeholder = json!({"jsonrpc": "2.0", "method": "get_setting", "result": {"isp_range_exp_us_scenery": [0, 1000000]}, "code": 0, "id": 1}).to_string();
    let out: serde_json::Value = serde_json::from_str(&fill_camera_settings_line(&placeholder).unwrap()).unwrap();
    assert_eq!(out["result"]["isp_range_exp_us_scenery"], json!([30, 1000000]));
    let other = json!({"jsonrpc": "2.0", "method": "get_setting", "result": {"isp_range_exp_us_scenery": [5, 9]}, "code": 0, "id": 1}).to_string();
    let out: serde_json::Value = serde_json::from_str(&fill_camera_settings_line(&other).unwrap()).unwrap();
    assert_eq!(out["result"]["isp_range_exp_us_scenery"], json!([5, 9]));
}

#[test]
fn the_focus_box_center_stock_leaves_at_zero_without_a_camera_is_the_middle_of_the_picture() {
    // stock reports [0, 0] while its camera is closed and [540, 960] with it open; the app draws its focus box there
    let out: serde_json::Value = serde_json::from_str(&fill_camera_settings_line(&setting(json!({"center_xy": [0, 0]}))).unwrap()).unwrap();
    assert_eq!(out["result"]["center_xy"], json!([540, 960]));
    let kept = setting(json!({"center_xy": [132, 240], "isp_range_exp_us": [1, 2], "isp_range_gain": [3, 4], "wide_cam": true}));
    assert_eq!(fill_camera_settings_line(&kept), None, "a center stock did report is left alone");
}

#[test]
fn get_device_state_gets_the_same_center_in_its_setting_block() {
    let line = json!({"jsonrpc": "2.0", "method": "get_device_state", "result": {"setting": {"center_xy": [0, 0], "lang": "en"}, "mount": {"close": false}}, "code": 0, "id": 7}).to_string();
    let out: serde_json::Value = serde_json::from_str(&fill_camera_settings_line(&line).unwrap()).unwrap();
    assert_eq!((out["result"]["setting"]["center_xy"].clone(), out["result"]["setting"]["lang"].clone(), out["result"]["mount"].clone()), (json!([540, 960]), json!("en"), json!({"close": false})));
    let ok = json!({"method": "get_device_state", "result": {"setting": {"center_xy": [540, 960]}}, "code": 0, "id": 7}).to_string();
    assert_eq!(fill_camera_settings_line(&ok), None);
}

#[test]
fn a_stack_with_a_target_names_it_where_stock_does() {
    let mut stack = stacking();
    stack["target_name"] = json!("M 42");
    let m = merge_view_state(stock(), Some(stack), Some(viewing()));
    let view = m["result"]["View"].as_object().unwrap();
    assert_eq!(view["target_name"], "M 42");
    let keys: Vec<&str> = view.keys().map(String::as_str).collect();
    assert_eq!(keys, ["state", "lapse_ms", "mode", "cam_id", "target_name", "lp_filter", "gain", "Stack", "stage"], "after cam_id, as in stock's reply");
}
