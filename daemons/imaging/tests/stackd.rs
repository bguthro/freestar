//! The live stack service with a fake camera: files in the album, the counters and the events.

use freestar_camera::frame::{RawFrame, SENSOR_HEIGHT, SENSOR_WIDTH};
use freestar_imaging::register::Pose;
use freestar_imaging::stackd::{Opener, Solve, Source, StackService};
use serde_json::json;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn album(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("freestar-stackd-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn camera() -> Opener {
    Box::new(|_, _| {
        let mut n = 0u32;
        let source: Source = Box::new(move || {
            n += 1;
            std::thread::sleep(Duration::from_millis(30));
            // A dim field with a little texture so the frames are not all one value.
            let data = (0..SENSOR_WIDTH * SENSOR_HEIGHT).map(|i| 480 + ((i * 7 + n * 3) % 32) as u16).collect();
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data })
        });
        Ok(source)
    })
}

fn solved() -> Solve {
    Box::new(|_, _| Ok(Pose { ra_deg: 1.0, dec_deg: 2.0, roll_deg: 0.0, scale_arcsec_per_px: 3.6 }))
}

fn wait_for(svc: &StackService, stacked: u64) {
    let t = Instant::now();
    while svc.call("get_stack_state", &json!({}), 0)["result"]["stacked_frame"].as_u64().unwrap_or(0) < stacked {
        assert!(t.elapsed() < Duration::from_secs(60), "frames did not arrive");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn names(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into()).collect()).unwrap_or_default();
    v.sort();
    v
}

