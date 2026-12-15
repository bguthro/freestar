// SPDX-License-Identifier: GPL-3.0-or-later
//! `merge_view_state`: stock's `get_view_state` reply with the `Stack` and `View` members taken from the daemons.
use freestar_front::backend::merge_view_state;
use serde_json::{json, Value};

fn stock() -> Value {
    serde_json::from_str(
        r#"{"jsonrpc":"2.0","Timestamp":"1.0","method":"get_view_state","result":{"Compass":{"x":1},"View":{"state":"stock"},"Stack":{"state":"stock"},"Focuser":7},"code":0,"id":9}"#,
    )
    .unwrap()
}

#[test]
fn stack_and_view_members_come_from_the_daemons_and_the_rest_from_stock() {
    let m = merge_view_state(stock(), Some(json!({"state": "working", "n": 3})), Some(json!({"state": "idle"})));
    assert_eq!(m["result"]["Stack"], json!({"state": "working", "n": 3}));
    assert_eq!(m["result"]["View"], json!({"state": "idle"}));
    assert_eq!((m["result"]["Compass"].clone(), m["result"]["Focuser"].clone()), (json!({"x": 1}), json!(7)));
    assert_eq!((m["id"].clone(), m["code"].clone(), m["method"].clone()), (json!(9), json!(0), json!("get_view_state")));
}

#[test]
fn a_down_daemon_leaves_stocks_member() {
    let m = merge_view_state(stock(), None, Some(json!({"state": "idle"})));
    assert_eq!(m["result"]["Stack"], json!({"state": "stock"}));
    assert_eq!(m["result"]["View"], json!({"state": "idle"}));
    let m = merge_view_state(stock(), Some(json!("not an object")), None);
    assert_eq!(m, stock(), "a daemon reply that is not an object changes nothing");
}

#[test]
fn the_merge_does_not_change_key_order_or_other_members() {
    let m = merge_view_state(stock(), Some(json!({"a": 1})), Some(json!({"b": 2})));
    let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&m), keys(&stock()));
    assert_eq!(keys(&m["result"]), ["Compass", "View", "Stack", "Focuser"]);
}

#[test]
fn an_empty_daemon_state_drops_a_member_and_adds_none() {
    let m = merge_view_state(stock(), Some(json!({})), Some(json!({})));
    assert!(m["result"].get("Stack").is_none() && m["result"].get("View").is_none());
    let bare = json!({"jsonrpc": "2.0", "method": "get_view_state", "result": {"Focuser": 7}, "code": 0, "id": 1});
    assert_eq!(merge_view_state(bare.clone(), Some(json!({})), Some(json!({}))), bare);
    // a stock reply that is an error, or has no object result, is returned untouched
    let err = json!({"jsonrpc": "2.0", "method": "get_view_state", "error": "x", "code": 207, "id": 1});
    assert_eq!(merge_view_state(err.clone(), Some(json!({"a": 1})), Some(json!({"b": 1}))), err);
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
