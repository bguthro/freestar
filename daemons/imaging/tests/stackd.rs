//! The live stack service with a fake camera: files in the album, the counters and the events.

use freestar_camera::frame::{RawFrame, SENSOR_HEIGHT, SENSOR_WIDTH};
use freestar_imaging::register::Pose;
use freestar_imaging::stackd::{Opener, SaveFlags, Solve, Source, StackService};
use freestar_solver::extract::Quality;
use freestar_telemetry::Registry;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Mutex;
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
            let data = (0..SENSOR_WIDTH * SENSOR_HEIGHT).map(|i| 480 + ((i * 7 + n * 3) % 32) as u16).collect::<Vec<u16>>().into();
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data })
        });
        Ok(source)
    })
}

fn solved() -> Solve {
    Box::new(|_, _, _| Ok(Pose { ra_deg: 1.0, dec_deg: 2.0, roll_deg: 0.0, scale_arcsec_per_px: 3.6 }))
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
    // where the last frame lies, for the front's dither: the same sky every time here
    assert_eq!(svc.call("get_stack_state", &json!({}), 2)["result"]["offset"], json!([0.0, 0.0]));
    // the spec's code for a second start (`iscope_start_stack` 259); 203 is "equipment is moving" there
    let again = svc.call("iscope_start_stack", &json!({"restart": true}), 3);
    assert_eq!((again["code"].clone(), again["error"].clone()), (json!(259), json!("stack is already running")), "already running");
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
    // stock writes a picture and a thumbnail beside each stack file; so do we
    // `with_extension` would cut the name at the dot of "0.0s", so both are built from the whole name
    let stem = dir.join(file).to_str().unwrap().trim_end_matches(".fit").to_string();
    let (jpg, thn) = (PathBuf::from(format!("{stem}.jpg")), PathBuf::from(format!("{stem}_thn.jpg")));
    for p in [&jpg, &thn] {
        assert_eq!(std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))[..2], [0xff, 0xd8], "{}", p.display());
    }
    assert!(std::fs::metadata(&thn).unwrap().len() < std::fs::metadata(&jpg).unwrap().len());
    for card in ["FILTER  = 'IRCUT   '", "OBJECT  = 'TestField'", "CTYPE1  = 'RA---TAN'", "CRVAL1  =", "CD1_1   =", "INSTRUME= 'Seestar S50'"] {
        assert!(head.contains(card), "the saved stack carries {card}");
    }
    let gain_card = "GAIN    =                   80";
    assert!(head.contains(gain_card), "stack header carries stock gain, as stock files do");
    let sub_dir = dir.join("MyWorks/TestField_sub");
    let mut subs = names(&sub_dir);
    subs.retain(|n| n.ends_with(".fit"));
    // stock writes a picture and a thumbnail beside each sub-frame too, and the app previews from them; they follow the frame
    for n in &subs {
        for tail in [".jpg", "_thn.jpg"] {
            let p = sub_dir.join(format!("{}{tail}", n.trim_end_matches(".fit")));
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while !std::fs::read(&p).is_ok_and(|b| b.ends_with(&[0xff, 0xd9])) {
                assert!(std::time::Instant::now() < until, "no picture {}", p.display());
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
    let sub = std::fs::read(dir.join("MyWorks/TestField_sub").join(&subs[0])).unwrap();
    assert!(String::from_utf8_lossy(&sub[..2880]).contains(gain_card), "sub-frame header carries stock gain");
    for card in ["FILTER  = 'IRCUT   '", "OBJECT  = 'TestField'", "INSTRUME= 'Seestar S50'"] {
        assert!(String::from_utf8_lossy(&sub[..2880]).contains(card), "the sub-frame carries {card}");
    }
    assert!(subs.len() >= 3 && subs.iter().all(|n| n.starts_with("Light_TestField_") && n.ends_with(".fit")), "{subs:?}");
    assert_eq!(svc.call("get_stack_info", &json!({}), 5)["result"], json!({"width": 1080, "height": 1920}));
    assert_eq!(svc.call("get_stack_state", &json!({}), 6)["result"]["state"], "cancel");
    assert_eq!(svc.call("get_stack_state", &json!({}), 6)["result"]["target_name"], "TestField", "the state names the target, for the app's title");
    let polled = svc.call("poll_events", &json!({}), 7)["result"].as_array().unwrap().len();
    assert!(polled >= 4, "start, frames, stop: {polled}");
    assert_eq!(svc.call("poll_events", &json!({}), 8)["result"], json!([]), "events are drained once");
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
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
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn a_catalog_name_with_a_space_is_a_target() {
    // the app names its targets "NGC 7000" and "M 31"; the front hands the view's name to the stack, and a 207 here ended every stack on the unit
    let dir = album("space");
    let svc = StackService::new(dir.clone(), camera(), solved());
    assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "NGC 7000", "exposure_ms": 10}), 1)["code"], 0);
    wait_for(&svc, 1);
    svc.shutdown();
    assert!(dir.join("MyWorks/NGC 7000_sub").exists(), "the album folder keeps the name as the app wrote it");
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn bad_targets_exposures_and_an_unsolved_frame_are_handled() {
    let dir = album("bad");
    let unsolved: Solve = Box::new(|_, _, _| Err("no_match"));
    let svc = StackService::new(dir.clone(), camera(), unsolved);
    for p in [json!({"target_name": "../x"}), json!({"target_name": ""}), json!({"target_name": " a"}), json!({"target_name": "a "}), json!({"target_name": "a/b"}), json!({"exposure_ms": 0}), json!({"exposure_ms": 700000})] {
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
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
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
fn the_sensor_temperature_is_a_metric_apart_from_the_soc_one() {
    let reg = freestar_telemetry::Registry::new();
    let svc = StackService::new(album("m-temp"), camera(), solved()).with_metrics(reg.clone()).with_temperature(|| Some(24.52));
    svc.call("iscope_start_stack", &json!({"target_name": "X", "exposure_ms": 10}), 1);
    let t0 = Instant::now();
    while !reg.render().contains("freestar_sensor_temperature_celsius 24.52") {
        assert!(t0.elapsed() < Duration::from_secs(10), "no sensor temperature gauge: {}", reg.render());
        std::thread::sleep(Duration::from_millis(30));
    }
    svc.call("iscope_stop_stack", &json!({}), 2);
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
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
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
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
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
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![500; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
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
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn a_camera_that_dies_mid_stack_saves_what_it_stacked_without_being_asked() {
    // review R02: nothing saved a stack that ended by itself, and the stop that came later found it not working and did nothing; the
    // next start with restart cleared it, so a night's frames were lost
    let dir = album("die-save");
    let open: Opener = Box::new(|_, _| {
        let mut left = 2;
        let source: Source = Box::new(move || {
            if left == 0 {
                return Err(freestar_camera::error::CaptureError::NoNode);
            }
            left -= 1;
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![500; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
        });
        Ok(source)
    });
    let svc = StackService::new(dir.clone(), open, solved());
    svc.call("iscope_start_stack", &json!({"target_name": "DieSave", "exposure_ms": 10}), 1);
    wait_event(&svc, "Stack", "fail");
    let folder = dir.join("MyWorks").join("DieSave");
    let t = Instant::now();
    let saved = || std::fs::read_dir(&folder).map(|d| d.flatten().any(|f| f.file_name().to_string_lossy().starts_with("Stacked_"))).unwrap_or(false);
    while !saved() {
        assert!(t.elapsed() < Duration::from_secs(60), "the stack the dead camera left was never saved");
        std::thread::sleep(Duration::from_millis(50));
    }
    svc.shutdown();
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn resuming_a_stopped_stack_at_another_exposure_starts_a_new_one_after_saving_the_old() {
    // review R21: the old stack was kept, every frame of the new exposure was refused as a size mismatch without being counted, and the
    // stack ran on with its frame count frozen
    let dir = album("resume-exp");
    let svc = StackService::new(dir.clone(), camera(), solved());
    svc.call("iscope_start_stack", &json!({"target_name": "Resume", "exposure_ms": 10}), 1);
    wait_for(&svc, 2);
    svc.call("iscope_stop_stack", &json!({}), 2);
    let before = svc.call("get_stack_state", &json!({}), 3)["result"]["stacked_frame"].as_u64().unwrap();
    assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "Resume", "exposure_ms": 20, "restart": false}), 4)["code"], 0);
    let t = Instant::now();
    while svc.call("get_stack_state", &json!({}), 5)["result"]["stacked_frame"].as_u64() == Some(before) {
        assert!(t.elapsed() < Duration::from_secs(20), "the frame count stayed at {before}: the frames of the new exposure are refused");
        std::thread::sleep(Duration::from_millis(50));
    }
    svc.shutdown();
    let saved: Vec<String> = names(&dir.join("MyWorks").join("Resume")).into_iter().filter(|n| n.starts_with("Stacked_")).collect();
    assert!(!saved.is_empty(), "the old stack was not saved");
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn a_slow_solve_does_not_keep_the_state_from_being_read() {
    // review R05: the worker held the state lock through the plate solve, so `get_stack_state` waited out a 20 s fallback solve, the front's
    // 8 s call timed out, and it took that for "not stacking"
    let dir = album("slow-solve");
    let slow: Solve = Box::new(|_, _, _| {
        std::thread::sleep(Duration::from_millis(1500));
        Ok(Pose { ra_deg: 1.0, dec_deg: 2.0, roll_deg: 0.0, scale_arcsec_per_px: 3.6 })
    });
    let svc = StackService::new(dir.clone(), camera(), slow);
    svc.call("iscope_start_stack", &json!({"target_name": "SlowSolve", "exposure_ms": 10}), 1);
    std::thread::sleep(Duration::from_millis(500)); // the first frame is in its solve
    let t = Instant::now();
    let state = svc.call("get_stack_state", &json!({}), 2);
    assert!(t.elapsed() < Duration::from_millis(300), "the state read waited {:?} for the solve", t.elapsed());
    assert_eq!(state["code"], 0);
    svc.shutdown();
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

fn line(text: &str, prefix: &str) -> f64 {
    text.lines().find(|l| l.starts_with(prefix)).unwrap_or_else(|| panic!("no {prefix} in {text}")).rsplit(' ').next().unwrap().parse().unwrap()
}

#[test]
fn a_stack_records_frames_and_timings() {
    let dir = album("m-grow");
    let reg = Registry::new();
    let svc = StackService::new(dir.clone(), camera(), solved()).with_metrics(reg.clone());
    svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "TestField", "exposure_ms": 10}), 1);
    wait_for(&svc, 3);
    svc.call("iscope_stop_stack", &json!({}), 2);
    let text = reg.render();
    let n = svc.call("get_stack_state", &json!({}), 3)["result"]["stacked_frame"].as_f64().unwrap();
    assert!(n >= 3.0);
    assert_eq!(line(&text, "freestar_stack_frames_total{result=\"stacked\",reason=\"\"}"), n);
    assert!(line(&text, "freestar_frame_seconds_count{stage=\"stack\"}") >= 3.0, "{text}");
    assert!(line(&text, "freestar_frame_seconds_count{stage=\"capture\"}") >= 3.0);
    assert_eq!(line(&text, "freestar_stack_frames "), n);
    assert!(!text.contains("TestField"), "no target names in metrics");
    svc.shutdown();
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn a_dropped_frame_is_counted_with_a_fixed_reason() {
    let dir = album("m-drop");
    let reg = Registry::new();
    let unsolved: Solve = Box::new(|_, _, _| Err("no_match"));
    let svc = StackService::new(dir.clone(), camera(), unsolved).with_metrics(reg.clone());
    svc.call("iscope_start_stack", &json!({"target_name": "Drops", "exposure_ms": 10}), 1);
    let t = Instant::now();
    while svc.call("get_stack_state", &json!({}), 2)["result"]["dropped_frame"].as_u64().unwrap_or(0) < 2 {
        assert!(t.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(50));
    }
    svc.shutdown();
    let text = reg.render();
    assert!(line(&text, "freestar_stack_frames_total{result=\"dropped\",reason=\"no_match\"}") >= 2.0, "{text}");
    let odd: Solve = Box::new(|_, _, _| Err("a reason nobody has seen"));
    let reg2 = Registry::new();
    let svc = StackService::new(album("m-odd"), camera(), odd).with_metrics(reg2.clone());
    svc.call("iscope_start_stack", &json!({"target_name": "Odd", "exposure_ms": 10}), 1);
    let t = Instant::now();
    while svc.call("get_stack_state", &json!({}), 2)["result"]["dropped_frame"].as_u64().unwrap_or(0) < 1 {
        assert!(t.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(50));
    }
    svc.shutdown();
    let text = reg2.render();
    assert!(line(&text, "freestar_stack_frames_total{result=\"dropped\",reason=\"other\"}") >= 1.0, "{text}");
    assert!(!text.contains("nobody"), "an unknown reason never becomes a label");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(album("m-odd"));
}

#[test]
fn a_failed_camera_and_a_dark_run_are_counted() {
    let dir = album("m-die");
    let reg = Registry::new();
    let open: Opener = Box::new(|_, _| {
        let mut left = 2;
        let source: Source = Box::new(move || {
            if left == 0 {
                return Err(freestar_camera::error::CaptureError::NoNode);
            }
            left -= 1;
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![500; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
        });
        Ok(source)
    });
    let svc = StackService::new(dir.clone(), open, solved()).with_metrics(reg.clone());
    svc.call("iscope_start_stack", &json!({"target_name": "Die", "exposure_ms": 10}), 1);
    wait_event(&svc, "Stack", "fail");
    assert_eq!(line(&reg.render(), "freestar_stack_failed_total"), 1.0);
    svc.shutdown();
    // A dark run that completes counts `ok`.
    let svc = StackService::new(dir.clone(), camera(), solved()).with_metrics(reg.clone());
    svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 2}), 2);
    wait_event(&svc, "DarkLibrary", "complete");
    assert_eq!(line(&reg.render(), "freestar_dark_runs_total{result=\"ok\"}"), 1.0);
    svc.shutdown();
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn scraping_while_stacking_changes_nothing() {
    let dir = album("m-scrape");
    let reg = Registry::new();
    let addr = freestar_telemetry::serve(reg.clone(), "127.0.0.1:0").unwrap();
    let svc = StackService::new(dir.clone(), camera(), solved()).with_metrics(reg.clone());
    svc.call("iscope_start_stack", &json!({"target_name": "Scrape", "exposure_ms": 10}), 1);
    for _ in 0..20 {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        s.write_all(b"GET /metrics HTTP/1.1\r\n\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        assert!(out.starts_with("HTTP/1.1 200"));
        std::thread::sleep(Duration::from_millis(20));
    }
    wait_for(&svc, 3);
    svc.call("iscope_stop_stack", &json!({}), 2);
    let n = svc.call("get_stack_state", &json!({}), 3)["result"]["stacked_frame"].as_f64().unwrap();
    assert_eq!(line(&reg.render(), "freestar_stack_frames_total{result=\"stacked\",reason=\"\"}"), n, "every stacked frame counted once");
    assert_eq!(names(&dir.join("MyWorks/Scrape")).iter().filter(|n| n.ends_with(".fit")).count(), 1, "one stack file");
    svc.shutdown();
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

/// A collector that answers 200 to every request and keeps the bodies it was sent.
fn collector() -> (std::net::SocketAddr, std::sync::Arc<Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies: std::sync::Arc<Mutex<Vec<String>>> = Default::default();
    let out = bodies.clone();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                let head = String::from_utf8_lossy(&buf[..i]).to_ascii_lowercase();
                let length: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                if buf.len() >= i + 4 + length {
                    out.lock().unwrap().push(String::from_utf8_lossy(&buf[i + 4..i + 4 + length]).to_string());
                    break;
                }
            }
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        }
    });
    (addr, bodies)
}