#[test]
fn a_stack_grows_saves_its_sub_frames_and_is_saved_when_stopped() {
    let dir = album("grow");
    let svc = StackService::new(dir.clone(), camera(), solved());
    assert_eq!(svc.call("get_stack_info", &json!({}), 1)["result"], json!({"width": 0, "height": 0}));
    let r = svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "TestField", "exposure_ms": 10}), 2);
    assert_eq!(r["code"], 0, "{r}");
    wait_for(&svc, 3);
    assert_eq!(svc.call("iscope_start_stack", &json!({"restart": true}), 3)["code"], 203, "already running");
    let stop = svc.call("iscope_stop_stack", &json!({}), 4);
    assert_eq!(stop["code"], 0);
    let ev = stop["events"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(ev["state"], "cancel");
    assert!(ev["stacked_frame"].as_u64().unwrap() >= 3);
    let file = ev["file_name"].as_str().unwrap();
    assert!(file.starts_with("MyWorks/TestField/Stacked_") && file.contains("_TestField_0.0s_IRCUT_"), "{file}");
    let stack = std::fs::read(dir.join(file)).unwrap();
    let head = String::from_utf8_lossy(&stack[..2880]).to_string();
    assert!(head.contains("NAXIS3  =                    3") && head.contains("Freestar stack"), "stack file header");
    assert!(!head.contains("SITELAT"));
    let gain_card = "GAIN    =                   80";
    assert!(head.contains(gain_card), "stack header carries stock gain, as stock files do");
    let subs = names(&dir.join("MyWorks/TestField_sub"));
    let sub = std::fs::read(dir.join("MyWorks/TestField_sub").join(&subs[0])).unwrap();
    assert!(String::from_utf8_lossy(&sub[..2880]).contains(gain_card), "sub-frame header carries stock gain");
    assert!(subs.len() >= 3 && subs.iter().all(|n| n.starts_with("Light_TestField_") && n.ends_with(".fit")), "{subs:?}");
    assert_eq!(svc.call("get_stack_info", &json!({}), 5)["result"], json!({"width": 1080, "height": 1920}));
    assert_eq!(svc.call("get_stack_state", &json!({}), 6)["result"]["state"], "cancel");
    let polled = svc.call("poll_events", &json!({}), 7)["result"].as_array().unwrap().len();
    assert!(polled >= 4, "start, frames, stop: {polled}");
    assert_eq!(svc.call("poll_events", &json!({}), 8)["result"], json!([]), "events are drained once");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn clear_save_and_restart_behave() {
    let dir = album("clear");
    let svc = StackService::new(dir.clone(), camera(), solved());
    assert_eq!(svc.call("save_stack", &json!({}), 1)["code"], 206, "nothing to save");
    svc.call("iscope_start_stack", &json!({"target_name": "A", "exposure_ms": 10}), 2);
    wait_for(&svc, 2);
    let saved = svc.call("save_stack", &json!({}), 3);
    assert_eq!(saved["code"], 0, "a running stack can be saved: {saved}");
    assert_eq!(svc.call("clear_stack", &json!({}), 4)["code"], 0);
    assert_eq!(svc.call("get_stack_state", &json!({}), 5)["result"]["stacked_frame"], 0);
    assert_eq!(svc.call("get_stack_info", &json!({}), 6)["result"], json!({"width": 0, "height": 0}));
    // A start with restart gives a fresh count.
    svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "A", "exposure_ms": 10}), 7);
    wait_for(&svc, 1);
    svc.shutdown();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn bad_targets_exposures_and_an_unsolved_frame_are_handled() {
    let dir = album("bad");
    let unsolved: Solve = Box::new(|_, _| Err("no_match"));
    let svc = StackService::new(dir.clone(), camera(), unsolved);
    for p in [json!({"target_name": "../x"}), json!({"target_name": ""}), json!({"target_name": "a b"}), json!({"exposure_ms": 0}), json!({"exposure_ms": 700000})] {
        assert_eq!(svc.call("iscope_start_stack", &p, 1)["code"], 207, "{p}");
    }
    assert!(!dir.exists(), "a refused start writes nothing");
    svc.call("iscope_start_stack", &json!({"target_name": "B", "exposure_ms": 10}), 2);
    let t = Instant::now();
    while svc.call("get_stack_state", &json!({}), 0)["result"]["dropped_frame"].as_u64().unwrap_or(0) < 2 {
        assert!(t.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(50));
    }
    let stop = svc.call("iscope_stop_stack", &json!({}), 3);
    assert_eq!(stop["events"].as_array().unwrap().last().unwrap()["stacked_frame"], 0);
    assert!(stop["events"][0].get("file_name").is_none(), "nothing stacked, nothing saved");
    assert!(names(&dir.join("MyWorks/B_sub")).len() >= 2, "sub-frames are kept even when they do not solve");
    assert_eq!(svc.call("nope", &json!({}), 4)["code"], 103);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn wait_event(svc: &StackService, name: &str, state: &str) -> serde_json::Value {
    let t = Instant::now();
    let mut seen = vec![];
    loop {
        for e in svc.call("poll_events", &json!({}), 0)["result"].as_array().unwrap().clone() {
            if e["Event"] == name && e["state"] == state {
                return e;
            }
            seen.push(e);
        }
        assert!(t.elapsed() < Duration::from_secs(60), "no {name} {state}; saw {seen:?}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn a_dark_run_writes_a_master_in_the_library_and_a_stack_uses_it() {
    let dir = album("dark");
    let svc = StackService::new(dir.clone(), camera(), solved()).with_temperature(|| Some(12.34));
    assert_eq!(svc.call("get_dark_files", &json!({}), 1)["result"]["list"][0]["files"], json!([]));
    assert_eq!(svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 0}), 2)["code"], 207);
    assert_eq!(svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 3}), 3)["code"], 0);
    assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "X"}), 4)["code"], 203, "the camera is busy");
    let done = wait_event(&svc, "DarkLibrary", "complete");
    let file = done["file_name"].as_str().unwrap();
    assert!(file.starts_with("darklibrary/10ms/MasterDark_3_0.01s_12.3C_"), "{file}");
    let files = svc.call("get_dark_files", &json!({}), 5)["result"].clone();
    assert_eq!(files["path"], "darklibrary");
    assert_eq!(files["list"][0]["files"][0]["count"], 1);
    assert_eq!(files["list"][0]["files"][0]["name"], "10ms");
    // A stack at the same exposure picks the dark up; one at another exposure does not.
    svc.call("iscope_start_stack", &json!({"target_name": "X", "exposure_ms": 10}), 6);
    let name = svc.call("get_stack_state", &json!({}), 7)["result"]["dark"].clone();
    assert!(name.as_str().unwrap().starts_with("MasterDark_3_"), "{name}");
    svc.call("iscope_stop_stack", &json!({}), 8);
    svc.call("iscope_start_stack", &json!({"target_name": "X", "exposure_ms": 10, "use_dark": false}), 9);
    assert!(svc.call("get_stack_state", &json!({}), 10)["result"]["dark"].is_null());
    svc.shutdown();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_single_exposure_is_saved_and_a_dark_run_can_be_stopped() {
    let dir = album("single");
    let svc = StackService::new(dir.clone(), camera(), solved());
    assert_eq!(svc.call("start_single_expose", &json!({"exposure_ms": 10}), 1)["code"], 0);
    let done = wait_event(&svc, "Exposure", "complete");
    let file = done["file_name"].as_str().unwrap();
    assert!(file.starts_with("MyWorks/SingleExposure/Light_0.0s_IRCUT_") && dir.join(file).exists(), "{file}");
    assert_eq!(svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 50}), 2)["code"], 0);
    std::thread::sleep(Duration::from_millis(100));
    svc.call("stop_create_dark", &json!({}), 3);
    wait_event(&svc, "DarkLibrary", "cancel");
    assert!(!dir.join("darklibrary").exists(), "a stopped run writes no master");
    assert_eq!(svc.call("start_single_expose", &json!({"exposure_ms": 0}), 4)["code"], 207);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_camera_that_dies_mid_stack_fails_the_stack_and_keeps_what_it_has() {
    let dir = album("die");
    let open: Opener = Box::new(|_, _| {
        let mut left = 2;
        let source: Source = Box::new(move || {
            if left == 0 {
                return Err(freestar_camera::error::CaptureError::NoNode);
            }
            left -= 1;
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![500; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize] })
        });
        Ok(source)
    });
    let svc = StackService::new(dir.clone(), open, solved());
    svc.call("iscope_start_stack", &json!({"target_name": "Die", "exposure_ms": 10}), 1);
    let t = Instant::now();
    while svc.call("get_stack_state", &json!({}), 2)["result"]["state"] != "fail" {
        assert!(t.elapsed() < Duration::from_secs(60), "never failed");
        std::thread::sleep(Duration::from_millis(50));
    }
    let st = svc.call("get_stack_state", &json!({}), 3)["result"].clone();
    assert_eq!(st["stacked_frame"], 2);
    let ev = wait_event(&svc, "Stack", "fail");
    assert_eq!(ev["code"], 207);
    assert_eq!(svc.call("save_stack", &json!({}), 4)["code"], 0, "what was stacked can still be saved");
    assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "Die", "exposure_ms": 10, "restart": false}), 5)["code"], 0, "and a new start is allowed");
    svc.shutdown();
    std::fs::remove_dir_all(&dir).unwrap();
}
