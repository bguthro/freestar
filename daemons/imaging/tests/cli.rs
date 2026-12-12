//! `freestar-stack` as a process: usage errors, and that a bad argument touches nothing.

use std::process::Command;

fn run(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_freestar-stack")).args(args).output().unwrap();
    (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

#[test]
fn help_prints_usage_and_succeeds() {
    let (code, out, _) = run(&["--help"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("usage: freestar-stack"));
}

#[test]
fn no_frames_and_no_out_are_usage_errors() {
    assert_eq!(run(&["--out", "x"]).0, 2);
    assert_eq!(run(&["a.fit"]).0, 2);
}

#[test]
fn a_missing_tile_index_is_a_usage_error_and_creates_nothing() {
    let dir = std::env::temp_dir().join(format!("freestar-stack-cli-{}", std::process::id()));
    let out = dir.join("out");
    let (code, stdout, stderr) = run(&["--out", out.to_str().unwrap(), "--tiles", dir.join("none").to_str().unwrap(), "a.fit"]);
    assert_eq!(code, 2);
    assert!(stdout.is_empty());
    assert!(stderr.contains("freestar-stack"));
    assert!(!out.exists(), "nothing is created for a refused run");
}