fn exported(bodies: &Mutex<Vec<String>>) -> Vec<serde_json::Value> {
    let mut spans = Vec::new();
    for b in bodies.lock().unwrap().iter() {
        let v: serde_json::Value = serde_json::from_str(b).unwrap();
        for rs in v["resourceSpans"].as_array().unwrap() {
            for ss in rs["scopeSpans"].as_array().unwrap() {
                spans.extend(ss["spans"].as_array().unwrap().iter().cloned());
            }
        }
    }
    spans
}

#[test]
fn a_stack_exports_a_trace_per_frame() {
    let dir = album("t-grow");
    let (addr, bodies) = collector();
    let tracer = freestar_telemetry::Tracer::from_endpoint(Some(&format!("http://{addr}")), "freestar-stackd", "test").unwrap();
    let preview = dir.join("preview.rgb");
    let svc = StackService::new(dir.clone(), camera(), solved()).with_preview(preview).with_tracer(tracer.clone());
    svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "SecretTarget", "exposure_ms": 10}), 1);
    wait_for(&svc, 3);
    svc.call("iscope_stop_stack", &json!({}), 2);
    tracer.flush();
    let spans = exported(&bodies);
    let by = |name: &str| spans.iter().filter(|s| s["name"] == name).cloned().collect::<Vec<_>>();
    let (frames, captures, stacks, solves) = (by("frame"), by("capture"), by("stack"), by("solve"));
    assert!(frames.len() >= 3 && captures.len() >= 3 && stacks.len() >= 3 && solves.len() >= 3, "{} {} {} {}", frames.len(), captures.len(), stacks.len(), solves.len());
    let frame = &frames[0];
    let trace = frame["traceId"].clone();
    let capture = captures.iter().find(|s| s["traceId"] == trace).unwrap();
    let stack = stacks.iter().find(|s| s["traceId"] == trace).unwrap();
    let solve = solves.iter().find(|s| s["traceId"] == trace).unwrap();
    assert_eq!(capture["parentSpanId"], frame["spanId"]);
    assert_eq!(stack["parentSpanId"], frame["spanId"]);
    assert_eq!(solve["parentSpanId"], stack["spanId"]);
    // the two steps after the stack are spans of their own: most of a frame's time on the unit was in no span
    for name in ["save_sub", "preview"] {
        let span = by(name).into_iter().find(|s| s["traceId"] == trace).unwrap_or_else(|| panic!("no {name} span"));
        assert_eq!(span["parentSpanId"], frame["spanId"], "{name}");
    }
    assert_ne!(frames[0]["traceId"], frames[1]["traceId"], "one trace per frame");
    let attrs = frame["attributes"].to_string();
    assert!(attrs.contains("\"result\"") && attrs.contains("stacked") && attrs.contains("exposure_ms"), "{attrs}");
    let all: String = bodies.lock().unwrap().concat();
    assert!(!all.contains("SecretTarget") && !all.contains("TestField"), "no target name in a span");
    svc.shutdown();
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn a_failed_camera_marks_the_capture_span() {
    let dir = album("t-die");
    let (addr, bodies) = collector();
    let tracer = freestar_telemetry::Tracer::from_endpoint(Some(&format!("http://{addr}")), "freestar-stackd", "test").unwrap();
    let open: Opener = Box::new(|_, _| {
        let mut left = 1;
        let source: Source = Box::new(move || {
            if left == 0 {
                return Err(freestar_camera::error::CaptureError::NoNode);
            }
            left -= 1;
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![500; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
        });
        Ok(source)
    });
    let svc = StackService::new(dir.clone(), open, solved()).with_tracer(tracer.clone());
    svc.call("iscope_start_stack", &json!({"target_name": "Die", "exposure_ms": 10}), 1);
    wait_event(&svc, "Stack", "fail");
    tracer.flush();
    let spans = exported(&bodies);
    let failed: Vec<_> = spans.iter().filter(|s| s["name"] == "capture" && s["status"]["code"] == 2).collect();
    assert_eq!(failed.len(), 1, "{spans:?}");
    assert_eq!(failed[0]["status"]["message"], "camera failed");
    svc.shutdown();
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn the_apps_coordinates_of_date_reach_the_solver_as_j2000() {
    // Stock's coordinates are of date; the solver is J2000. In this decade the shift in RA at the Pleiades is 0.3 to 0.7 degrees.
    let seen = std::sync::Arc::new(Mutex::new(Vec::<Option<(f64, f64)>>::new()));
    let log = seen.clone();
    let solve: Solve = Box::new(move |_, _, hint| {
        log.lock().unwrap().push(hint);
        Ok(Pose { ra_deg: 1.0, dec_deg: 2.0, roll_deg: 0.0, scale_arcsec_per_px: 3.6 })
    });
    let svc = StackService::new(album("epoch"), camera(), solve);
    let r = svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "Pleiades", "exposure_ms": 10, "ra_dec": [57.0, 24.2]}), 1);
    assert_eq!(r["code"], 0, "{r}");
    wait_for(&svc, 1);
    svc.call("iscope_stop_stack", &json!({}), 2);
    let (ra, dec) = seen.lock().unwrap()[0].expect("the hint reaches the solver");
    assert!((0.3..0.7).contains(&(57.0 - ra)), "ra {ra}");
    assert!((0.03..0.15).contains(&(24.2 - dec)), "dec {dec}");
}

#[test]
fn a_full_partition_stops_the_saving_but_not_the_stack() {
    let dir = album("full");
    let reg = Registry::new();
    // The partition has 1 MiB left, under the reserve: no sub-frame may be written, and the stack goes on.
    let svc = StackService::new(dir.clone(), camera(), solved()).with_metrics(reg.clone()).with_free_space(|_| Some(1 << 20));
    assert_eq!(svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "Full", "exposure_ms": 10}), 1)["code"], 0);
    wait_for(&svc, 3);
    svc.call("iscope_stop_stack", &json!({}), 2);
    let subs = dir.join("MyWorks").join("Full_sub");
    assert!(std::fs::read_dir(&subs).map(|d| d.count()).unwrap_or(0) == 0, "no sub-frame should have been written");
    let text = reg.render();
    let unsaved: f64 = line(&text, "freestar_subframes_unsaved_total{reason=\"no_room\"}");
    assert!(unsaved >= 3.0, "{text}");
    assert!(svc.call("get_stack_state", &json!({}), 3)["result"]["stacked_frame"].as_u64().unwrap() >= 3);
}

// --- auto-focus through the service -------------------------------------------------------------------------------------------

use freestar_imaging::focus::Focuser;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

/// A focuser the test's camera can see (the position is shared), that can be slow.
struct Rig {
    at: Arc<AtomicI64>,
    moves: Arc<Mutex<Vec<i64>>>,
    delay: Duration,
}
impl Focuser for Rig {
    fn position(&mut self) -> Result<i64, &'static str> {
        Ok(self.at.load(Ordering::SeqCst))
    }
    fn move_to(&mut self, p: i64) -> Result<(), &'static str> {
        std::thread::sleep(self.delay);
        self.at.store(p, Ordering::SeqCst);
        self.moves.lock().unwrap().push(p);
        Ok(())
    }
}

/// Gaussian stars on a noisy sky, as a raw sensor frame; `sigma` is in sensor pixels.
fn starry(sigma: f64, seed: u64) -> RawFrame {
    let (w, h) = (SENSOR_WIDTH as usize, SENSOR_HEIGHT as usize);
    let mut s = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let mut next = move || {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (s >> 33) as f64 / (1u64 << 31) as f64
    };
    let mut px = vec![0f64; w * h];
    for i in 0..30 {
        let (sx, sy) = (60.0 + next() * (w as f64 - 120.0), 60.0 + next() * (h as f64 - 120.0));
        let amp = 6000.0 / (sigma * sigma) * (1.0 + (i % 3) as f64 * 0.5);
        for y in (sy as i64 - 20)..(sy as i64 + 20) {
            for x in (sx as i64 - 20)..(sx as i64 + 20) {
                let d2 = (x as f64 - sx).powi(2) + (y as f64 - sy).powi(2);
                px[y as usize * w + x as usize] += amp * (-d2 / (2.0 * sigma * sigma)).exp();
            }
        }
    }
    RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: px.iter().map(|v| (500.0 + v + (next() - 0.5) * 8.0).clamp(0.0, 65535.0) as u16).collect::<Vec<u16>>().into() }
}

/// A camera whose star size follows the focuser: sharpest at `best`. `stars` false gives an empty sky.
fn focus_camera(at: Arc<AtomicI64>, best: i64, stars: bool) -> Opener {
    Box::new(move |_, _| {
        let at = at.clone();
        let source: Source = Box::new(move || {
            std::thread::sleep(Duration::from_millis(5));
            if !stars {
                return Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![500; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() });
            }
            Ok(starry(1.5 + (at.load(Ordering::SeqCst) - best).abs() as f64 / 150.0, 7))
        });
        Ok(source)
    })
}

fn focus_service(name: &str, start: i64, best: i64, stars: bool, delay: Duration) -> (StackService, Arc<AtomicI64>, Arc<Mutex<Vec<i64>>>) {
    let at = Arc::new(AtomicI64::new(start));
    let moves: Arc<Mutex<Vec<i64>>> = Arc::default();
    let (a, m) = (at.clone(), moves.clone());
    let svc = StackService::new(album(name), focus_camera(at.clone(), best, stars), solved()).with_focuser(move || {
        Ok(Box::new(Rig { at: a.clone(), moves: m.clone(), delay }) as Box<dyn Focuser + Send>)
    });
    (svc, at, moves)
}

#[test]
fn auto_focus_sweeps_and_leaves_the_focuser_at_the_sharpest_position() {
    let (svc, at, moves) = focus_service("af-ok", 1500, 1460, true, Duration::ZERO);
    let r = svc.call("start_auto_focuse", &json!({}), 1);
    assert_eq!(r["code"], 0, "{r}");
    let done = wait_event(&svc, "AutoFocus", "complete");
    let best = done["position"].as_i64().unwrap();
    assert!((best - 1460).abs() <= 30, "{done}");
    assert_eq!(at.load(Ordering::SeqCst), best);
    let m = moves.lock().unwrap().clone();
    assert_eq!(m.last(), Some(&best), "the focuser ends at the best position: {m:?}");
    // every position is reached from above: an upward move is only the run past it, and is at once followed by the move back down
    let mut at = 1500;
    for (i, p) in m.iter().enumerate() {
        if *p > at {
            assert!(m.get(i + 1).is_some_and(|next| next < p), "an upward move to {p} was the last arrival: {m:?}");
        }
        at = *p;
    }
}

/// A sparse field: nothing to measure in the sweep's short frames, stars once the exposure is long enough.
#[test]
fn auto_focus_in_a_sparse_field_sweeps_again_with_longer_frames() {
    let at = Arc::new(AtomicI64::new(1500));
    let seen: Arc<Mutex<Vec<u64>>> = Arc::default();
    let (a, e, cam) = (at.clone(), seen.clone(), at.clone());
    let opener: Opener = Box::new(move |exposure_us, gain| {
        e.lock().unwrap().push(exposure_us);
        focus_camera(cam.clone(), 1460, exposure_us > 500_000)(exposure_us, gain)
    });
    let svc = StackService::new(album("af-sparse"), opener, solved()).with_focuser(move || {
        Ok(Box::new(Rig { at: a.clone(), moves: Arc::default(), delay: Duration::ZERO }) as Box<dyn Focuser + Send>)
    });
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 1)["code"], 0);
    let done = wait_event(&svc, "AutoFocus", "complete");
    assert!((done["position"].as_i64().unwrap() - 1460).abs() <= 30, "{done}");
    assert_eq!(*seen.lock().unwrap(), vec![500_000, 2_000_000]);
}

/// The other sparse-field failure: enough positions measure for a curve, but they are all on one side of the focus.
#[test]
fn auto_focus_with_positions_skipped_and_no_minimum_sweeps_again_with_longer_frames() {
    let at = Arc::new(AtomicI64::new(1500));
    let (a, cam) = (at.clone(), at.clone());
    let opener: Opener = Box::new(move |exposure_us, gain| {
        let (mut short, mut none) = (focus_camera(cam.clone(), 1460, true)(exposure_us, gain)?, focus_camera(cam.clone(), 1460, false)(exposure_us, gain)?);
        let pos = cam.clone();
        let source: Source = Box::new(move || if exposure_us > 500_000 || pos.load(Ordering::SeqCst) > 1520 { short() } else { none() });
        Ok(source)
    });
    let svc = StackService::new(album("af-one-side"), opener, solved()).with_focuser(move || {
        Ok(Box::new(Rig { at: a.clone(), moves: Arc::default(), delay: Duration::ZERO }) as Box<dyn Focuser + Send>)
    });
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 1)["code"], 0);
    let done = wait_event(&svc, "AutoFocus", "complete");
    assert!((done["position"].as_i64().unwrap() - 1460).abs() <= 30, "{done}");
}

