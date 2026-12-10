// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use Target::*;

const SMALL: &str = r#"{
  "version": 1,
  "methods": {
    "pi_get_time": {"group": "time", "disposition": "answer"},
    "test_connection": {"group": "info", "disposition": "answer"},
    "format_emmc": {"group": "system", "disposition": "refuse"},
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
fn a_missing_malformed_or_wrong_version_file_sends_everything_to_stock() {
    let wrong_version = SMALL.replace("\"version\": 1", "\"version\": 2");
    let no_version = SMALL.replace("\"version\": 1,", "");
    let bad_disposition = SMALL.replace("\"disposition\": \"answer\"", "\"disposition\": \"maybe\"");
    let bad_owned = SMALL.replace("[\"lang\", \"beep_volume\"]", "\"lang\"");
    for text in ["not json", "{}", "[]", r#"{"version":1}"#, r#"{"version":1,"methods":[]}"#, &wrong_version, &no_version,
        &bad_disposition, &bad_owned]
    {
        let r = routes(text, &[]);
        assert_eq!(r.target(r#"{"id":1,"method":"pi_get_time"}"#), Stock, "{text}");
        assert_eq!(r.target(r#"{"id":1,"method":"set_setting","params":{"lang":"en"}}"#), Stock, "{text}");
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
