// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use Target::*;
use serde_json::json;

const SMALL: &str = r#"{
  "version": 1,
  "errors": {"103": "method not found"},
  "methods": {
    "pi_get_time": {"group": "time", "disposition": "answer"},
    "test_connection": {"group": "info", "disposition": "answer"},
    "format_emmc": {"group": "system", "disposition": "refuse", "reply": {"result": null, "codes": [210], "errors": {"210": "not supported"}}},
    "get_device_state": {"group": "system", "disposition": "stock"},
    "get_verify_str": {"group": "system", "disposition": "front"},
    "set_setting": {"group": "settings", "disposition": "write_through", "owned_members": ["lang", "beep_volume"]}
  }
}"#;

fn file(text: &str) -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("front-routes-{}-{n}.json", std::process::id()));
    std::fs::write(&p, text).unwrap();
    p
}

fn routes(text: &str, to_stock: &[&str]) -> Routes {
    let p = file(text);
    let to_stock: Vec<String> = to_stock.iter().map(|s| s.to_string()).collect();
    let r = Routes::load(&p, &to_stock);
    let _ = std::fs::remove_file(&p);
    r
}

#[test]
fn dispositions_pick_the_target() {
    let r = routes(SMALL, &[]);
    assert_eq!(r.target(r#"{"id":1,"method":"pi_get_time"}"#), System);
    assert_eq!(r.target(r#"{"id":1,"method":"test_connection"}"#), System);
    assert_eq!(r.target(r#"{"id":1,"method":"format_emmc","params":{}}"#), System);
    assert_eq!(r.target(r#"{"id":1,"method":"get_device_state"}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"get_verify_str"}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"no_such_method"}"#), Stock);
    assert_eq!(r.target(r#"{"id":1}"#), Stock);
    assert_eq!(r.target("not json"), Stock);
    assert_eq!(r.target("5"), Stock);
}

#[test]
fn write_through_only_when_every_member_is_owned() {
    let r = routes(SMALL, &[]);
    assert_eq!(r.target(r#"{"id":1,"method":"set_setting","params":{"lang":"en"}}"#), WriteThrough);
    assert_eq!(r.target(r#"{"id":"a","method":"set_setting","params":{"lang":"en","beep_volume":"low"}}"#), WriteThrough);
    // an unowned member, a guest or master member, or no members at all: stock, whole
    assert_eq!(r.target(r#"{"id":1,"method":"set_setting","params":{"lang":"en","exp_ms":{"stack_l":10}}}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"set_setting","params":{"lang":"en","guest_mode":true}}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"set_setting","params":{"master_cli":true}}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"set_setting","params":{"lang":"en","cli_name":"x"}}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"set_setting","params":{}}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"set_setting"}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"set_setting","params":["lang"]}"#), Stock);
    // the reply is matched by id, so a write-through needs one
    assert_eq!(r.target(r#"{"method":"set_setting","params":{"lang":"en"}}"#), Stock);
    assert_eq!(r.target(r#"{"id":null,"method":"set_setting","params":{"lang":"en"}}"#), Stock);
}

#[test]
fn batches_keep_a_shared_target_and_mixed_ones_go_to_stock() {
    let r = routes(SMALL, &[]);
    assert_eq!(r.target(r#"[{"id":1,"method":"pi_get_time"},{"id":2,"method":"format_emmc"}]"#), System);
    assert_eq!(r.target(r#"[{"id":1,"method":"get_device_state"},{"id":2,"method":"nope"}]"#), Stock);
    assert_eq!(r.target(r#"[{"id":1,"method":"pi_get_time"},{"id":2,"method":"get_device_state"}]"#), Stock);
    // a batch is never a write-through
    assert_eq!(r.target(r#"[{"id":1,"method":"set_setting","params":{"lang":"en"}}]"#), Stock);
    assert_eq!(r.target(r#"[{"id":1,"method":"pi_get_time"},{"id":2,"method":"set_setting","params":{"lang":"en"}}]"#), Stock);
    assert_eq!(r.target("[]"), Stock);
    assert_eq!(r.target(r#"[{"id":1,"method":"pi_get_time"},5]"#), Stock);
}

#[test]
fn to_stock_overrides_by_name_and_by_group() {
    let r = routes(SMALL, &["pi_get_time", "group:settings"]);
    assert_eq!(r.target(r#"{"id":1,"method":"pi_get_time"}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"set_setting","params":{"lang":"en"}}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"test_connection"}"#), System);
    let r = routes(SMALL, &["group:info", "format_emmc"]);
    assert_eq!(r.target(r#"{"id":1,"method":"test_connection"}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"format_emmc"}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"pi_get_time"}"#), System);
}

#[test]
fn to_stock_star_switches_every_method_back_in_one_entry() {
    let r = routes(SMALL, &["*"]);
    for m in [r#"{"id":1,"method":"pi_get_time"}"#, r#"{"id":1,"method":"test_connection"}"#,
              r#"{"id":1,"method":"set_setting","params":{"lang":"en"}}"#] {
        assert_eq!(r.target(m), Stock, "{m}");
    }
    assert!(!r.writes_through("set_setting"));
}

#[test]
fn a_missing_malformed_or_wrong_version_file_sends_everything_to_stock() {
    let wrong_version = SMALL.replace("\"version\": 1", "\"version\": 2");
    let no_version = SMALL.replace("\"version\": 1,", "");
    let bad_disposition = SMALL.replace("\"disposition\": \"answer\"", "\"disposition\": \"maybe\"");
    let bad_owned = SMALL.replace("[\"lang\", \"beep_volume\"]", "\"lang\"");
    let refuse_without_reply = SMALL.replace(r#", "reply": {"result": null, "codes": [210], "errors": {"210": "not supported"}}"#, "");
    let refuse_without_text = SMALL.replace(r#""errors": {"210": "not supported"}"#, r#""errors": {}"#);
    let no_not_found = SMALL.replace(r#""errors": {"103": "method not found"},"#, "");
    assert_ne!(refuse_without_reply, SMALL);
    assert_ne!(refuse_without_text, SMALL);
    assert_ne!(no_not_found, SMALL);
    for text in ["not json", "{}", "[]", r#"{"version":1}"#, r#"{"version":1,"methods":[]}"#, &wrong_version, &no_version,
        &bad_disposition, &bad_owned, &refuse_without_reply, &refuse_without_text, &no_not_found]
    {
        let r = routes(text, &[]);
        assert_eq!(r.target(r#"{"id":1,"method":"pi_get_time"}"#), Stock, "{text}");
        assert_eq!(r.target(r#"{"id":1,"method":"set_setting","params":{"lang":"en"}}"#), Stock, "{text}");
        // no refuse list: stage 0 behavior, the request goes to stock as it is
        assert_eq!(r.refusal(r#"{"id":1,"method":"format_emmc"}"#), None, "{text}");
    }
    let r = Routes::load(Path::new("/nonexistent/classification.json"), &[]);
    assert_eq!(r.target(r#"{"id":1,"method":"pi_get_time"}"#), Stock);
}

#[test]
fn the_repository_classification_loads() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../system/classification.json");
    let r = Routes::load(&p, &[]);
    assert_eq!(r.target(r#"{"id":1,"method":"pi_get_time"}"#), System);
    assert_eq!(r.target(r#"{"id":1,"method":"popen"}"#), System);
    assert_eq!(r.target(r#"{"id":1,"method":"pi_station_scan"}"#), Stock);
    assert_eq!(r.target(r#"{"id":1,"method":"set_setting","params":{"lang":"en"}}"#), WriteThrough);
    assert_eq!(r.target(r#"{"id":1,"method":"set_setting","params":{"auto_power_off":true}}"#), Stock);
}

#[test]
fn writes_through_names_the_write_through_methods() {
    let r = routes(SMALL, &[]);
    assert!(r.writes_through("set_setting"));
    assert!(!r.writes_through("pi_get_time"));
    assert!(!r.writes_through("get_device_state"));
    assert!(!routes(SMALL, &["set_setting"]).writes_through("set_setting"));
}

fn parsed(line: &str) -> Value {
    serde_json::from_str(line).unwrap()
}

/// The members of a stock error reply, Timestamp aside, in order, and the values that matter.
fn error_shape(v: &Value) -> (Vec<String>, Value, Value, Value, Value) {
    let members = v.as_object().unwrap().keys().filter(|k| *k != "Timestamp").cloned().collect();
    (members, v["method"].clone(), v["error"].clone(), v["code"].clone(), v["id"].clone())
}

#[test]
fn a_refuse_request_gets_its_refusal_in_the_stock_shape() {
    let r = routes(SMALL, &[]);
    let line = r.refusal(r#"{"id":7,"method":"format_emmc","params":{"x":1}}"#).expect("refused");
    let v = parsed(&line);
    assert!(v["Timestamp"].is_string());
    let members = ["jsonrpc", "method", "error", "code", "id"].map(String::from).to_vec();
    assert_eq!(error_shape(&v), (members, json!("format_emmc"), json!("not supported"), json!(210), json!(7)));
    assert_eq!(v["jsonrpc"], "2.0");
    // anything else is not refused here
    for text in [r#"{"id":1,"method":"pi_get_time"}"#, r#"{"id":1,"method":"get_device_state"}"#, r#"{"id":1}"#, "not json", "5", "[]",
        r#"[{"id":1,"method":"pi_get_time"},{"id":2,"method":"get_device_state"}]"#]
    {
        assert_eq!(r.refusal(text), None, "{text}");
    }
}

#[test]
fn a_batch_with_a_refuse_element_is_answered_whole_and_never_split() {
    let r = routes(SMALL, &[]);
    let line = r
        .refusal(r#"[{"id":1,"method":"get_device_state"},{"id":2,"method":"format_emmc"},{"id":"x","method":"pi_get_time"},5,{"method":"nope"}]"#)
        .expect("refused");
    let v = parsed(&line);
    let a = v.as_array().unwrap();
    assert_eq!(a.len(), 5);
    let shape = |i: usize| {
        let e = &a[i];
        (e["error"].clone(), e["code"].clone(), e["id"].clone(), e.get("method").cloned())
    };
    assert_eq!(shape(0), (json!("method not found"), json!(103), json!(1), Some(json!("get_device_state"))));
    assert_eq!(shape(1), (json!("not supported"), json!(210), json!(2), Some(json!("format_emmc"))));
    assert_eq!(shape(2), (json!("method not found"), json!(103), json!("x"), Some(json!("pi_get_time"))));
    assert_eq!(shape(3), (json!("method not found"), json!(103), Value::Null, None));
    assert_eq!(shape(4), (json!("method not found"), json!(103), Value::Null, Some(json!("nope"))));
}

#[test]
fn to_stock_does_not_lift_a_refusal() {
    // the route may switch back to stock, but a refuse method never reaches it: the front answers instead
    let r = routes(SMALL, &["format_emmc"]);
    assert_eq!(r.target(r#"{"id":1,"method":"format_emmc"}"#), Stock);
    assert!(r.refusal(r#"{"id":1,"method":"format_emmc"}"#).is_some());
}

/// Stock aborts on this request with or without a camera (stock boot, 2026-12-21), so the front answers it in both modes and it never reaches stock.
#[test]
fn the_repository_classification_refuses_get_focuser_caps_with_the_hand_over_on_or_off() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../system/classification.json");
    let stack = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/stack-routes.json")).unwrap();
    let r = Routes::load(&p, &[]);
    for text in [r#"{"id":4,"method":"get_focuser_caps"}"#, r#"{"id":4,"method":"get_focuser_caps","params":{}}"#] {
        let v = parsed(&r.refusal(text).expect("refused"));
        assert_eq!((v["code"].clone(), v["id"].clone()), (json!(207), json!(4)), "{text}");
    }
    assert!(!stack.contains("get_focuser_caps"), "no daemon answers it: the front refuses it first");
}

#[test]
fn the_repository_classification_refuses_popen() {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../system/classification.json");
    let r = Routes::load(&p, &[]);
    let v = parsed(&r.refusal(r#"{"id":3,"method":"popen","params":{"cmd":"x"}}"#).unwrap());
    assert_eq!((v["code"].clone(), v["error"].clone(), v["id"].clone()), (json!(210), json!("not supported"), json!(3)));
}

/// The route file the front ships: the methods `StackService::call` and `ViewService::call` answer (apart from `poll_events`, which only the
/// event pump sends, and `get_view_state`, which is merged), each with the daemon that answers it.
#[test]
fn stack_routes_file_has_the_methods_the_daemons_answer() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/stack-routes.json")).expect("stack-routes.json");
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["version"], 1);
    let routes = v["routes"].as_object().unwrap();
    let of = |backend: &str| -> Vec<String> {
        let mut m: Vec<String> = routes.iter().filter(|(_, b)| *b == backend).map(|(k, _)| k.clone()).collect();
        m.sort();
        m
    };
    let mut stack = vec![
        "iscope_start_stack", "iscope_stop_stack", "start_create_dark", "stop_create_dark", "stop_exposure", "start_single_expose",
        "start_exposure", "start_auto_focuse", "stop_auto_focuse", "get_dark_files", "get_stack_info", "get_stack_state", "save_stack", "get_annotate_result",
        "clear_stack", "start_create_calib_frame", "get_calib_frame", "set_calib_frame", "restore_factory_calib_frame",
        "start_create_hpc",
    ];
    stack.sort();
    assert_eq!(of("stack"), stack);
    let view = vec![
        "get_control_value", "get_solve_result", "iscope_match_target_name", "iscope_start_view", "iscope_stop_view", "pause_polar_align", "save_image", "set_setting", "start_polar_align", "start_record_avi", "start_solve",
        "stop_polar_align", "stop_record_avi",
    ];
    assert_eq!(of("view"), view);
    let mut optics = vec![
        "close_focuser", "close_wheel", "get_connected_focuser", "get_connected_wheels", "get_focuser_position", "get_focuser_setting",
        "get_focuser_state", "get_focuser_value", "get_wheel_position", "get_wheel_setting", "get_wheel_slot_name", "get_wheel_state",
        "move_focuser", "open_focuser", "open_wheel", "set_focuser_setting", "set_focuser_value", "set_wheel_position", "set_wheel_setting",
        "set_wheel_slot_name", "set_wheel_unidirection", "stop_focuser",
    ];
    optics.sort();
    assert_eq!(of("optics"), optics);
    assert_eq!(routes.len(), stack.len() + view.len() + optics.len(), "no other backend names");
}

const STACK_ROUTES: &str = r#"{"version":1,"routes":{"iscope_start_stack":"stack","get_stack_state":"stack","iscope_start_view":"view","format_emmc":"stack"}}"#;

fn routes_with_stack(stack_file: &str) -> Routes {
    let r = routes(SMALL, &[]);
    let p = file(stack_file);
    let r = r.with_stack_routes(&p);
    let _ = std::fs::remove_file(&p);
    r
}

#[test]
fn with_handover_a_camera_method_routes_to_stack_and_a_view_method_to_view() {
    let r = routes_with_stack(STACK_ROUTES);
    assert_eq!(r.target_with(r#"{"id":1,"method":"iscope_start_stack","params":{}}"#, true), Stack(Backend::Stack));
    assert_eq!(r.target_with(r#"{"id":"a","method":"get_stack_state"}"#, true), Stack(Backend::Stack));
    assert_eq!(r.target_with(r#"{"id":1,"method":"iscope_start_view"}"#, true), Stack(Backend::View));
    // other methods keep their targets
    assert_eq!(r.target_with(r#"{"id":1,"method":"pi_get_time"}"#, true), System);
    assert_eq!(r.target_with(r#"{"id":1,"method":"get_device_state"}"#, true), Stock);
    // a batch of camera methods goes to the daemons (split by the caller); a batch with any other method is not decided here
    assert_eq!(r.target_with(r#"[{"id":1,"method":"iscope_start_stack"},{"id":2,"method":"get_stack_state"}]"#, true), Stack(Backend::Stack));
    assert_eq!(r.target_with(r#"[{"id":1,"method":"iscope_start_stack"},{"id":2,"method":"iscope_start_view"}]"#, true), Stack(Backend::Stack));
    assert_eq!(r.target_with(r#"[{"id":1,"method":"iscope_start_stack"},{"id":2,"method":"get_device_state"}]"#, true), Stock);
}

#[test]
fn a_view_plan_is_the_views_while_the_handover_is_on_and_stocks_otherwise() {
    let r = routes_with_stack(r#"{"version":1,"routes":{"iscope_start_view":"view"}}"#);
    for text in [
        r#"{"id":1,"method":"set_view_plan","params":{"list":[]}}"#,
        r#"{"id":1,"method":"clear_view_plan"}"#,
        r#"{"id":1,"method":"stop_func","params":{"name":"ViewPlan"}}"#,
    ] {
        assert_eq!(r.target_with(text, true), Stack(Backend::View), "{text}");
        assert_eq!(r.target_with(text, false), Stock, "{text}");
    }
    // another function's stop is stock's
    assert_eq!(r.target_with(r#"{"id":1,"method":"stop_func","params":{"name":"Exposure"}}"#, true), Stock);
}

#[test]
fn the_stop_of_a_hot_pixel_run_is_the_stack_daemons() {
    let r = routes_with_stack(r#"{"version":1,"routes":{"start_create_hpc":"stack"}}"#);
    assert_eq!(r.target_with(r#"{"id":1,"method":"stop_func","params":{"name":"CreateHPC"}}"#, true), Stack(Backend::Stack));
}

/// A bias or flat run has no stop method of its own: the spec ends it with `stop_func` named `CreateCalibFrame`.
#[test]
fn the_stop_of_a_calibration_frame_run_is_the_stack_daemons_while_the_handover_is_on() {
    let r = routes_with_stack(r#"{"version":1,"routes":{"start_create_calib_frame":"stack"}}"#);
    let text = r#"{"id":1,"method":"stop_func","params":{"name":"CreateCalibFrame"}}"#;
    assert_eq!(r.target_with(text, true), Stack(Backend::Stack));
    assert_eq!(r.target_with(text, false), Stock);
}

#[test]
fn without_handover_every_method_routes_exactly_as_before() {
    let with = routes_with_stack(STACK_ROUTES);
    let without = routes(SMALL, &[]);
    for text in [
        r#"{"id":1,"method":"iscope_start_stack","params":{}}"#,
        r#"{"id":1,"method":"get_stack_state"}"#,
        r#"{"id":1,"method":"iscope_start_view"}"#,
        r#"{"id":1,"method":"pi_get_time"}"#,
        r#"{"id":1,"method":"get_device_state"}"#,
        r#"{"id":1,"method":"format_emmc","params":{}}"#,
        r#"{"id":1,"method":"set_setting","params":{"lang":"en"}}"#,
        r#"[{"id":1,"method":"iscope_start_stack"},{"id":2,"method":"get_stack_state"}]"#,
        r#"[{"id":1,"method":"pi_get_time"}]"#,
        "not json",
    ] {
        assert_eq!(with.target_with(text, false), without.target(text), "{text}");
        assert_eq!(with.target(text), without.target(text), "{text}");
    }
    assert_eq!(with.target(r#"{"id":1,"method":"iscope_start_stack"}"#), Stock);
}

#[test]
fn a_refused_method_is_never_sent_to_a_daemon() {
    // the route file wrongly names a refuse method; the refusal still wins
    let r = routes_with_stack(STACK_ROUTES);
    assert_eq!(r.target_with(r#"{"id":1,"method":"format_emmc","params":{}}"#, true), System);
}

#[test]
fn a_missing_or_malformed_route_file_sends_nothing_to_stack() {
    for bad in ["not json", r#"{"version":2,"routes":{"iscope_start_stack":"stack"}}"#, r#"{"version":1,"routes":{"iscope_start_stack":"other"}}"#, r#"{"version":1}"#] {
        let r = routes_with_stack(bad);
        assert_eq!(r.target_with(r#"{"id":1,"method":"iscope_start_stack"}"#, true), Stock, "{bad}");
    }
    let r = routes(SMALL, &[]).with_stack_routes(std::path::Path::new("/nonexistent/stack-routes.json"));
    assert_eq!(r.target_with(r#"{"id":1,"method":"iscope_start_stack"}"#, true), Stock);
}

#[test]
fn the_light_pollution_setting_alone_is_the_optics_daemons() {
    let r = routes_with_stack(include_str!("../stack-routes.json"));
    let set = |params: serde_json::Value| r.stack_backend(&serde_json::json!({"method": "set_setting", "params": params}));
    assert_eq!(set(serde_json::json!({"stack_lenhance": true})), Some(Backend::Optics));
    assert_eq!(set(serde_json::json!({"isp_gain": 80})), Some(Backend::View));
    assert_eq!(set(serde_json::json!({"stack_lenhance": true, "lang": "de"})), None);
}

#[test]
fn the_alpaca_switch_alone_is_the_alpaca_daemons_under_the_hand_over_only() {
    let r = routes_with_stack(include_str!("../stack-routes.json"));
    let set = |params: serde_json::Value| r.stack_backend(&serde_json::json!({"method": "set_setting", "params": params}));
    assert_eq!(set(serde_json::json!({"alpaca_enable": true})), Some(Backend::Alpaca));
    assert_eq!(set(serde_json::json!({"alpaca_enable": true, "lang": "de"})), None);
    assert_eq!(set(serde_json::json!({"typec_mode": "net"})), Some(Backend::Usb));
    assert_eq!(set(serde_json::json!({"typec_mode": "net", "lang": "de"})), None);
    assert_ne!(r.target_with(r#"{"id":1,"method":"set_setting","params":{"alpaca_enable":true}}"#, false), Target::Stack(Backend::Alpaca));
}