/// As the unit's camera: the stream stays open across moves, and the frames captured while nobody read (three capture buffers and
/// one stuck mid-write in the socket) come out first, at once, showing where the focuser was.
fn queueing_camera(at: Arc<AtomicI64>, best: i64) -> Opener {
    Box::new(move |_, _| {
        let at = at.clone();
        let mut held: Option<i64> = None;
        let (mut seen, mut queued) = (None, 0);
        let source: Source = Box::new(move || {
            let now = at.load(Ordering::SeqCst);
            if seen.replace(now).is_some_and(|s| s != now) {
                queued = 4;
            }
            let shown = match held {
                Some(h) if queued > 0 => {
                    queued -= 1;
                    if queued == 0 {
                        held = Some(now);
                    }
                    h
                }
                _ => {
                    std::thread::sleep(Duration::from_millis(500));
                    held = Some(now);
                    now
                }
            };
            Ok(starry(1.5 + (shown - best).abs() as f64 / 150.0, 7))
        });
        Ok(source)
    })
}

#[test]
fn auto_focus_measures_frames_taken_after_the_move_not_ones_queued_before_it() {
    let at = Arc::new(AtomicI64::new(1500));
    let a = at.clone();
    let svc = StackService::new(album("af-queued"), queueing_camera(at.clone(), 1460), solved())
        .with_focuser(move || Ok(Box::new(Rig { at: a.clone(), moves: Arc::default(), delay: Duration::ZERO }) as Box<dyn Focuser + Send>));
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 1)["code"], 0);
    let done = wait_event(&svc, "AutoFocus", "complete");
    let best = done["position"].as_i64().unwrap();
    assert!((best - 1460).abs() <= 15, "{done}");
}

#[test]
fn auto_focus_sends_the_graph_after_every_sample_as_stock_does() {
    let (svc, _, _) = focus_service("af-graph", 1500, 1460, true, Duration::ZERO);
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 1)["code"], 0);
    let mut curves: Vec<serde_json::Value> = vec![];
    let t = Instant::now();
    while !curves.last().is_some_and(|c| c["done"] == true) {
        for e in svc.call("poll_events", &json!({}), 0)["result"].as_array().unwrap().clone() {
            if e["Event"] == "AutoFocus" && e["state"] == "working" && e.get("result").is_some() {
                curves.push(e["result"].clone());
            }
            if e["Event"] == "AutoFocus" && e["state"] == "complete" {
                curves.push(json!({"done": true}));
            }
        }
        assert!(t.elapsed() < Duration::from_secs(60), "{curves:?}");
        std::thread::sleep(Duration::from_millis(30));
    }
    curves.pop();
    assert_eq!(curves.len(), 9, "one graph per sweep position: {curves:?}");
    for (i, c) in curves.iter().enumerate() {
        assert_eq!(c["points"].as_array().unwrap().len(), i + 1);
        assert_eq!(c["status_flag"], 1);
        assert!(c["x_scale"][0].as_i64().unwrap() < c["x_scale"][1].as_i64().unwrap());
        assert!(c["y_scale"][0].as_f64().unwrap() < c["y_scale"][1].as_f64().unwrap());
    }
}

#[test]
fn auto_focus_sweeps_around_the_factory_focus_when_there_is_one() {
    // The focuser starts at 1500 but the factory focus is 1100: the nine positions run 940..1260, and the best is still found.
    let (svc, at, moves) = focus_service("af-factory", 1500, 1100, true, Duration::ZERO);
    let svc = svc.with_focus_center(|| Some(1100));
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 1)["code"], 0);
    let done = wait_event(&svc, "AutoFocus", "complete");
    assert!((done["position"].as_i64().unwrap() - 1100).abs() <= 30, "{done}");
    let m = moves.lock().unwrap().clone();
    assert_eq!(m[0], 940, "{m:?}");
    let positions: Vec<i64> = done["samples"].as_array().unwrap().iter().map(|s| s[0].as_i64().unwrap()).collect();
    assert_eq!(positions, (0..9).map(|i| 940 + 40 * i).collect::<Vec<_>>(), "{done}");
    assert_eq!(at.load(Ordering::SeqCst), done["position"].as_i64().unwrap());
}

#[test]
fn auto_focus_falls_back_to_where_it_is_when_the_factory_focus_is_unknown() {
    let (svc, _at, moves) = focus_service("af-nofactory", 1500, 1460, true, Duration::ZERO);
    let svc = svc.with_focus_center(|| None);
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 1)["code"], 0);
    wait_event(&svc, "AutoFocus", "complete");
    assert_eq!(moves.lock().unwrap()[0], 1340);
}

#[test]
fn auto_focus_with_no_focuser_or_no_stars_fails_and_leaves_the_focus_where_it_was() {
    let svc = StackService::new(album("af-none"), camera(), solved());
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 1)["code"], 207, "no focuser configured");
    let (svc, at, _) = focus_service("af-nostars", 1500, 1460, false, Duration::ZERO);
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 1)["code"], 0);
    let failed = wait_event(&svc, "AutoFocus", "fail");
    assert_eq!(failed["error"], "no star is detected", "{failed}");
    assert_eq!(at.load(Ordering::SeqCst), 1500);
}

#[test]
fn stopping_an_auto_focus_puts_the_focuser_back_and_reports_cancel() {
    let (svc, at, _) = focus_service("af-stop", 1500, 1460, true, Duration::from_millis(150));
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 1)["code"], 0);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(svc.call("stop_auto_focuse", &json!({}), 2)["code"], 0);
    wait_event(&svc, "AutoFocus", "cancel");
    assert_eq!(at.load(Ordering::SeqCst), 1500);
    assert_eq!(svc.call("get_stack_state", &json!({}), 3)["result"]["state"], "cancel");
}

/// The camera connection of a dark, exposure or focus run is let go (cut) before its last event is seen, so the next camera client is not kept
/// waiting by a stream nobody reads (seen on the unit: the next start took 20 to 31 s), and a stop cuts it so the stop does not wait for the
/// exposure in flight (6.8 s).
#[test]
fn a_dark_run_lets_the_camera_go_before_its_last_event_and_a_stop_cuts_it_at_once() {
    use std::sync::atomic::AtomicUsize;
    let cuts = Arc::new(AtomicUsize::new(0));
    let c = cuts.clone();
    let dir = album("cut");
    let svc = StackService::new(dir.clone(), camera(), solved()).with_camera_cancel(move || {
        c.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 2}), 1)["code"], 0);
    // polling the events is what shows the last one; the cut has happened by then
    wait_event(&svc, "DarkLibrary", "complete");
    assert_eq!(cuts.load(Ordering::SeqCst), 1, "cut once, when the run ended");
    assert_eq!(svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 50}), 2)["code"], 0);
    svc.call("stop_create_dark", &json!({}), 3);
    assert!(cuts.load(Ordering::SeqCst) >= 2, "the stop cut the stream");
    wait_event(&svc, "DarkLibrary", "cancel");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Stock answers a second `start_create_dark` 268 `operation is in progress` (seen on the unit, 2026-12-21); the spec lists the same for a
/// second `start_auto_focuse`. A different job holding the camera stays 203.
#[test]
fn a_second_dark_or_focus_run_is_268_but_another_job_in_the_way_is_203() {
    let dir = std::env::temp_dir().join(format!("stackd-268-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let svc = StackService::new(dir.clone(), camera(), solved());
    assert_eq!(svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 50}), 1)["code"], 0);
    let again = svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 50}), 2);
    assert_eq!((again["code"].clone(), again["error"].clone()), (json!(268), json!("operation is in progress")));
    assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "X"}), 3)["code"], 203, "a stack while a dark has the camera");
    svc.call("stop_create_dark", &json!({}), 4);
    let _ = std::fs::remove_dir_all(&dir);
    let (svc, _, _) = focus_service("af-268", 1500, 1460, true, Duration::from_millis(150));
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 5)["code"], 0);
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 6)["code"], 268, "a second focus run");
    svc.call("stop_auto_focuse", &json!({}), 7);
}

#[test]
fn auto_focus_waits_for_a_busy_camera() {
    let (svc, _, _) = focus_service("af-busy", 1500, 1460, true, Duration::ZERO);
    assert_eq!(svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "Busy", "exposure_ms": 10}), 1)["code"], 0);
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 2)["code"], 203);
    svc.call("iscope_stop_stack", &json!({}), 3);
}

#[test]
fn auto_focus_discards_the_frame_that_was_exposing_while_the_focuser_moved() {
    // A camera that lags the focuser by one frame: each frame shows where the focuser was when the PREVIOUS frame was asked for.
    let at = Arc::new(AtomicI64::new(1500));
    let seen = at.clone();
    let open: Opener = Box::new(move |_, _| {
        let (at, mut shown) = (seen.clone(), 1500i64);
        let source: Source = Box::new(move || {
            let frame = starry(1.5 + (shown - 1460).abs() as f64 / 150.0, 7);
            shown = at.load(Ordering::SeqCst);
            Ok(frame)
        });
        Ok(source)
    });
    let (a, m) = (at.clone(), Arc::new(Mutex::new(vec![])));
    let svc = StackService::new(album("af-stale"), open, solved())
        .with_focuser(move || Ok(Box::new(Rig { at: a.clone(), moves: m.clone(), delay: Duration::ZERO }) as Box<dyn Focuser + Send>));
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 1)["code"], 0);
    let done = wait_event(&svc, "AutoFocus", "complete");
    // 1460 is one of the sweep positions, so the sharpest sample must sit exactly there; a stale frame moves it by a whole step.
    let sharpest = done["samples"].as_array().unwrap().iter().min_by(|a, b| a[1].as_f64().unwrap().total_cmp(&b[1].as_f64().unwrap())).unwrap();
    assert_eq!(sharpest[0], 1460, "{done}");
}


/// A camera whose every exposure takes `ms` (the first included), counting the frames it hands back.
fn slow_camera(ms: u64, delivered: std::sync::Arc<std::sync::atomic::AtomicU32>) -> Opener {
    Box::new(move |_, _| {
        let delivered = delivered.clone();
        let source: Source = Box::new(move || {
            std::thread::sleep(Duration::from_millis(ms));
            delivered.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![500; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
        });
        Ok(source)
    })
}

#[test]
fn a_stop_does_not_wait_for_the_exposure_in_flight_and_the_late_frame_is_dropped() {
    // Seen on the unit (release 401): the app could not stop a stack because stop waited out the 5 s exposure.
    let delivered = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let svc = StackService::new(album("fast-stop"), slow_camera(1500, delivered.clone()), solved());
    assert_eq!(svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "Fast", "exposure_ms": 10}), 1)["code"], 0);
    std::thread::sleep(Duration::from_millis(200));
    let t = Instant::now();
    let stop = svc.call("iscope_stop_stack", &json!({}), 2);
    assert!(t.elapsed() < Duration::from_millis(500), "stop took {:?}", t.elapsed());
    assert_eq!(stop["code"], 0);
    assert_eq!(svc.call("get_stack_state", &json!({}), 3)["result"]["state"], "cancel");
    std::thread::sleep(Duration::from_millis(2000));
    assert_eq!(delivered.load(std::sync::atomic::Ordering::SeqCst), 1, "the exposure in flight finished");
    let st = svc.call("get_stack_state", &json!({}), 4)["result"].clone();
    assert_eq!((st["stacked_frame"].clone(), st["dropped_frame"].clone(), st["state"].clone()), (json!(0), json!(0), json!("cancel")), "that frame is not stacked or counted after the stop");
    assert_eq!(svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "Again", "exposure_ms": 10}), 5)["code"], 0, "and a new start is allowed");
    svc.shutdown();
}

fn hint_seen(svc_hint: Option<(f64, f64)>, params: serde_json::Value, name: &str) -> Option<(f64, f64)> {
    let seen = std::sync::Arc::new(Mutex::new(Vec::<Option<(f64, f64)>>::new()));
    let log = seen.clone();
    let solve: Solve = Box::new(move |_, _, hint| {
        log.lock().unwrap().push(hint);
        Ok(Pose { ra_deg: 1.0, dec_deg: 2.0, roll_deg: 0.0, scale_arcsec_per_px: 3.6 })
    });
    let svc = StackService::new(album(name), camera(), solve).with_mount_hint(move || svc_hint);
    assert_eq!(svc.call("iscope_start_stack", &params, 1)["code"], 0);
    wait_for(&svc, 1);
    svc.call("iscope_stop_stack", &json!({}), 2);
    let first = seen.lock().unwrap()[0];
    first
}

#[test]
fn a_start_without_a_hint_uses_where_the_mount_points_in_j2000() {
    // Seen on the unit (release 401): the app's start carries no ra_dec, so every frame dropped as no_hint.
    let (ra, dec) = hint_seen(Some((57.0, 24.2)), json!({"restart": true, "target_name": "Mount", "exposure_ms": 10}), "mount-hint").expect("the mount's position is the hint");
    assert!((0.3..0.7).contains(&(57.0 - ra)), "ra {ra}: of date to J2000 like the app's own coordinates");
    assert!((0.03..0.15).contains(&(24.2 - dec)), "dec {dec}");
}

#[test]
fn the_apps_own_coordinates_win_over_the_mount_and_a_mount_that_cannot_say_gives_no_hint() {
    let (ra, _) = hint_seen(Some((200.0, -10.0)), json!({"restart": true, "target_name": "Own", "exposure_ms": 10, "ra_dec": [57.0, 24.2]}), "own-hint").unwrap();
    assert!((0.3..0.7).contains(&(57.0 - ra)), "the request's ra_dec is used, not the mount's: {ra}");
    assert_eq!(hint_seen(None, json!({"restart": true, "target_name": "None", "exposure_ms": 10}), "no-hint"), None);
}


