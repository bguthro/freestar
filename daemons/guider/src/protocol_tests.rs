// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use serde_json::json;

fn strip_ts(s: &str) -> String {
    let i = s.find("\"Timestamp\":\"").unwrap() + 13;
    let j = i + s[i..].find('"').unwrap();
    format!("{}<T>{}", &s[..i], &s[j..])
}

#[test]
fn success_reply_matches_the_observed_text() {
    let r = reply_ok("test_connection", &json!(9000), "\"server connected!\"");
    assert_eq!(
        strip_ts(&r),
        "{\"jsonrpc\":\"2.0\",\"Timestamp\":\"<T>\",\"method\":\"test_connection\",\"result\":\"server connected!\",\"code\":0,\"id\":9000}\r\n"
    );
}

#[test]
fn imager_substring_checks_hold() {
    assert!(reply_ok("speed_move_ratio", &json!(1228), "0").contains("\"result\":0"));
    assert!(reply_ok("scope_get_mode", &json!(273), "\"eq\"").contains("\"result\":\"eq\""));
    assert!(reply_ok("get_connected", &json!(458), "{\"mount\":0,\"mount_name\":\"Seestar S50\"}").contains("\"mount_name\""));
}

#[test]
fn error_reply_matches_the_observed_text() {
    let r = reply_err("get_device_state", &json!(9007), 103, "method not found");
    assert_eq!(
        strip_ts(&r),
        "{\"jsonrpc\":\"2.0\",\"Timestamp\":\"<T>\",\"method\":\"get_device_state\",\"error\":\"method not found\",\"code\":103,\"id\":9007}\r\n"
    );
}

#[test]
fn timestamp_is_seconds_dot_nine_digits() {
    let t = timestamp();
    let (s, n) = t.split_once('.').unwrap();
    assert!(s.parse::<u64>().is_ok());
    assert_eq!(n.len(), 9);
    assert!(n.bytes().all(|b| b.is_ascii_digit()));
}

#[test]
fn event_has_no_jsonrpc_and_orders_members() {
    let e = event("ScopeTrack", &[("state", "\"off\""), ("tracking", "false")]);
    assert_eq!(strip_ts(&e), "{\"Event\":\"ScopeTrack\",\"Timestamp\":\"<T>\",\"state\":\"off\",\"tracking\":false}\r\n");
}

#[test]
fn parse_accepts_object_or_positional_params_and_keeps_the_id_type() {
    let r = parse_line(br#"{"id":"abc","method":"loop","params":[1,2]}"#).unwrap();
    assert_eq!(r, Request { method: "loop".into(), id: json!("abc"), params: json!([1, 2]) });
    let r = parse_line(br#"{"jsonrpc":"2.0","method":"get_setting","id":7196}"#).unwrap();
    assert_eq!(r.params, Value::Null);
    assert_eq!(r.id, json!(7196));
}

#[test]
fn dispatcher_errors_follow_the_spec() {
    assert!(matches!(parse_line(b"not json at all"), Err(ProtoError::Parse(_))));
    assert_eq!(parse_line(br#"{"method":"x"}"#), Err(ProtoError::InvalidId));
    assert_eq!(parse_line(br#"{}"#), Err(ProtoError::InvalidId));
    assert_eq!(parse_line(br#"[1,2,3,4]"#), Err(ProtoError::InvalidId));
    assert_eq!(parse_line(br#"{"id":1,"method":5}"#), Err(ProtoError::InvalidRequest));
    assert_eq!(parse_line(br#"{"id":1}"#), Err(ProtoError::InvalidRequest));
    let e = dispatcher_error(&ProtoError::InvalidRequest);
    assert!(e.contains("\"error\":\"invalid request\",\"code\":100,\"id\":null") && !e.contains("\"method\""));
    assert!(dispatcher_error(&ProtoError::InvalidId).contains("\"code\":200"));
    assert!(dispatcher_error(&ProtoError::Parse("bad".into())).contains("\"code\":101"));
}

#[test]
fn reader_splits_on_cr_or_lf_and_ignores_short_lines() {
    let mut r = LineReader::new();
    let l = r.feed(b"{\"id\":1,\"method\":\"a\"}\r\n\r\nxy\n{\"id\":2,\"method\":\"b\"}\n");
    assert_eq!(l.len(), 2);
    assert_eq!(l[1], Line::Ok(b"{\"id\":2,\"method\":\"b\"}".to_vec()));
}

#[test]
fn reader_joins_partial_lines_and_splits_pipelined_ones() {
    let mut r = LineReader::new();
    assert!(r.feed(b"{\"id\":1,\"met").is_empty());
    let l = r.feed(b"hod\":\"a\"}\n{\"id\":2,\"method\":\"b\"}\n{\"id\":3");
    assert_eq!(l.len(), 2);
    assert_eq!(r.feed(b",\"method\":\"c\"}\r").len(), 1);
}

#[test]
fn reader_reports_an_oversize_line_once_and_recovers() {
    let mut r = LineReader::new();
    let mut big = vec![b'a'; MAX_LINE + 10];
    big.push(b'\n');
    big.extend_from_slice(b"{\"id\":1,\"method\":\"ok\"}\n");
    let l = r.feed(&big);
    assert_eq!(l.len(), 2);
    assert_eq!(l[0], Line::Oversize);
    assert!(matches!(l[1], Line::Ok(_)));
}

#[test]
fn extra_members_sit_between_code_and_id() {
    let r = reply_ok_with("scope_get_track_state", &json!(9101), "false", &[("track_error".into(), "\"below horizon\"".into()), ("track_code".into(), "270".into())]);
    assert_eq!(
        strip_ts(&r),
        "{\"jsonrpc\":\"2.0\",\"Timestamp\":\"<T>\",\"method\":\"scope_get_track_state\",\"result\":false,\"code\":0,\"track_error\":\"below horizon\",\"track_code\":270,\"id\":9101}\r\n"
    );
}
