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
    let e = event_value(&json!({"Event": "ScopeTrack", "state": "off", "tracking": false}));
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

/// The line a guider event makes, without its (clock) Timestamp.
fn pinned(e: serde_json::Value) -> String {
    let line = crate::protocol::event_value(&e);
    let a = line.find(",\"Timestamp\":\"").unwrap();
    let b = a + line[a + 15..].find('"').unwrap() + 16;
    format!("{}{}", &line[..a], &line[b..]).trim_end().to_string()
}

#[test]
fn guider_event_lines_are_unchanged() {
    use freestar_events::guiding as g;
    // the exact text the guider wrote before its events moved to the crate (whole numbers without a fraction, members in this order)
    let step = g::GuideStep { frame: 14, time: 5.0, mount: "Sim Mount", error: (0.5, -0.25), guide: (0.4, -2.0), ra: Some((120, "West")), dec: Some((80, "North")), is_settle: true, is_dither: false, avg_dist: 0.6 };
    let quiet = g::GuideStep { ra: None, dec: None, is_settle: false, is_dither: true, ..step_for_quiet() };
    let cases: Vec<(serde_json::Value, &str)> = vec![
        (g::star_selected(10.5, 20.0), r#"{"Event":"StarSelected","X":10.5,"Y":20}"#),
        (g::lock_position_set(1.0, 2.25), r#"{"Event":"LockPositionSet","X":1,"Y":2.25}"#),
        (g::start_calibration("Sim Mount"), r#"{"Event":"StartCalibration","Mount":"Sim Mount"}"#),
        (g::calibrating("East"), r#"{"Event":"Calibrating","State":"East"}"#),
        (g::calibration_failed("Sim Mount", "star did not move"), r#"{"Event":"CalibrationFailed","Mount":"Sim Mount","Reason":"star did not move"}"#),
        (g::star_lost(13, 4.5), r#"{"Event":"StarLost","Frame":13,"Time":4.5,"StarMass":0,"SNR":0,"AvgDist":0,"Status":"star lost","ErrorCode":1}"#),
        (g::looping_exposures(12), r#"{"Event":"LoopingExposures","Frame":12}"#),
        (g::guiding_dithered(1.5, -2.0), r#"{"Event":"GuidingDithered","dx":1.5,"dy":-2}"#),
        (g::guide_step(&step), r#"{"Event":"GuideStep","Frame":14,"Time":5,"Mount":"Sim Mount","dx":0.5,"dy":-0.25,"RADistanceRaw":0.5,"DECDistanceRaw":-0.25,"RADistanceGuide":0.4,"DECDistanceGuide":-2,"RADuration":120,"RADirection":"West","DECDuration":80,"DECDirection":"North","IsSettle":1,"IsDither":0,"StarMass":1000,"SNR":30,"AvgDist":0.6}"#),
        (g::guide_step(&quiet), r#"{"Event":"GuideStep","Frame":15,"Time":6,"Mount":"Sim Mount","dx":0,"dy":0,"RADistanceRaw":0,"DECDistanceRaw":0,"RADistanceGuide":0,"DECDistanceGuide":0,"IsSettle":0,"IsDither":1,"StarMass":1000,"SNR":30,"AvgDist":0}"#),
        (g::settling(1.5, 0.0, 10.0), r#"{"Event":"Settling","Distance":1.5,"Time":0,"SettleTime":10,"StarLocked":true}"#),
        (g::settle_done(0, None, 20, 1), r#"{"Event":"SettleDone","Status":0,"TotalFrames":20,"DroppedFrames":1}"#),
        (g::settle_done(1, Some("timeout"), 60, 3), r#"{"Event":"SettleDone","Status":1,"Error":"timeout","TotalFrames":60,"DroppedFrames":3}"#),
        (g::mount_mode(true), r#"{"Event":"MountMode","equ_mode":true}"#),
        (g::scope_track(false, true, Some((270, "below horizon"))), r#"{"Event":"ScopeTrack","state":"off","tracking":false,"manual":true,"error":"below horizon","code":270,"route":[]}"#),
        (g::scope_home("complete", 2531, true, Some(true)), r#"{"Event":"ScopeHome","state":"complete","lapse_ms":2531,"close":true,"equ_mode":true}"#),
        (g::scope_goto("working", 0, false), r#"{"Event":"ScopeGoto","state":"working","lapse_ms":0,"close":false}"#),
        (g::move_by_angle("moving", Some(5.9219)), r#"{"Event":"MoveByAngle","state":"moving","value":5.9219}"#),
    ];
    for (e, want) in cases {
        assert_eq!(pinned(e), want);
    }
}

fn step_for_quiet<'a>() -> freestar_events::guiding::GuideStep<'a> {
    freestar_events::guiding::GuideStep { frame: 15, time: 6.0, mount: "Sim Mount", error: (0.0, 0.0), guide: (0.0, 0.0), ra: None, dec: None, is_settle: false, is_dither: true, avg_dist: 0.0 }
}

#[test]
fn a_tiny_or_huge_guider_number_prints_the_json_way_not_as_a_long_decimal() {
    // Known change from the move: the guider used Rust `{}` (3e-6 as 0.000003); the crate builds a JSON number, which prints 3e-6.
    // Both are valid JSON for the same number; the residue of a near-perfect correction is the case that shows it.
    use freestar_events::guiding as g;
    assert_eq!(pinned(g::guiding_dithered(3e-6, 1.5e16)), r#"{"Event":"GuidingDithered","dx":3e-6,"dy":1.5e+16}"#);
}