/// Every Stack/Initialise event the service sent until it stopped working, as (Event, state, cont_capt_frame or -1).
fn run_continuous(solve: Solve, frames: u32, name: &str) -> (Vec<(String, String, i64)>, Vec<serde_json::Value>, StackService) {
    let svc = StackService::new(album(name), camera(), solve).with_capture_mode(move || Some(frames));
    let r = svc.call("iscope_start_stack", &json!({"restart": true, "exposure_ms": 10}), 1);
    assert_eq!(r["code"], 0, "{r}");
    let mut all: Vec<serde_json::Value> = r["events"].as_array().cloned().unwrap_or_default();
    let t = Instant::now();
    loop {
        all.extend(svc.call("poll_events", &json!({}), 0)["result"].as_array().unwrap().clone());
        if svc.call("get_stack_state", &json!({}), 0)["result"]["state"] != "working" {
            all.extend(svc.call("poll_events", &json!({}), 0)["result"].as_array().unwrap().clone());
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(60), "never finished: {all:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    let seq = all.iter().map(|e| (e["Event"].as_str().unwrap_or("").to_string(), e["state"].as_str().unwrap_or("").to_string(), e["cont_capt_frame"].as_i64().unwrap_or(-1))).collect();
    (seq, all, svc)
}

fn tup(e: &str, s: &str, n: i64) -> (String, String, i64) {
    (e.to_string(), s.to_string(), n)
}

#[test]
fn a_continuous_capture_gives_the_camera_back_before_its_last_event_is_seen() {
    // The camera daemon serves one client at a time and waits on this connection until it is cut; the live view starts again the moment
    // the capture's terminal event is seen, so the connection must already be cut then (it was held about 30 s, 2026-12-17).
    let cuts = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let counter = cuts.clone();
    let svc = StackService::new(album("cont-release"), camera(), solved()).with_capture_mode(|| Some(2)).with_camera_cancel(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(svc.call("iscope_start_stack", &json!({"restart": true, "exposure_ms": 10}), 1)["code"], 0);
    let t = Instant::now();
    loop {
        let events = svc.call("poll_events", &json!({}), 0)["result"].as_array().unwrap().clone();
        if events.iter().any(|e| e["Event"] == "Stack" && matches!(e["state"].as_str(), Some("fail" | "complete")) && e.get("cont_capt_frame").is_some()) {
            assert!(cuts.load(Ordering::SeqCst) >= 1, "the terminal event was seen with the camera connection still open");
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(60), "never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_continuous_capture_of_n_frames_sends_stocks_events_and_stops_after_n() {
    // Stock, indoors, 5 frames (docs/validation/continuous-capture-on-stock.md): per frame working n and frame_complete. Initialise
    // (and the dark and focus before it) is the front's job, which is the only one that can move the wheel.
    let unsolved: Solve = Box::new(|_, _, _| Err("no_match"));
    let (seq, all, svc) = run_continuous(unsolved, 3, "cont-fail");
    // (the Exposure events have their own test)
    let seq: Vec<_> = seq.into_iter().filter(|(e, _, _)| e != "Exposure").collect();
    let want = vec![
        tup("Stack", "working", 0),
        tup("Stack", "start", -1),
        tup("Stack", "working", 1),
        tup("Stack", "frame_complete", -1),
        tup("Stack", "working", 2),
        tup("Stack", "frame_complete", -1),
        tup("Stack", "working", 3),
        tup("Stack", "frame_complete", -1),
        tup("Stack", "fail", 3),
    ];
    assert_eq!(seq, want, "{all:?}");
    let done = all.iter().rfind(|e| e["state"] == "frame_complete").unwrap();
    assert_eq!((done["frame_type"].clone(), done["total_frame"].clone(), done["code"].clone()), (json!("light"), json!(3), json!(263)));
    assert_eq!(all.last().unwrap()["code"], 263, "all frames dropped: stock failed with 263");
    assert_eq!(all[0]["route"], json!(["View"]));
    assert_eq!(svc.call("get_stack_state", &json!({}), 0)["result"]["dropped_frame"], 3);
    std::thread::sleep(Duration::from_millis(200));
    assert!(svc.call("poll_events", &json!({}), 0)["result"].as_array().unwrap().is_empty(), "no frame after the nth");
}

#[test]
fn a_continuous_capture_that_stacked_frames_ends_complete_not_fail() {
    // (The success end is not observed on stock yet: complete is the guess, recorded in the validation note.)
    let (seq, all, _svc) = run_continuous(solved(), 2, "cont-ok");
    assert_eq!(seq.last().unwrap(), &tup("Stack", "complete", 2), "{all:?}");
    assert_eq!(all.iter().filter(|e| e["state"] == "frame_complete").count(), 2);
}

#[test]
fn without_the_capture_mode_a_stack_runs_until_stopped_as_before() {
    let svc = StackService::new(album("cont-off"), camera(), solved()).with_capture_mode(|| None);
    svc.call("iscope_start_stack", &json!({"restart": true, "exposure_ms": 10}), 1);
    wait_for(&svc, 4);
    assert_eq!(svc.call("get_stack_state", &json!({}), 0)["result"]["state"], "working");
    svc.call("iscope_stop_stack", &json!({}), 2);
}


#[test]
fn a_continuous_capture_frame_sends_stocks_exposure_events_before_its_stack_events() {
    // The app's countdown to each frame comes from these (docs/validation/continuous-capture-on-stock.md).
    let (_seq, all, _svc) = run_continuous(solved(), 2, "cont-exposure");
    let names: Vec<String> = all
        .iter()
        .filter(|e| e["Event"] == "Exposure" || (e["Event"] == "Stack" && (e["state"] == "working" || e["state"] == "frame_complete")))
        .map(|e| format!("{}:{}{}", e["Event"].as_str().unwrap(), e["page"].as_str().map(|p| format!("{p}/")).unwrap_or_default(), e["state"].as_str().unwrap()))
        .collect();
    let frame = |n: u32| {
        vec![
            "Exposure:working".to_string(),
            "Exposure:stack/start".into(),
            "Exposure:stack/downloading".into(),
            "Exposure:stack/complete".into(),
            "Exposure:complete".into(),
            format!("Stack:working#{n}"),
            "Stack:frame_complete".into(),
        ]
    };
    let mut want = vec!["Stack:working#0".to_string()];
    want.extend(frame(1));
    want.extend(frame(2));
    // number the Stack working events by their cont_capt_frame
    let mut got = vec![];
    let mut it = all.iter().filter(|e| e["Event"] == "Exposure" || (e["Event"] == "Stack" && (e["state"] == "working" || e["state"] == "frame_complete")));
    for n in &names {
        let e = it.next().unwrap();
        got.push(if n == "Stack:working" { format!("Stack:working#{}", e["cont_capt_frame"]) } else { n.clone() });
    }
    assert_eq!(got, want, "{all:?}");
    let start = all.iter().find(|e| e["page"] == "stack" && e["state"] == "start").unwrap();
    assert_eq!((start["exp_us"].clone(), start["gain"].clone()), (json!(10_000), json!(80)));
    let working = all.iter().find(|e| e["Event"] == "Exposure" && e["state"] == "working").unwrap();
    assert_eq!((working["port"].clone(), working["route"].clone()), (json!(4700), json!(["View", "Stack"])));
}

/// Polls without sleeping, as a client that reacts to the event at once does; returns at the job's last event, whichever it is
/// (two dark runs in the same second would write the same master name, so a later run can end in `fail`).
fn wait_last_event_tight(svc: &StackService, name: &str) {
    let t = Instant::now();
    loop {
        for e in svc.call("poll_events", &json!({}), 0)["result"].as_array().unwrap().clone() {
            if e["Event"] == name && matches!(e["state"].as_str(), Some("complete" | "fail" | "cancel")) {
                return;
            }
        }
        assert!(t.elapsed() < Duration::from_secs(60), "no last {name} event");
    }
}

#[test]
fn the_camera_is_free_by_the_time_a_jobs_last_event_is_seen() {
    let dir = album("free");
    let svc = StackService::new(dir.clone(), camera(), solved());
    // each run starts the instant the last one's final event is seen, as a client reacting to it would
    for round in 0..30 {
        let r = svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 1}), 1);
        assert_eq!(r["code"], 0, "round {round}: refused right after the previous run's last event: {r}");
        wait_last_event_tight(&svc, "DarkLibrary");
    }
    svc.shutdown();
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn the_front_can_ask_whether_a_capture_is_continuous_and_has_a_dark() {
    let dir = album("prepare");
    let svc = StackService::new(dir.clone(), camera(), solved()).with_capture_mode(|| Some(5));
    let r = svc.call("prepare_stack", &json!({"exposure_ms": 10}), 1);
    assert_eq!(r["result"], json!({"continuous": true, "dark": false, "exposure_ms": 10}), "{r}");
    assert_eq!(svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 2}), 2)["code"], 0);
    assert_eq!(svc.call("get_job_state", &json!({}), 3)["result"]["working"], true);
    let t = Instant::now();
    let mut events = Vec::new();
    while svc.call("get_job_state", &json!({}), 4)["result"]["working"] == true {
        assert!(t.elapsed() < Duration::from_secs(60), "the dark never ended");
        std::thread::sleep(Duration::from_millis(10));
    }
    events.extend(svc.call("poll_events", &json!({}), 5)["result"].as_array().unwrap().clone());
    let percent: Vec<_> = events.iter().filter(|e| e["state"] == "working").filter_map(|e| e["percent"].as_f64()).collect();
    assert_eq!(percent.last(), Some(&100.0), "{events:?}");
    assert_eq!(svc.call("prepare_stack", &json!({"exposure_ms": 10}), 6)["result"]["dark"], true);
    assert_eq!(svc.call("prepare_stack", &json!({"exposure_ms": 20}), 7)["result"]["dark"], false, "another exposure has none");
    let other = StackService::new(dir, camera(), solved()).with_capture_mode(|| None);
    assert_eq!(other.call("prepare_stack", &json!({"exposure_ms": 10}), 8)["result"]["continuous"], false);
}

