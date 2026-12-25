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

/// A stack of hundreds of frames takes half an hour on the unit and printed nothing until its one JSON line: `--progress` writes a
/// line per frame to stderr (stdout stays the one line), and without it stderr stays empty.
#[test]
fn progress_is_a_line_per_frame_on_stderr_and_only_when_asked_for() {
    let dir = std::env::temp_dir().join(format!("freestar-stack-progress-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("tiles")).unwrap();
    std::fs::write(dir.join("tiles/tiles.json"), r#"{"version": 1, "catalog": "none", "mag_limit": 12.0, "fov_min_deg": 0.6, "fov_max_deg": 1.4, "tiles": []}"#).unwrap();
    let (out, tiles) = (dir.join("out"), dir.join("tiles"));
    let base = ["--out", out.to_str().unwrap(), "--tiles", tiles.to_str().unwrap()];
    // two frames that cannot be read: nothing is stacked (exit 1), but each was a frame the run went through
    let frames = [dir.join("a.fit"), dir.join("b.fit")];
    let frames: Vec<&str> = frames.iter().map(|p| p.to_str().unwrap()).collect();
    let (code, stdout, stderr) = run(&[&base[..], &["--progress"], &frames[..]].concat());
    assert_eq!(code, 1);
    assert_eq!(stdout.lines().count(), 1, "stdout is still the one JSON line: {stdout}");
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines, vec!["freestar-stack: frame 1 of 2, 0 solved", "freestar-stack: frame 2 of 2, 0 solved"]);
    let (_, _, quiet) = run(&[&base[..], &frames[..]].concat());
    assert!(quiet.is_empty(), "no progress unless asked for: {quiet}");
    std::fs::remove_dir_all(&dir).unwrap();
}

