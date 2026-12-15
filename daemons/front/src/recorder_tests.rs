// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

fn scratch(tag: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("front-rec-{}-{tag}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn enabled(tag: &str) -> (Recorder, PathBuf) {
    let d = scratch(tag);
    let flag = d.join("flag");
    std::fs::write(&flag, "").unwrap();
    let r = Recorder::open_if_enabled(&flag, &d.join("rec")).expect("a recorder");
    (r, d)
}

fn lines(r: &Recorder) -> Vec<Value> {
    std::fs::read_to_string(r.path()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

#[test]
fn no_flag_means_no_recorder_and_no_file() {
    let d = scratch("noflag");
    assert!(Recorder::open_if_enabled(&d.join("flag"), &d.join("rec")).is_none());
    assert!(!d.join("rec").exists());
}

#[test]
fn a_record_is_one_json_line_with_client_direction_and_the_parsed_message() {
    let (r, _d) = enabled("line");
    r.record(3, true, r#"{"id":7,"method":"get_device_state"}"#);
    r.record(3, false, r#"{"id":7,"code":0}"#);
    let l = lines(&r);
    assert_eq!(l.len(), 2);
    assert_eq!((l[0]["c"].clone(), l[0]["d"].clone(), l[0]["m"].clone()), (json!(3), json!("app"), json!({"id":7,"method":"get_device_state"})));
    assert_eq!((l[1]["d"].clone(), l[1]["m"].clone()), (json!("imager"), json!({"id":7,"code":0})));
    assert!(l[0]["t"].is_number());
}

#[test]
fn a_line_that_is_not_json_is_recorded_as_a_string() {
    let (r, _d) = enabled("text");
    r.record(1, true, "not json \u{1f}");
    assert_eq!(lines(&r)[0]["m"], json!("not json \u{1f}"));
}

#[test]
fn the_file_is_0600_and_the_directory_0700() {
    let (r, d) = enabled("mode");
    assert_eq!(std::fs::metadata(r.path()).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(d.join("rec")).unwrap().permissions().mode() & 0o777, 0o700);
}

#[test]
fn an_unwritable_directory_gives_no_recorder() {
    let d = scratch("nodir");
    let flag = d.join("flag");
    std::fs::write(&flag, "").unwrap();
    std::fs::write(d.join("blocker"), "").unwrap(); // a file where the directory should be
    assert!(Recorder::open_if_enabled(&flag, &d.join("blocker").join("rec")).is_none());
}

#[test]
fn a_write_failure_turns_the_recorder_off_without_panicking() {
    let d = scratch("ro");
    let p = d.join("ro.jsonl");
    std::fs::write(&p, "").unwrap();
    let r = Recorder::from_file(std::fs::File::open(&p).unwrap(), p.clone()); // read-only: every write fails
    r.record(1, true, "{}");
    assert!(!r.is_on());
    r.record(1, true, "{}"); // still no panic
}

#[test]
fn records_from_many_threads_never_interleave_within_a_line() {
    let (r, _d) = enabled("threads");
    let r = Arc::new(r);
    let hs: Vec<_> = (0..8u64)
        .map(|c| {
            let r = r.clone();
            std::thread::spawn(move || {
                for i in 0..50 {
                    r.record(c, true, &format!(r#"{{"id":{i},"method":"m","params":{{"pad":"{}"}}}}"#, "x".repeat(2000)));
                }
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    assert_eq!(lines(&r).len(), 400);
}