#[test]
fn a_dark_reports_fine_progress_while_it_exposes_as_stocks_does() {
    // Stock sent about 100 `DarkLibrary working` events over its 57 s, each with `percent` and `lapse_ms`.
    let slow: Opener = Box::new(|_, _| {
        let source: Source = Box::new(|| {
            std::thread::sleep(Duration::from_millis(600));
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![480; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
        });
        Ok(source)
    });
    let svc = StackService::new(album("finedark"), slow, solved());
    let r = svc.call("start_create_dark", &json!({"exposure_ms": 600, "count": 2}), 1);
    let mut events: Vec<serde_json::Value> = r["events"].as_array().unwrap().clone();
    let t = Instant::now();
    while !events.iter().any(|e| e["state"] == "complete") {
        assert!(t.elapsed() < Duration::from_secs(60), "the dark never ended");
        std::thread::sleep(Duration::from_millis(10));
        events.extend(svc.call("poll_events", &json!({}), 2)["result"].as_array().unwrap().clone());
    }
    let working: Vec<_> = events.iter().filter(|e| e["state"] == "working").collect();
    let percent: Vec<f64> = working.iter().map(|e| e["percent"].as_f64().unwrap_or(-1.0)).collect();
    assert!(percent.len() > 10, "{percent:?}");
    assert!(percent.windows(2).all(|w| w[0] < w[1]) && percent[0] == 0.0 && percent.last() == Some(&100.0), "{percent:?}");
    let lapse: Vec<u64> = working.iter().map(|e| e["lapse_ms"].as_u64().unwrap()).collect();
    assert!(lapse.windows(2).all(|w| w[0] <= w[1]) && *lapse.last().unwrap() >= 1200, "{lapse:?}");
    assert!(events.iter().find(|e| e["state"] == "complete").unwrap()["lapse_ms"].as_u64().unwrap() >= 1200);
    // the app finds the dark's progress by its route, as stock sends it
    assert!(events.iter().all(|e| e["route"] == json!(["View"])), "{events:?}");
}

#[test]
fn auto_focus_events_carry_the_route_the_front_asks_for() {
    // Stock: inside a capture's Initialise its AutoFocus events have route ["View","Initialise"].
    for (params, want, name) in [(json!({"route": ["View", "Initialise"]}), json!(["View", "Initialise"]), "af-route"), (json!({}), json!(["View"]), "af-noroute")] {
        let (svc, _, _) = focus_service(name, 1500, 1460, false, Duration::ZERO);
        let reply = svc.call("start_auto_focuse", &params, 1);
        // stock: `working` with `lapse_ms`, then `start`; no stars is `fail` 279 with its wording
        assert_eq!((reply["events"][0]["state"].clone(), reply["events"][0]["lapse_ms"].clone(), reply["events"][0]["route"].clone()), (json!("working"), json!(0), want.clone()), "{reply}");
        assert_eq!(reply["events"][1], json!({"Event": "AutoFocus", "state": "start"}), "{reply}");
        let end = wait_event(&svc, "AutoFocus", "fail");
        assert_eq!((end["error"].clone(), end["code"].clone(), end["route"].clone()), (json!("no star is detected"), json!(279), want), "{end}");
        assert!(end["lapse_ms"].as_u64().is_some(), "{end}");
    }
}

#[test]
fn a_normal_stack_sends_the_events_stocks_record_button_shows() {
    // Recorded on stock 2026-12-15: working (with route) and start; per frame the Exposure events and frame_complete; on stop
    // Exposure fail 514 and cancel, then Stack cancel.
    let svc = StackService::new(album("normal-events"), camera(), Box::new(|_, _, _| Err("no_match")));
    let r = svc.call("iscope_start_stack", &json!({"restart": true, "exposure_ms": 10}), 1);
    let mut all: Vec<serde_json::Value> = r["events"].as_array().unwrap().clone();
    assert_eq!((all[0]["state"].clone(), all[0]["route"].clone(), all[0]["frame_errcode"].clone()), (json!("working"), json!(["View"]), json!(-1)), "{all:?}");
    assert_eq!((all[1]["Event"].clone(), all[1]["state"].clone()), (json!("Stack"), json!("start")));
    let t = Instant::now();
    while all.iter().filter(|e| e["state"] == "frame_complete").count() < 2 {
        assert!(t.elapsed() < Duration::from_secs(60), "{all:?}");
        std::thread::sleep(Duration::from_millis(20));
        all.extend(svc.call("poll_events", &json!({}), 2)["result"].as_array().unwrap().clone());
    }
    assert!(all.iter().any(|e| e["Event"] == "Exposure" && e["page"] == "stack" && e["state"] == "start" && e["exp_us"] == 10000), "{all:?}");
    let frame = all.iter().find(|e| e["state"] == "frame_complete").unwrap();
    // stock's frame report has a time and no route (with ours the app's stop turned back into record at the first frame)
    assert_eq!((frame["total_frame"].clone(), frame["code"].clone(), frame.get("route").cloned()), (json!(1), json!(263), None));
    assert!(frame["lapse_ms"].as_u64().is_some(), "{frame}");
    // and stock announces the next exposure before it reports the finished frame
    let second_start = all.iter().enumerate().filter(|(_, e)| e["page"] == "stack" && e["state"] == "start").nth(1).unwrap().0;
    assert!(second_start < all.iter().position(|e| e["state"] == "frame_complete").unwrap(), "{all:?}");
    assert_eq!(all.iter().filter(|e| e["Event"] == "Stack" && e["state"] == "working" && e["lapse_ms"] == 0).count(), 1, "the start is told once");
    let stop = svc.call("iscope_stop_stack", &json!({}), 3);
    assert_eq!(stop["code"], 0);
    let after: Vec<serde_json::Value> = svc.call("poll_events", &json!({}), 4)["result"].as_array().unwrap().clone();
    let tail: Vec<(String, String)> = after.iter().rev().take(3).rev().map(|e| (e["Event"].as_str().unwrap().into(), e["state"].as_str().unwrap().into())).collect();
    assert_eq!(tail, vec![("Exposure".into(), "fail".into()), ("Exposure".into(), "cancel".into()), ("Stack".into(), "cancel".into())], "{after:?}");
    assert_eq!(after.last().unwrap()["route"], json!(["View"]));
}

#[test]
fn the_stack_state_says_whether_a_stack_is_running() {
    let svc = StackService::new(album("stacking-flag"), camera(), Box::new(|_, _, _| Err("no_match")));
    let stacking = |svc: &StackService| svc.call("get_stack_state", &json!({}), 9)["result"]["stacking"].clone();
    assert_eq!(stacking(&svc), json!(false));
    svc.call("iscope_start_stack", &json!({"exposure_ms": 10}), 1);
    assert_eq!(stacking(&svc), json!(true));
    svc.call("iscope_stop_stack", &json!({}), 2);
    assert_eq!(stacking(&svc), json!(false));
}

/// The picture the app is shown: LE u16 width and height, then width x height x RGB u16.
fn picture(path: &std::path::Path) -> (usize, usize, Vec<u16>) {
    let b = std::fs::read(path).unwrap();
    let words: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    (words[0].into(), words[1].into(), words[2..].to_vec())
}

#[test]
fn the_stacked_picture_is_written_for_the_app_and_removed_with_the_stack() {
    let dir = album("preview");
    let file = dir.join("run/stacked.rgb");
    let svc = StackService::new(dir.clone(), camera(), solved()).with_preview(file.clone());
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"an earlier run's").unwrap();
    svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "A", "exposure_ms": 10}), 1);
    wait_for(&svc, 2);
    svc.call("iscope_stop_stack", &json!({}), 2);
    let (w, h, rgb) = picture(&file);
    assert_eq!((w, h, rgb.len()), (1080, 1920, 1080 * 1920 * 3), "the stopped stack's picture stays");
    assert!(rgb.iter().any(|v| *v > 0));
    assert_eq!(svc.call("clear_stack", &json!({}), 3)["code"], 0);
    assert!(!file.exists(), "a cleared stack has no picture");
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn the_apps_dbe_setting_removes_the_background_gradient_from_its_picture() {
    // a background that rises from one edge of the sensor to the other
    let sloped = || -> Opener {
        Box::new(|_, _| {
            let source: Source = Box::new(|| {
                std::thread::sleep(Duration::from_millis(30));
                let data = (0..SENSOR_HEIGHT).flat_map(|y| (0..SENSOR_WIDTH).map(move |x| (1000 + y * 4 + (x * 7) % 32) as u16)).collect::<Vec<u16>>().into();
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data })
            });
            Ok(source)
        })
    };
    // the spread of the green background between the picture's left and right edges (the frame is turned a quarter)
    let slope = |dbe: bool| {
        let dir = album(if dbe { "dbe-on" } else { "dbe-off" });
        let file = dir.join("stacked.rgb");
        std::fs::create_dir_all(&dir).unwrap();
        let svc = StackService::new(dir.clone(), sloped(), solved()).with_preview(file.clone()).with_dbe(move || dbe);
        svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "A", "exposure_ms": 10}), 1);
        wait_for(&svc, 1);
        svc.call("iscope_stop_stack", &json!({}), 2);
        let (w, h, rgb) = picture(&file);
        let green = |x: usize| (0..h).map(|y| f64::from(rgb[(y * w + x) * 3 + 1])).sum::<f64>() / h as f64;
        let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
        (green(w - 20) - green(20)).abs()
    };
    let (off, on) = (slope(false), slope(true));
    assert!(off > 1000.0 && on < off / 4.0, "without DBE {off}, with {on}");
}

