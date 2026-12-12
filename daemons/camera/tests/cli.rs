//! `freestar-capture` as a command: argument handling and named failures. The real camera is exercised on the unit only.

use std::path::PathBuf;
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_freestar-capture")).args(args).output().unwrap()
}

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("freestar-capture-{name}-{}", std::process::id()))
}

fn reason(out: &Output) -> String {
    let line = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value = serde_json::from_str(line.lines().next().expect("a JSON line")).unwrap();
    assert_eq!(v["ok"], false);
    v["reason"].as_str().unwrap().to_string()
}

#[test]
fn help_exits_zero() {
    let out = run(&["-h"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: freestar-capture"));
}

#[test]
fn no_out_is_a_usage_error() {
    let out = run(&["--exposure-us", "1000", "--gain", "0"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: freestar-capture"));
}

#[test]
fn bad_values_have_named_reasons_and_create_nothing() {
    let dir = scratch("bad");
    let d = dir.to_str().unwrap();
    for (args, want) in [
        (vec!["--out", d, "--exposure-us", "0", "--gain", "0"], "bad_exposure"),
        (vec!["--out", d, "--exposure-us", "soon", "--gain", "0"], "bad_exposure"),
        (vec!["--out", d, "--exposure-us", "1000", "--gain", "999"], "bad_gain"),
        (vec!["--out", d, "--exposure-us", "1000", "--gain", "0", "--count", "0"], "bad_count"),
        (vec!["--out", d, "--exposure-us", "1000", "--gain", "0", "--count", "65"], "bad_count"),
    ] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert_eq!(reason(&out), want, "{args:?}");
    }
    assert!(!dir.exists(), "a bad argument created the output directory");
}

#[test]
fn a_missing_node_is_no_node_and_writes_nothing() {
    let dir = scratch("node");
    let out = run(&[
        "--out",
        dir.to_str().unwrap(),
        "--exposure-us",
        "1000",
        "--gain",
        "0",
        "--node",
        "/nonexistent/video",
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(reason(&out), "no_node");
    assert!(!dir.exists());
}

#[test]
fn an_output_path_with_dot_dot_is_refused() {
    let out = run(&["--out", "/tmp/../tmp/freestar-capture-dotdot", "--exposure-us", "1000", "--gain", "0"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(reason(&out), "write_failed");
}

#[test]
fn an_unknown_type_is_a_usage_error() {
    let out = run(&["--out", "/tmp/x", "--exposure-us", "1000", "--gain", "0", "--type", "flat"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: freestar-capture"));
}
