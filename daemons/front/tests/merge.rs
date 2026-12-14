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