#[test]
fn a_saved_frame_is_solved_from_the_hint_and_answered_in_the_coordinates_of_date() {
    let dir = album("solveframe");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("solve.raw");
    let hinted = std::sync::Arc::new(Mutex::new(None));
    let seen = hinted.clone();
    let solve: Solve = Box::new(move |_, _, hint| {
        *seen.lock().unwrap() = hint;
        Ok(Pose { ra_deg: 56.75, dec_deg: 24.12, roll_deg: 0.0, scale_arcsec_per_px: 2.4 })
    });
    let svc = StackService::new(dir.clone(), camera(), solve).with_solve_file(file.clone());
    let raw: Vec<u8> = [SENSOR_WIDTH as u16, SENSOR_HEIGHT as u16]
        .into_iter()
        .chain(std::iter::repeat_n(500u16, (SENSOR_WIDTH * SENSOR_HEIGHT) as usize))
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(&file, raw).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    let r = svc.call("solve_frame", &json!({"ra": 3.8, "dec": 24.2, "exposure_ms": 500}), 1);
    assert_eq!(r["code"], 0, "{r}");
    let (ra, dec) = freestar_imaging::epoch::to_j2000(3.8 * 15.0, 24.2, now);
    let hint = hinted.lock().unwrap().unwrap();
    assert!((hint.0 - ra).abs() < 1e-4 && (hint.1 - dec).abs() < 1e-4, "{hint:?} {ra} {dec}");
    let (ra, dec) = freestar_imaging::epoch::of_date(56.75, 24.12, now);
    assert!((r["result"]["ra"].as_f64().unwrap() - ra / 15.0).abs() < 0.001 && (r["result"]["dec"].as_f64().unwrap() - dec).abs() < 0.001, "{r}");
    let roll = freestar_imaging::epoch::roll_of_date(56.75, 24.12, 0.0, now);
    assert!((r["result"]["roll"].as_f64().unwrap() - roll).abs() < 0.001, "{r}");
    assert!(!file.exists(), "a frame is solved once");
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn a_wide_solve_uses_the_wide_solver_and_answers_251_without_one() {
    let dir = album("wideframe");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("solve.raw");
    let ran = std::sync::Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let (a, b) = (ran.clone(), ran.clone());
    let plain: Solve = Box::new(move |_, _, _| {
        a.lock().unwrap().push("plain");
        Err("no_match")
    });
    let wide: Solve = Box::new(move |_, _, _| {
        b.lock().unwrap().push("wide");
        Ok(Pose { ra_deg: 300.0, dec_deg: -10.0, roll_deg: 0.0, scale_arcsec_per_px: 2.4 })
    });
    let raw = || -> Vec<u8> {
        [SENSOR_WIDTH as u16, SENSOR_HEIGHT as u16].into_iter().chain(std::iter::repeat_n(500u16, (SENSOR_WIDTH * SENSOR_HEIGHT) as usize)).flat_map(u16::to_le_bytes).collect()
    };
    let ask = json!({"ra": 3.8, "dec": 24.2, "exposure_ms": 500, "wide": true});
    let without = StackService::new(dir.clone(), camera(), Box::new(|_, _, _| Err("no_match"))).with_solve_file(file.clone());
    std::fs::write(&file, raw()).unwrap();
    assert_eq!(without.call("solve_frame", &ask, 1)["code"], 251, "no wide solver");
    let svc = StackService::new(dir.clone(), camera(), plain).with_solve_file(file.clone()).with_wide_solve(wide);
    std::fs::write(&file, raw()).unwrap();
    assert_eq!(svc.call("solve_frame", &ask, 2)["code"], 0);
    std::fs::write(&file, raw()).unwrap();
    assert_eq!(svc.call("solve_frame", &json!({"ra": 3.8, "dec": 24.2, "exposure_ms": 500}), 3)["code"], 251, "a plain ask still uses the plain solver");
    assert_eq!(*ran.lock().unwrap(), vec!["wide", "plain"]);
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn an_unsolved_or_missing_frame_answers_251() {
    let dir = album("unsolvedframe");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("solve.raw");
    let unsolved: Solve = Box::new(|_, _, _| Err("no_match"));
    let svc = StackService::new(dir.clone(), camera(), unsolved).with_solve_file(file.clone());
    let ask = json!({"ra": 3.8, "dec": 24.2, "exposure_ms": 500});
    assert_eq!(svc.call("solve_frame", &ask, 1)["code"], 251, "no frame");
    std::fs::write(&file, [2u8, 0, 1, 0, 1, 0, 2, 0]).unwrap();
    assert_eq!(svc.call("solve_frame", &ask, 2)["code"], 251, "a frame that does not solve");
    std::fs::write(&file, [9u8, 0, 9, 0, 1, 0]).unwrap();
    assert_eq!(svc.call("solve_frame", &ask, 3)["code"], 251, "a short file");
    assert_eq!(svc.call("solve_frame", &json!({}), 4)["code"], 207, "no hint");
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn with_the_light_pollution_filter_on_the_frames_and_the_stack_are_named_lp() {
    let dir = album("lpnames");
    let solve: Solve = Box::new(|_, _, _| Ok(Pose { ra_deg: 10.0, dec_deg: 20.0, roll_deg: 0.0, scale_arcsec_per_px: 2.4 }));
    let svc = StackService::new(dir.clone(), camera(), solve).with_lp_filter(|| true);
    assert_eq!(svc.call("start_single_expose", &json!({"exposure_ms": 1}), 1)["code"], 0);
    wait_event(&svc, "Exposure", "complete");
    assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "TestField", "exposure_ms": 1, "register": "identity"}), 2)["code"], 0);
    wait_for(&svc, 1);
    svc.call("iscope_stop_stack", &json!({}), 3);
    let names = |d: &str| -> Vec<String> {
        std::fs::read_dir(dir.join("MyWorks").join(d)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()
    };
    for d in ["SingleExposure", "TestField_sub", "TestField"] {
        let n = names(d);
        assert!(!n.is_empty() && n.iter().filter(|n| n.ends_with(".fit")).all(|n| n.contains("_LP_")), "{d}: {n:?}");
    }
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn a_stop_does_not_wait_for_the_exposure_in_flight() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = album("stopfast");
    let solve: Solve = Box::new(|_, _, _| Ok(Pose { ra_deg: 10.0, dec_deg: 20.0, roll_deg: 0.0, scale_arcsec_per_px: 2.4 }));
    let canceled = std::sync::Arc::new(AtomicBool::new(false));
    // a camera whose exposure takes until the connection to it is cut
    let seen = canceled.clone();
    let open: Opener = Box::new(move |_, _| {
        let seen = seen.clone();
        seen.store(false, Ordering::SeqCst);
        let source: Source = Box::new(move || {
            while !seen.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(freestar_camera::error::CaptureError::CaptureFailed)
        });
        Ok(source)
    });
    let hang_up = canceled.clone();
    let svc = StackService::new(dir.clone(), open, solve).with_camera_cancel(move || hang_up.store(true, Ordering::SeqCst));
    assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "T", "exposure_ms": 10000}), 1)["code"], 0);
    std::thread::sleep(std::time::Duration::from_millis(100));
    svc.call("iscope_stop_stack", &json!({}), 2);
    assert!(canceled.load(Ordering::SeqCst), "the camera connection was not cut");
    // the worker leaves quietly: a stack that was stopped did not fail
    std::thread::sleep(std::time::Duration::from_millis(200));
    let events = svc.call("poll_events", &json!({}), 3);
    let failed = events["result"].as_array().map(|e| e.iter().any(|e| e["error"] == "camera failed")).unwrap_or(false);
    assert!(!failed, "{events}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A stack whose first five frames are good and the rest poor, run until two have been dropped: (sub-frame files, stacked, dropped, events).
fn run_with_poor_frames(name: &str, flags: Option<SaveFlags>) -> (usize, u64, u64, Vec<serde_json::Value>) {
    let n = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let good = Quality { stars: 40, width: 2.0, elongation: 1.1, doubled: false };
    let dir = album(name);
    let mut svc = StackService::new(dir.clone(), camera(), solved()).with_quality(move |_: &_| {
        if n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 5 { good } else { Quality { stars: 5, ..good } }
    });
    if flags.is_some() {
        svc = svc.with_save_flags(move || flags);
    }
    svc.call("iscope_start_stack", &json!({"target_name": "Q", "exposure_ms": 10}), 1);
    let (mut events, t) = (Vec::new(), Instant::now());
    while svc.call("get_stack_state", &json!({}), 0)["result"]["dropped_frame"].as_u64().unwrap_or(0) < 2 {
        assert!(t.elapsed() < Duration::from_secs(60), "frames did not arrive");
        events.extend(svc.call("poll_events", &json!({}), 0)["result"].as_array().unwrap().clone());
        std::thread::sleep(Duration::from_millis(50));
    }
    let stop = svc.call("iscope_stop_stack", &json!({}), 2);
    events.extend(svc.call("poll_events", &json!({}), 0)["result"].as_array().unwrap().clone());
    let last = stop["events"].as_array().unwrap().last().unwrap().clone();
    let subs = names(&dir.join("MyWorks/Q_sub")).iter().filter(|n| n.ends_with(".fit")).count();
    let _ = std::fs::remove_dir_all(&dir);
    (subs, last["stacked_frame"].as_u64().unwrap(), last["dropped_frame"].as_u64().unwrap(), events)
}

#[test]
fn a_poor_quality_frame_is_not_stacked_and_is_reported_dropped() {
    let (_, stacked, dropped, events) = run_with_poor_frames("poor", None);
    assert_eq!(stacked, 5);
    assert!(dropped >= 2);
    let drop = events.iter().find(|e| e["dropped_reason"] == "poor_quality").expect("a Stack event with the reason");
    assert_eq!((drop["frame_errcode"].clone(), drop["Event"].clone()), (json!(263), json!("Stack")));
}

#[test]
fn a_failed_frame_is_saved_only_with_save_discrete_frame_on() {
    let (subs, stacked, dropped, _) = run_with_poor_frames("save-all", Some(SaveFlags { all: true, ok: false }));
    assert_eq!(subs as u64, stacked + dropped, "every frame, the poor ones too");
    let (subs, stacked, _, _) = run_with_poor_frames("save-ok", Some(SaveFlags { all: false, ok: true }));
    assert_eq!(subs as u64, stacked, "only the frames that stacked (stock's defaults)");
}

#[test]
fn a_stacked_frame_is_saved_with_either_flag_and_not_with_both_off() {
    let (subs, stacked, _, _) = run_with_poor_frames("save-none", Some(SaveFlags { all: false, ok: false }));
    assert_eq!((subs, stacked), (0, 5));
}

#[test]
fn unreadable_flags_save_every_frame() {
    let (subs, stacked, dropped, _) = run_with_poor_frames("save-unknown", None);
    assert_eq!(subs as u64, stacked + dropped);
}

#[test]
fn find_disc_reads_the_saved_frame_and_says_where_the_bright_disc_is() {
    let dir = album("finddisc");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("solve.raw");
    let svc = StackService::new(dir.clone(), camera(), Box::new(|_, _, _| Err("no_match"))).with_solve_file(file.clone());
    let (w, h) = (300usize, 500usize);
    let write = |disc: Option<(f64, f64)>| {
        let px = (0..w * h).map(|i| match disc {
            Some((cx, cy)) if (((i % w) as f64 - cx).powi(2) + ((i / w) as f64 - cy).powi(2)) <= 6400.0 => 4000u16,
            _ => 100,
        });
        let raw: Vec<u8> = [w as u16, h as u16].into_iter().chain(px).flat_map(u16::to_le_bytes).collect();
        std::fs::write(&file, raw).unwrap();
    };
    assert_eq!(svc.call("find_disc", &json!({}), 1)["code"], 207, "no frame saved");
    write(Some((120.0, 300.0)));
    let r = svc.call("find_disc", &json!({}), 2);
    assert_eq!(r["code"], 0, "{r}");
    let (res, cx) = (&r["result"], r["result"]["cx"].as_f64().unwrap());
    assert!(res["found"] == true && (cx - 120.0).abs() < 1.0 && (res["cy"].as_f64().unwrap() - 300.0).abs() < 1.0, "{res}");
    assert!(res["width"] == 300 && res["height"] == 500 && res["touches_edge"] == false, "{res}");
    assert!(!file.exists(), "the frame is used up, as a solve uses it");
    write(None);
    assert_eq!(svc.call("find_disc", &json!({}), 3)["result"], json!({"found": false}));
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn a_name_with_punctuation_is_a_target_and_one_that_climbs_out_of_the_album_is_not() {
    // the app can send "Barnard's Galaxy" or "Heart (IC 1805)": the album folder keeps the name, only a path trick is refused
    for (n, name) in ["Barnard's Galaxy", "Heart (IC 1805)", "M 31.", "Messier 42 \u{2013} Orion"].into_iter().enumerate() {
        let dir = album(&format!("punct{n}"));
        let svc = StackService::new(dir.clone(), camera(), solved());
        assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": name, "exposure_ms": 10}), 1)["code"], 0, "{name}");
        wait_for(&svc, 1);
        svc.shutdown();
        assert!(dir.join(format!("MyWorks/{name}_sub")).exists(), "{name}");
        let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
    }
    let dir = album("climb");
    let svc = StackService::new(dir.clone(), camera(), solved());
    for name in [".", "..", ".hidden", "a\\b", "a\u{0}b", "line\nbreak", "a:b"] {
        assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": name, "exposure_ms": 10}), 1)["code"], 207, "{name:?}");
    }
}

#[test]
fn a_saved_picture_in_the_album_is_labeled_and_nothing_outside_it_is_read() {
    use freestar_imaging::debayer::Rgb;
    use freestar_imaging::fits::{to_bytes_with, Meta, Sky};
    let dir = album("annotate");
    let svc = StackService::new(dir.clone(), camera(), solved());
    let rgb = Rgb { width: 40, height: 60, planes: [vec![900.0; 2400], vec![900.0; 2400], vec![900.0; 2400]] };
    let meta = Meta { exposure_s: 10.0, gain: 80, stack_count: 3 };
    let pose = Pose { ra_deg: 148.8882, dec_deg: 69.0653, roll_deg: 0.0, scale_arcsec_per_px: 2.39 };
    std::fs::create_dir_all(dir.join("MyWorks/M81")).unwrap();
    std::fs::write(dir.join("MyWorks/M81/a.fit"), to_bytes_with(&rgb, &meta, &Sky { pose: Some(pose), object: None, filter: None })).unwrap();
    std::fs::write(dir.join("MyWorks/M81/unsolved.fit"), to_bytes_with(&rgb, &meta, &Sky::default())).unwrap();
    let ask = |params| svc.call("get_annotate_result", &params, 9);
    let r = ask(json!({"file_path": "MyWorks/M81/a.fit"}));
    assert_eq!(r["code"], 0, "{r}");
    assert_eq!(r["result"]["image_size"], json!([40, 60]));
    assert_eq!(r["result"]["annotations"][0]["names"][0], "NGC 3031");
    // stock's forms: the name alone, and the name alone in a list
    assert_eq!(ask(json!("MyWorks/M81/a.fit"))["code"], 0);
    assert_eq!(ask(json!(["MyWorks/M81/a.fit"]))["code"], 0);
    // no file named: there is no cached result of a live picture
    assert_eq!(ask(json!({}))["code"], 207);
    assert_eq!(ask(json!({"file_path": 3}))["code"], 105);
    for path in ["MyWorks/M81/gone.fit", "MyWorks/M81/unsolved.fit", "MyWorks/../MyWorks/M81/a.fit", "/etc/passwd"] {
        let r = ask(json!({"file_path": path}));
        assert_eq!((r["code"].clone(), r["error"].clone()), (json!(220), json!("fail to read file")), "{path}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_live_stacks_picture_is_labeled_when_no_file_is_named() {
    let dir = album("annotate-live");
    let m81: Solve = Box::new(|_, _, _| Ok(Pose { ra_deg: 148.8882, dec_deg: 69.0653, roll_deg: 0.0, scale_arcsec_per_px: 2.39 }));
    let svc = StackService::new(dir.clone(), camera(), m81);
    // what the app's live screen sends: "the latest picture"
    let latest = json!({"img_id": 65535});
    assert_eq!(svc.call("get_annotate_result", &latest, 1)["code"], 207, "nothing stacked yet");
    assert_eq!(svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "Live", "exposure_ms": 10}), 2)["code"], 0);
    wait_for(&svc, 1);
    let r = svc.call("get_annotate_result", &latest, 3);
    assert_eq!(r["code"], 0, "{r}");
    assert_eq!((r["result"]["image_size"].clone(), r["result"]["image_id"].clone()), (json!([1080, 1920]), json!(65535)));
    assert!(r["result"]["annotations"].as_array().unwrap().iter().any(|a| a["names"][0] == "NGC 3031"), "{r}");
    svc.call("iscope_stop_stack", &json!({}), 4);
    // the picture stays on the screen after the stop, and so do its labels
    assert_eq!(svc.call("get_annotate_result", &json!({}), 5)["code"], 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_mosaic_is_composed_in_the_background_and_answered_at_once() {
    use freestar_imaging::debayer::Rgb;
    use freestar_imaging::fits::{to_bytes_with, Meta, Sky};
    let dir = album("compose");
    let svc = StackService::new(dir.clone(), camera(), solved());
    for (i, ra) in [114.59, 114.61].iter().enumerate() {
        let pose = Pose { ra_deg: *ra, dec_deg: 17.2, roll_deg: 0.0, scale_arcsec_per_px: 2.39 };
        let rgb = Rgb { width: 40, height: 60, planes: [vec![900.0; 2400], vec![900.0; 2400], vec![900.0; 2400]] };
        let bytes = to_bytes_with(&rgb, &Meta { exposure_s: 10.0, gain: 80, stack_count: 3 }, &Sky { pose: Some(pose), object: None, filter: Some("IRCUT".into()) });
        let d = dir.join("MyWorks").join(format!("Sky_tile_{i}"));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(format!("Stacked_3_Sky_tile_{i}_10.0s_IRCUT_20261222-000000.fit")), bytes).unwrap();
    }
    assert_eq!(svc.call("compose_mosaic", &json!({}), 1)["code"], 207, "a mosaic with no name");
    // a run that began after these tiles were saved has none of them
    let later = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64() + 3600.0;
    assert_eq!(svc.call("compose_mosaic", &json!({"name": "Sky", "since": later}), 2)["code"], 0);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!dir.join("MyWorks/Sky_mosaic").exists(), "older tiles were joined");
    assert_eq!(svc.call("compose_mosaic", &json!({"name": "Sky"}), 2)["code"], 0);
    let t = Instant::now();
    let made = || std::fs::read_dir(dir.join("MyWorks/Sky_mosaic")).map(|d| d.flatten().any(|f| f.file_name().to_string_lossy().ends_with(".fit"))).unwrap_or(false);
    while !made() {
        assert!(t.elapsed() < Duration::from_secs(20), "the mosaic was never made");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn a_poll_whose_client_has_gone_does_not_take_the_events() {
    // review R04: a pump poll that timed out at 8 s left its request in the backlog, and stackd, free again, served it first and emptied
    // the queue into a closed socket: the stack's cancel event reached no one
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    let dir = album("abandoned-poll");
    let svc = StackService::new(dir.clone(), camera(), solved());
    svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "Polled", "exposure_ms": 10}), 1);
    wait_for(&svc, 2);
    svc.call("iscope_stop_stack", &json!({}), 2);
    let sock = std::env::temp_dir().join(format!("fs-abandoned-poll-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).unwrap();
    let mut gone = UnixStream::connect(&sock).unwrap();
    writeln!(gone, r#"{{"id":1,"method":"poll_events","params":{{}}}}"#).unwrap();
    drop(gone);
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| freestar_imaging::stackd::serve_control(&listener, &svc, &stop));
        let mut c = UnixStream::connect(&sock).unwrap();
        writeln!(c, r#"{{"id":2,"method":"poll_events","params":{{}}}}"#).unwrap();
        let mut line = String::new();
        BufReader::new(&c).read_line(&mut line).unwrap();
        stop.store(true, std::sync::atomic::Ordering::SeqCst); // before the assert, so a failure does not leave the server running
        let reply: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert!(reply["result"].as_array().unwrap().len() >= 3, "the events were taken by the poll that nobody read: {reply}");
    });
    let _ = std::fs::remove_file(&sock);
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}


/// The preview renders a stack of `exposure_ms` frames made, and how many of them outlived their frame's span (stacking did not wait).
/// Counted by when spans end, not by how many there are: how fast a render is depends on the machine.
fn previews_per_stack(name: &str, exposure_ms: u64) -> (usize, usize) {
    let dir = album(name);
    let file = dir.join("preview.rgb");
    std::fs::create_dir_all(&dir).unwrap();
    let (addr, bodies) = collector();
    let tracer = freestar_telemetry::Tracer::from_endpoint(Some(&format!("http://{addr}")), "freestar-stackd", "test").unwrap();
    let svc = StackService::new(dir.clone(), camera(), solved()).with_preview(file.clone()).with_tracer(tracer.clone());
    svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "A", "exposure_ms": exposure_ms}), 1);
    wait_for(&svc, 6);
    assert!(file.exists(), "the first picture is there with the first frames");
    svc.call("iscope_stop_stack", &json!({}), 2);
    svc.call("clear_stack", &json!({}), 3);
    std::thread::sleep(Duration::from_secs(2)); // any render still running ends
    tracer.flush();
    let spans = exported(&bodies);
    let ends = |s: &serde_json::Value| s["endTimeUnixNano"].as_str().unwrap().parse::<u64>().unwrap();
    let previews: Vec<_> = spans.iter().filter(|s| s["name"] == "preview").collect();
    let outlived = previews.iter().filter(|p| spans.iter().any(|f| f["spanId"] == p["parentSpanId"] && ends(p) > ends(f))).count();
    svc.shutdown();
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
    (previews.len(), outlived)
}

#[test]
fn stacking_does_not_wait_for_a_preview_that_takes_longer_than_the_exposure() {
    let (renders, outlived) = previews_per_stack("preview-behind", 1);
    assert!(outlived > 0, "{outlived} of {renders} renders ran past their frame");
}

#[test]
fn each_frame_gets_its_picture_when_the_exposure_leaves_time_for_it() {
    let (renders, outlived) = previews_per_stack("preview-inline", 600_000);
    assert!(renders >= 6 && outlived == 0, "{outlived} of {renders} renders ran past their frame");
}

