// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

const REPO_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/classification.json");

fn minimal(version: &str, extra: &str) -> String {
    format!(
        r#"{{"version": {version}, "errors": {{"103": "method not found"}}, "methods": {{
            "test": {{"disposition": "answer", "reply": {{"result": "integer", "codes": [0], "errors": {{}}}}}}
            {extra}
        }}}}"#
    )
}

#[test]
fn the_repository_file_loads_with_its_dispositions() {
    let c = load(Path::new(REPO_FILE)).unwrap();
    assert_eq!(c.not_found, (103, "method not found".to_owned()));
    assert_eq!(c.get("test_connection"), Some(&Disposition::Answer));
    assert_eq!(
        c.get("set_setting"),
        Some(&Disposition::WriteThrough { owned_members: vec!["lang".into(), "beep_volume".into()], seed_getter: "get_setting".into() })
    );
    assert_eq!(c.get("popen"), Some(&Disposition::Refuse { code: 210, error: "not supported".into() }));
    assert_eq!(c.get("pi_reboot"), Some(&Disposition::Stock));
    assert_eq!(c.get("no_such_method"), None);
    assert_eq!(c.write_throughs().count(), 1);
}

#[test]
fn a_missing_file_is_an_error() {
    assert!(load(Path::new("/nonexistent/system-classification.json")).is_err());
}

#[test]
fn a_wrong_or_missing_version_is_an_error() {
    assert!(parse(&minimal("1", "")).is_ok());
    let e = parse(&minimal("2", "")).unwrap_err();
    assert!(e.contains("version"), "{e}");
    assert!(parse(&minimal("\"1\"", "")).is_err());
    assert!(parse(r#"{"errors": {"103": "method not found"}, "methods": {}}"#).is_err());
}

#[test]
fn malformed_files_are_errors() {
    assert!(parse("{not json").is_err());
    assert!(parse("[]").is_err());
    // no top-level errors["103"]
    assert!(parse(r#"{"version": 1, "errors": {}, "methods": {"test": {"disposition": "answer"}}}"#).is_err());
    // an unknown disposition
    assert!(parse(&minimal("1", r#","x": {"disposition": "maybe"}"#)).is_err());
    // a refuse entry without a code and its text
    assert!(parse(&minimal("1", r#","x": {"disposition": "refuse", "reply": {"codes": [], "errors": {}}}"#)).is_err());
    assert!(parse(&minimal("1", r#","x": {"disposition": "refuse", "reply": {"codes": [210], "errors": {}}}"#)).is_err());
    // a write-through entry without its members or getter
    assert!(parse(&minimal("1", r#","x": {"disposition": "write_through", "seed_getter": "g"}"#)).is_err());
    assert!(parse(&minimal("1", r#","x": {"disposition": "write_through", "owned_members": ["a"]}"#)).is_err());
}

#[test]
fn the_not_found_text_comes_from_the_file() {
    let c = parse(&minimal("1", "").replace("method not found", "no such thing")).unwrap();
    assert_eq!(c.not_found, (103, "no such thing".to_owned()));
}
