// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use serde_json::json;

fn keys(line: &str) -> Vec<String> {
    let v: Value = serde_json::from_str(line.trim_end()).unwrap();
    v.as_object().unwrap().keys().cloned().collect()
}

#[test]
fn a_success_reply_has_the_stock_member_order_and_crlf() {
    let r = reply_ok("test_connection", &json!(7), "\"server connected!\"");
    assert!(r.ends_with("}\r\n"), "{r:?}");
    assert_eq!(r.matches('\n').count(), 1);
    assert_eq!(keys(&r), ["jsonrpc", "Timestamp", "method", "result", "code", "id"]);
    assert!(r.contains("\"result\":\"server connected!\",\"code\":0,\"id\":7}"), "{r}");
}

#[test]
fn an_error_reply_has_the_stock_member_order_and_crlf() {
    let r = reply_err("popen", &json!("abc"), 210, "not supported");
    assert!(r.ends_with("}\r\n"), "{r:?}");
    assert_eq!(keys(&r), ["jsonrpc", "Timestamp", "method", "error", "code", "id"]);
    assert!(r.contains("\"error\":\"not supported\",\"code\":210,\"id\":\"abc\"}"), "{r}");
}

#[test]
fn the_id_is_echoed_as_the_same_json_value() {
    for id in [json!(1), json!("x\"y"), json!(1.5), json!(-3), json!({"a": 1}), json!(null)] {
        let r = reply_err("m", &id, 103, "not built");
        let v: Value = serde_json::from_str(r.trim_end()).unwrap();
        assert_eq!(v["id"], id);
    }
}

#[test]
fn a_dispatcher_error_has_no_method_and_a_null_id() {
    let r = dispatcher_error(&ProtoError::InvalidId);
    assert!(r.ends_with("}\r\n"));
    assert_eq!(keys(&r), ["jsonrpc", "Timestamp", "error", "code", "id"]);
    assert!(r.contains("\"code\":200,\"id\":null}"), "{r}");
}

#[test]
fn requests_are_read_from_a_value() {
    let r = request_of(&json!({"method": "x", "id": 4, "params": {"a": 1}})).unwrap();
    assert_eq!(r, Request { method: "x".into(), id: json!(4), params: Some(json!({"a": 1})) });
    assert_eq!(request_of(&json!({"method": "x", "id": 4})).unwrap().params, None);
    assert_eq!(request_of(&json!({"id": 4})), Err(ProtoError::InvalidRequest));
    assert_eq!(request_of(&json!({"method": "x"})), Err(ProtoError::InvalidId));
    assert_eq!(request_of(&json!(5)), Err(ProtoError::InvalidId));
    assert!(matches!(parse_value(b"{nope"), Err(ProtoError::Parse(_))));
}

#[test]
fn an_event_line_puts_event_then_timestamp_then_members_in_order() {
    let l = event_line(&json!({"zeta": 1, "Event": "Setting", "Timestamp": "old", "alpha": [2]})).unwrap();
    assert!(l.ends_with("}\r\n"));
    assert_eq!(keys(&l), ["Event", "Timestamp", "zeta", "alpha"]);
    let v: Value = serde_json::from_str(l.trim_end()).unwrap();
    assert_eq!(v["Event"], "Setting");
    assert_ne!(v["Timestamp"], "old");
    assert!(event_line(&json!({"no": "name"})).is_none());
    assert!(event_line(&json!("Setting")).is_none());
}

#[test]
fn lines_end_at_cr_or_lf_and_short_or_oversize_lines_are_handled() {
    let mut r = LineReader::new();
    let out = r.feed(b"{\"a\":1}\r\n\r\nab\n{\"b\"");
    assert_eq!(out, vec![Line::Ok(b"{\"a\":1}".to_vec())]);
    assert_eq!(r.feed(b":2}\n"), vec![Line::Ok(b"{\"b\":2}".to_vec())]);
    let big = vec![b'x'; MAX_LINE + 10];
    assert_eq!(r.feed(&big), vec![Line::Oversize]);
    assert_eq!(r.feed(b"\n{\"c\":3}\n"), vec![Line::Ok(b"{\"c\":3}".to_vec())]);
}