/// The app's start names no exposure: stock's `exp_ms.stack_l` decides, and a request that names one still wins.
#[test]
fn a_stack_that_names_no_exposure_takes_the_apps_setting() {
    for (params, want) in [(json!({}), 20_000u64), (json!({"exposure_ms": 30}), 30)] {
        let asked: Arc<Mutex<Vec<u64>>> = Arc::default();
        let a = asked.clone();
        let inner = camera();
        let opener: Opener = Box::new(move |us, gain| {
            a.lock().unwrap().push(us);
            inner(us, gain)
        });
        let svc = StackService::new(album("app-exposure"), opener, solved()).with_stack_exposure(|| Some(20_000));
        assert_eq!(svc.call("prepare_stack", &params, 1)["result"]["exposure_ms"], want);
        assert_eq!(svc.call("iscope_start_stack", &params, 2)["code"], 0);
        assert_eq!(asked.lock().unwrap().as_slice(), [want * 1000]);
        svc.call("iscope_stop_stack", &json!({}), 3);
    }
}

#[test]
fn frames_exposed_while_the_mount_moves_are_neither_stacked_nor_dropped() {
    // seen on the sky: a dither step trailed the frame in the camera, and it was stacked
    let dir = album("moving");
    let svc = StackService::new(dir.clone(), camera(), solved());
    svc.call("iscope_start_stack", &json!({"target_name": "M", "exposure_ms": 10}), 1);
    wait_for(&svc, 2);
    assert_eq!(svc.call("mount_moving", &json!({"moving": true}), 2)["code"], 0);
    // the frame being processed when the call came is let through
    std::thread::sleep(Duration::from_secs(2));
    let state = || svc.call("get_stack_state", &json!({}), 3)["result"].clone();
    let held = state()["stacked_frame"].as_u64().unwrap();
    assert_eq!((state()["sky"]["moves"].as_u64(), state()["sky"]["moving"].as_bool()), (Some(1), Some(true)), "told to whoever follows the drift");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!((state()["stacked_frame"].as_u64(), state()["dropped_frame"].as_u64()), (Some(held), Some(0)));
    assert_eq!(svc.call("mount_moving", &json!({"moving": false}), 4)["code"], 0);
    wait_for(&svc, held + 2);
    assert_eq!((state()["sky"]["moves"].as_u64(), state()["sky"]["moving"].as_bool()), (Some(1), Some(false)));
    svc.call("iscope_stop_stack", &json!({}), 5);
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn a_shutdown_waits_for_the_save_of_a_stack_whose_camera_died() {
    // seen on the unit: camerad was killed, systemd stopped stackd with it, and the stack had its .fit but no .jpg or _thn.jpg
    let dir = album("died");
    let opener: Opener = Box::new(|_, _| {
        let mut inner = camera()(1, 1)?;
        let mut n = 0;
        let source: Source = Box::new(move || {
            n += 1;
            if n > 2 {
                return Err(freestar_camera::error::CaptureError::BadExposure);
            }
            inner()
        });
        Ok(source)
    });
    let svc = StackService::new(dir.clone(), opener, solved());
    svc.call("iscope_start_stack", &json!({"target_name": "D", "exposure_ms": 10}), 1);
    let t = Instant::now();
    while svc.call("get_stack_state", &json!({}), 2)["result"]["state"] != "fail" {
        assert!(t.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(20));
    }
    svc.shutdown();
    let files = names(&dir.join("MyWorks/D"));
    assert!(files.iter().any(|f| f.ends_with("_thn.jpg")), "{files:?}");
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn an_auto_focus_on_a_camera_that_gives_nothing_fails_at_the_first_frame() {
    // review D84: the frames thrown away after a move had their errors ignored, and each could wait 20 s on a stalled camera
    use std::sync::atomic::AtomicUsize;
    let reads = Arc::new(AtomicUsize::new(0));
    let n = reads.clone();
    let open: Opener = Box::new(move |_, _| {
        let n = n.clone();
        let source: Source = Box::new(move || {
            n.fetch_add(1, Ordering::SeqCst);
            Err(freestar_camera::error::CaptureError::CaptureFailed)
        });
        Ok(source)
    });
    let at = Arc::new(AtomicI64::new(1500));
    let moves: Arc<Mutex<Vec<i64>>> = Arc::default();
    let svc = StackService::new(album("af-stalled"), open, solved()).with_focuser(move || Ok(Box::new(Rig { at: at.clone(), moves: moves.clone(), delay: Duration::ZERO }) as Box<dyn Focuser + Send>));
    assert_eq!(svc.call("start_auto_focuse", &json!({}), 1)["code"], 0);
    assert_eq!(wait_event(&svc, "AutoFocus", "fail")["error"], "camera");
    assert_eq!(reads.load(Ordering::SeqCst), 1);
}

#[test]
fn a_dark_run_that_sees_light_fails_and_writes_no_master() {
    let dir = album("leak");
    let open: Opener = Box::new(|_, _| {
        let source: Source = Box::new(|| {
            let (w, h) = (SENSOR_WIDTH, SENSOR_HEIGHT);
            // light through the color filters: one diagonal of the pattern reads higher than the other
            let data: Vec<u16> = (0..w * h).map(|i| if (i % w + i / w) % 2 == 0 { 2100 } else { 1500 }).collect();
            Ok(RawFrame { width: w, height: h, data: data.into() })
        });
        Ok(source)
    });
    let svc = StackService::new(dir.clone(), open, solved());
    assert_eq!(svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 3}), 1)["code"], 0);
    assert_eq!(wait_event(&svc, "DarkLibrary", "fail")["error"], "light_in_dark");
    assert!(!dir.join("darklibrary").exists(), "nothing to pick later");
    std::fs::remove_dir_all(&dir).ok();
}

/// A camera that sees an even light: every pixel reads a pedestal of 500 and `per_us` for each microsecond of exposure, up to full scale.
fn lit_camera(per_us: f64) -> Opener {
    Box::new(move |exposure_us, _| {
        let v = (500.0 + per_us * exposure_us as f64).min(65535.0) as u16;
        let source: Source = Box::new(move || {
            std::thread::sleep(Duration::from_millis(20));
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![v; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
        });
        Ok(source)
    })
}

#[test]
fn a_bias_run_writes_the_master_and_get_calib_frame_reports_it() {
    let dir = album("bias");
    let svc = StackService::new(dir.clone(), camera(), solved());
    let none = svc.call("get_calib_frame", &json!(null), 1)["result"].clone();
    assert_eq!(none["simulate"], false);
    for kind in ["dark", "bias", "flat"] {
        assert_eq!((none[kind]["frame_name"].clone(), none[kind]["frame_size"].clone()), (json!(""), json!([0, 0])), "{kind}");
    }
    assert_eq!((none["bias"]["enable"].clone(), none["flat"]["enable"].clone()), (json!(false), json!(false)), "nothing to enable yet");
    assert_eq!(none["dark"]["enable"], false, "as stock answers with no dark in use (seen on the unit, 2026-12-24)");
    let r = svc.call("start_create_calib_frame", &json!({"type": "bias", "customer_library": true}), 2);
    assert_eq!(r["code"], 0, "{r}");
    let first = &r["events"][0];
    assert_eq!((first["Event"].clone(), first["state"].clone(), first["type"].clone(), first["exp_us"].clone()), (json!("CreateCalibFrame"), json!("working"), json!("bias"), json!(1000)));
    // a second run is stock's 268; another job that wants the camera is refused as for a dark run
    assert_eq!(svc.call("start_create_calib_frame", &json!({"type": "bias"}), 3)["code"], 268);
    assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "X"}), 4)["code"], 203);
    let done = wait_event(&svc, "CreateCalibFrame", "complete");
    assert_eq!((done["type"].clone(), done["exp_us"].clone()), (json!("bias"), json!(1000)));
    let adu = done["adu"].as_u64().unwrap();
    assert!((480..512).contains(&adu), "the master's mean: {adu}");
    assert!(dir.join("calibration/bias.fit").exists());
    let all = svc.call("get_calib_frame", &json!(null), 5)["result"].clone();
    assert_eq!(all["bias"], json!({"frame_name": "calibration/bias.fit", "enable": true, "frame_size": [1080, 1920]}));
    // one type by a selector, a string or the first of an array: its members directly in the result
    for selector in [json!("bias"), json!(["bias"])] {
        assert_eq!(svc.call("get_calib_frame", &selector, 6)["result"], json!({"simulate": false, "frame_name": "calibration/bias.fit", "enable": true, "frame_size": [1080, 1920]}));
    }
    assert_eq!(svc.call("get_calib_frame", &json!([]), 7)["result"]["bias"]["enable"], true, "an empty array selects all");
    let r = svc.call("get_calib_frame", &json!({"type": "bias"}), 8);
    assert_eq!((r["code"].clone(), r["error"].clone()), (json!(105), json!("expected string param")), "there is no object form");
    let r = svc.call("get_calib_frame", &json!("light"), 9);
    assert_eq!((r["code"].clone(), r["error"].clone()), (json!(209), json!("invalid value")));
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn an_automatic_flat_finds_its_exposure_and_is_named_by_the_filter() {
    let dir = album("flat-auto");
    // 10 ms would read far past full scale; an eighth of it reads 25500, inside the window
    let svc = StackService::new(dir.clone(), lit_camera(20.0), solved()).with_lp_filter(|| true);
    let r = svc.call("start_create_calib_frame", &json!({"customer_library": true}), 1);
    assert_eq!(r["code"], 0, "{r}");
    assert!(r["events"][0].get("type").is_none() && r["events"][0].get("exp_us").is_none(), "the automatic kind carries no custom members: {}", r["events"][0]);
    let done = wait_event(&svc, "CreateCalibFrame", "complete");
    assert!(done.get("adu").is_none(), "{done}");
    let flat = std::fs::read(dir.join("calibration/flat_LP.fit")).unwrap();
    let head = String::from_utf8_lossy(&flat[..2880]).to_string();
    assert!(head.contains("EXPTIME =              0.00125"), "the exposure that was found: {head}");
    assert!(!dir.join("calibration/flat_IR.fit").exists());
    assert_eq!(svc.call("get_calib_frame", &json!("flat"), 2)["result"]["frame_name"], "calibration/flat_LP.fit");
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn an_automatic_flat_with_too_little_light_fails_with_out_of_limit() {
    let dir = album("flat-dim");
    let svc = StackService::new(dir.clone(), lit_camera(0.0001), solved());
    assert_eq!(svc.call("start_create_calib_frame", &json!({}), 1)["code"], 0);
    let fail = wait_event(&svc, "CreateCalibFrame", "fail");
    assert_eq!((fail["code"].clone(), fail["error"].clone()), (json!(204), json!("out of limit")));
    assert!(!dir.join("calibration").join("flat_IR.fit").exists());
    // the camera is free again
    assert_eq!(svc.call("get_job_state", &json!({}), 2)["result"]["working"], false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_custom_flat_outside_its_window_fails_and_bad_requests_are_refused() {
    let dir = album("flat-window");
    let svc = StackService::new(dir.clone(), lit_camera(20.0), solved());
    let code = |params: serde_json::Value| svc.call("start_create_calib_frame", &params, 1)["code"].clone();
    assert_eq!(code(json!({"type": "flat", "adu_min": 5, "adu_max": 70000})), 204, "a window past 60000");
    assert_eq!(code(json!({"type": "flat", "adu_min": 30000, "adu_max": 20000})), 204, "a window upside down");
    assert_eq!(code(json!({"wide_cam": true})), 210, "no wide camera");
    assert_eq!(code(json!({"customer_library": "yes"})), 106);
    assert_eq!(svc.call("start_create_calib_frame", &json!({"customer_library": "yes"}), 1)["error"], "expected bool param");
    assert_eq!(svc.call("get_job_state", &json!({}), 2)["result"]["working"], false, "a refused request starts nothing");
    // 100 us reads 2500: under the window, and a given exposure is not changed
    assert_eq!(code(json!({"type": "flat", "exp_us": 100, "adu_min": 10000, "adu_max": 40000})), 0);
    let fail = wait_event(&svc, "CreateCalibFrame", "fail");
    assert_eq!((fail["code"].clone(), fail["error"].clone(), fail["adu"].clone(), fail["type"].clone(), fail["exp_us"].clone()), (json!(204), json!("out of limit"), json!(2500), json!("flat_IR"), json!(100)));
    assert!(!dir.join("calibration/flat_IR.fit").exists());
    // inside a window of its own it is made
    assert_eq!(code(json!({"type": "flat", "exp_us": 100, "adu_min": 2000, "adu_max": 3000})), 0);
    let done = wait_event(&svc, "CreateCalibFrame", "complete");
    assert_eq!(done["adu"], 2500);
    assert!(dir.join("calibration/flat_IR.fit").exists());
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn stop_func_cancels_a_calibration_run_and_no_other() {
    let dir = album("calib-stop");
    let svc = StackService::new(dir.clone(), camera(), solved());
    assert_eq!(svc.call("start_create_calib_frame", &json!({"type": "bias"}), 1)["code"], 0);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(svc.call("stop_func", &json!({"name": "ViewPlan"}), 2)["code"], 103, "only its own stop");
    assert_eq!(svc.call("stop_func", &json!({"name": "CreateCalibFrame"}), 3)["code"], 0);
    let cancel = wait_event(&svc, "CreateCalibFrame", "cancel");
    assert!(cancel.get("code").is_none(), "a cancel carries no code: {cancel}");
    assert!(!dir.join("calibration/bias.fit").exists(), "a stopped run writes no master");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stack_uses_the_flat_until_it_is_switched_off_or_removed() {
    let dir = album("flat-use");
    let svc = StackService::new(dir.clone(), lit_camera(2.0), solved());
    let flat_of = |svc: &StackService, id: u64| {
        assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "X", "exposure_ms": 10}), id)["code"], 0);
        let state = svc.call("get_stack_state", &json!({}), id)["result"].clone();
        svc.call("iscope_stop_stack", &json!({}), id);
        state["flat"].clone()
    };
    assert!(flat_of(&svc, 1).is_null(), "no flat yet");
    let r = svc.call("set_calib_frame", &json!({"type": "flat", "name": "flat_IR.fit", "enable": true}), 2);
    assert_eq!(r["code"], 207, "there is no flat to enable: {r}");
    assert_eq!(svc.call("start_create_calib_frame", &json!({}), 3)["code"], 0);
    wait_event(&svc, "CreateCalibFrame", "complete");
    assert!(flat_of(&svc, 31).is_null(), "with no bias and no dark the pedestal cannot be taken off");
    let bias = freestar_imaging::calibrate::Mosaic { width: 1080, height: 1920, data: vec![100; 1080 * 1920] };
    freestar_imaging::calib::write(&dir, freestar_imaging::calib::Kind::Bias, &bias, 9, 0.001, 80).unwrap();
    assert_eq!(flat_of(&svc, 4), "flat_IR.fit", "a flat that exists is used");
    // switched off, in the object form and the array form
    assert_eq!(svc.call("set_calib_frame", &json!({"type": "flat", "name": "", "enable": false}), 5)["code"], 0);
    assert!(flat_of(&svc, 6).is_null());
    assert_eq!(svc.call("get_calib_frame", &json!("flat"), 7)["result"]["enable"], false);
    assert_eq!(svc.call("set_calib_frame", &json!(["flat", "flat_IR.fit", 1]), 8)["code"], 0);
    assert_eq!(flat_of(&svc, 9), "flat_IR.fit");
    // the refusals of the spec
    let code = |params: serde_json::Value| svc.call("set_calib_frame", &params, 10)["code"].clone();
    assert_eq!(code(json!({"type": 5, "name": "x", "enable": true})), 105);
    assert_eq!(code(json!({"type": "flat", "name": 5, "enable": true})), 105);
    assert_eq!(code(json!({"type": "flat", "name": "x", "enable": "no"})), 106);
    assert_eq!(code(json!({"type": "light", "name": "x", "enable": true})), 209);
    assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "X", "exposure_ms": 10}), 11)["code"], 0);
    assert_eq!(code(json!({"type": "flat", "name": "x", "enable": false})), 259, "not under a working stack");
    assert_eq!(svc.call("restore_factory_calib_frame", &json!(null), 12)["code"], 524, "nor is the library removed under one");
    svc.call("iscope_stop_stack", &json!({}), 13);
    // there are no factory frames: a restore removes ours and says no flat is left
    assert_eq!(svc.call("restore_factory_calib_frame", &json!(null), 14)["result"], json!({"value": 1}));
    assert!(!dir.join("calibration/flat_IR.fit").exists());
    assert!(flat_of(&svc, 15).is_null());
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

#[test]
fn a_dark_switched_off_is_not_used_and_is_not_asked_for() {
    let dir = album("dark-off");
    let svc = StackService::new(dir.clone(), camera(), solved());
    assert_eq!(svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 2}), 1)["code"], 0);
    wait_event(&svc, "DarkLibrary", "complete");
    assert_eq!(svc.call("set_calib_frame", &json!({"type": "dark", "name": "", "enable": false}), 2)["code"], 0);
    svc.call("iscope_start_stack", &json!({"target_name": "X", "exposure_ms": 10}), 3);
    assert!(svc.call("get_stack_state", &json!({}), 4)["result"]["dark"].is_null());
    svc.call("iscope_stop_stack", &json!({}), 5);
    // the front makes a dark before a stack that has none: with darks off it is told there is nothing to make
    assert_eq!(svc.call("prepare_stack", &json!({"exposure_ms": 20}), 6)["result"]["dark"], true);
    assert_eq!(svc.call("get_calib_frame", &json!("dark"), 7)["result"]["enable"], false);
    svc.shutdown();
    let _ = std::fs::remove_dir_all(&dir); // pictures may still be landing
}

/// A camera looking at a lit panel: the green sites read higher than the red and blue ones, all well inside a bias run's window.
fn panel_camera() -> Opener {
    Box::new(|_, _| {
        let source: Source = Box::new(|| {
            std::thread::sleep(Duration::from_millis(20));
            let data = (0..SENSOR_WIDTH * SENSOR_HEIGHT).map(|i| if (i % SENSOR_WIDTH + i / SENSOR_WIDTH) % 2 == 1 { 1630 } else { 1200 }).collect::<Vec<u16>>().into();
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data })
        });
        Ok(source)
    })
}

#[test]
fn a_bias_run_under_a_lit_panel_is_refused_and_writes_no_master() {
    // review of PR 12: a lit panel at 1 ms (about 1630) is inside the bias window and was saved as the bias master
    let dir = album("bias-lit");
    let svc = StackService::new(dir.clone(), panel_camera(), solved());
    assert_eq!(svc.call("start_create_calib_frame", &json!({"type": "bias"}), 1)["code"], 0);
    let fail = wait_event(&svc, "CreateCalibFrame", "fail");
    assert_eq!(fail["code"], 204, "{fail}");
    assert!(!dir.join("calibration/bias.fit").exists(), "a lit scene is no bias");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_calibration_stop_leaves_a_dark_run_alone() {
    // review of PR 12: a late or stray stop of a calibration run cancelled whatever other job was running
    let dir = album("calib-stop-dark");
    let svc = StackService::new(dir.clone(), camera(), solved());
    assert_eq!(svc.call("start_create_dark", &json!({"exposure_ms": 10, "count": 5}), 1)["code"], 0);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(svc.call("stop_func", &json!({"name": "CreateCalibFrame"}), 2)["code"], 0);
    wait_event(&svc, "DarkLibrary", "complete");
    assert!(dir.join("darklibrary").exists(), "the dark run went on and wrote its master");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_resumed_stack_reads_the_calibration_again_and_a_new_master_is_switched_on() {
    // review of PR 12: a resumed stack kept the flat it began with after it was switched off, and a flat made after a disable stayed off
    let dir = album("flat-resume");
    let svc = StackService::new(dir.clone(), lit_camera(2.0), solved());
    let bias = freestar_imaging::calibrate::Mosaic { width: 1080, height: 1920, data: vec![100; 1080 * 1920] };
    freestar_imaging::calib::write(&dir, freestar_imaging::calib::Kind::Bias, &bias, 9, 0.001, 80).unwrap();
    assert_eq!(svc.call("set_calib_frame", &json!({"type": "flat", "name": "", "enable": false}), 1)["code"], 0);
    assert_eq!(svc.call("start_create_calib_frame", &json!({}), 2)["code"], 0);
    wait_event(&svc, "CreateCalibFrame", "complete");
    assert_eq!(svc.call("get_calib_frame", &json!("flat"), 3)["result"]["enable"], true, "a master just made is one to use");
    assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "X", "exposure_ms": 10}), 4)["code"], 0);
    wait_for(&svc, 1);
    assert_eq!(svc.call("get_stack_state", &json!({}), 5)["result"]["flat"], "flat_IR.fit");
    svc.call("iscope_stop_stack", &json!({}), 6);
    assert_eq!(svc.call("set_calib_frame", &json!({"type": "flat", "name": "", "enable": false}), 7)["code"], 0);
    assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "X", "exposure_ms": 10, "restart": false}), 8)["code"], 0);
    assert!(svc.call("get_stack_state", &json!({}), 9)["result"]["flat"].is_null(), "the flat was switched off between the stop and the resume");
    svc.call("iscope_stop_stack", &json!({}), 10);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_roll_is_turned_to_the_coordinates_of_date() {
    use freestar_imaging::epoch::roll_of_date;
    let (then, now) = (946_728_000.0, 946_728_000.0 + 27.0 * 365.25 * 86_400.0);
    assert!((roll_of_date(90.0, 24.0, 30.0, then) - 30.0).abs() < 1e-6, "J2000 itself turns nothing");
    // the pole has moved 0.15 degrees: square to it in RA the frame turns by that over cos(dec), along it not at all
    assert!(((roll_of_date(90.0, 24.0, 30.0, now) - 30.0).abs() - 0.165).abs() < 0.01);
    assert!((roll_of_date(0.0, 24.0, 30.0, now) - 30.0).abs() < 0.01);
}

#[test]
fn a_stack_past_its_end_time_stops_and_saves_itself() {
    // D90: nothing else stops the stack when the plan that started it is gone with the front
    let dir = album("until");
    let svc = StackService::new(dir.clone(), camera(), solved());
    let until = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64() + 1.5;
    let r = svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "Night", "exposure_ms": 10, "until": until}), 1);
    assert_eq!(r["code"], 0, "{r}");
    let t = Instant::now();
    // the event follows the file and its pictures
    let mut ended = None;
    while ended.is_none() {
        assert!(t.elapsed() < Duration::from_secs(30), "the stack never ended itself");
        std::thread::sleep(Duration::from_millis(50));
        let events = svc.call("poll_events", &json!({}), 2);
        ended = events["result"].as_array().unwrap().iter().find(|e| e["state"] == "cancel" && e["file_name"].is_string()).cloned();
    }
    let file = ended.unwrap()["file_name"].as_str().unwrap().to_owned();
    assert!(dir.join(&file).is_file(), "{file}");
    let again = svc.call("iscope_start_stack", &json!({"restart": true, "target_name": "Night", "exposure_ms": 10}), 3);
    assert_eq!(again["code"], 0, "the camera is free: {again}");
    svc.call("iscope_stop_stack", &json!({}), 4);
}

/// A dark with three hot pixels, or with `level` high, a lit scene.
fn hot_camera(level: u16) -> Opener {
    Box::new(move |_, _| {
        let source: Source = Box::new(move || {
            std::thread::sleep(Duration::from_millis(10));
            let mut data: Vec<u16> = (0..SENSOR_WIDTH * SENSOR_HEIGHT).map(|i| level + (i % 7) as u16).collect();
            for i in [1000, 500_000, 1_200_000] {
                data[i] = 40_000;
            }
            Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: data.into() })
        });
        Ok(source)
    })
}

#[test]
fn a_hot_pixel_run_maps_them_and_a_stack_without_a_dark_fills_them_in() {
    let dir = album("hpc");
    let brightest = std::sync::Arc::new(Mutex::new(0u16));
    let seen = brightest.clone();
    let solve: Solve = Box::new(move |f, _, _| {
        *seen.lock().unwrap() = f.pixels.iter().copied().max().unwrap_or(0);
        Err("not a sky")
    });
    let svc = StackService::new(dir.clone(), hot_camera(480), solve);
    let brightest_in_a_stack = |id: u64| {
        *brightest.lock().unwrap() = 0;
        assert_eq!(svc.call("iscope_start_stack", &json!({"target_name": "Hot", "exposure_ms": 10}), id)["code"], 0);
        let t = Instant::now();
        while *brightest.lock().unwrap() == 0 {
            assert!(t.elapsed() < Duration::from_secs(30), "no frame solved");
            std::thread::sleep(Duration::from_millis(20));
        }
        svc.call("iscope_stop_stack", &json!({}), id + 1);
        let max = *brightest.lock().unwrap();
        max
    };
    assert_eq!(brightest_in_a_stack(1), 40_000, "no map yet");
    let r = svc.call("start_create_hpc", &json!({}), 3);
    assert_eq!((r["code"].clone(), r["events"][0]["Event"].clone(), r["events"][0]["state"].clone()), (json!(0), json!("CreateHPC"), json!("working")), "{r}");
    assert_eq!(wait_event(&svc, "CreateHPC", "complete")["hpc_num"], 3);
    assert!(brightest_in_a_stack(4) < 600);
}

#[test]
fn a_hot_pixel_run_on_a_lit_sensor_writes_nothing() {
    let dir = album("hpc-lit");
    let svc = StackService::new(dir.clone(), hot_camera(30_000), solved());
    assert_eq!(svc.call("start_create_hpc", &json!({}), 1)["code"], 0);
    let failed = wait_event(&svc, "CreateHPC", "fail");
    assert_eq!((failed["code"].clone(), failed["error"].clone()), (json!(207), json!("light_in_dark")), "{failed}");
    assert!(!dir.join("calibration/hpc.bin").exists());
}

#[test]
fn a_stack_with_a_dark_fills_the_mapped_hot_pixels_whether_or_not_the_dark_holds_them() {
    // D97: a master made cool lacks most hot pixels, and one made warm has them; neither may leave a spot or a pit
    use freestar_imaging::calibrate::Mosaic;
    let hot = [1000usize, 500_000, 1_200_000];
    for warm in [false, true] {
        let dir = album(if warm { "hpc-warm-dark" } else { "hpc-cool-dark" });
        let (w, h) = (SENSOR_WIDTH as usize, SENSOR_HEIGHT as usize);
        let mut data = vec![480u16; w * h];
        if warm {
            hot.iter().for_each(|&i| data[i] = 37_520);
        }
        let turned = freestar_camera::frame::rotate_cw(&RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: data.into() });
        let dark = Mosaic { width: turned.width as usize, height: turned.height as usize, data: turned.data.into_vec() };
        freestar_imaging::darks::write_master(&dir, &dark, 9, 0.01, 80, 20.0, "20261228-000000").unwrap();
        freestar_imaging::hpc::write(&dir, &hot.map(|i| i as u32)).unwrap();
        let svc = StackService::new(dir.clone(), hot_camera(2480), solved());
        let r = svc.call("iscope_start_stack", &json!({"target_name": "Hot", "exposure_ms": 10, "register": "identity"}), 1);
        assert_eq!(r["code"], 0, "{r}");
        wait_for(&svc, 2);
        assert!(svc.call("get_stack_state", &json!({}), 2)["result"]["dark"].is_string(), "the dark is in use");
        let stop = svc.call("iscope_stop_stack", &json!({}), 3);
        let file = stop["events"].as_array().unwrap().last().unwrap()["file_name"].as_str().unwrap().to_owned();
        let (_, stack) = freestar_imaging::mosaic::read_stack(&std::fs::read(dir.join(&file)).unwrap()).unwrap();
        let all = || stack.planes.iter().flatten().copied().filter(|v| v.is_finite());
        let (min, max) = (all().fold(f32::MAX, f32::min), all().fold(f32::MIN, f32::max));
        assert!(max - min < 100.0, "warm {warm}: the frame is flat at about 2000, the stack holds {min} to {max}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
