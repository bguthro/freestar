// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use serde_json::json;

fn item(name: &str, start: i64, duration: i64, lp: bool) -> Value {
    json!({"alias_name": name, "ai_generated": true, "duration_min": duration, "target_id": 1, "skip": false, "wide_stack_total_sec": 0,
        "camera": {"exp_ms": {"stack_l": 10000}, "stack": {"capt_type": "stack"}}, "target_name": name, "start_min": start,
        "camera_mode": "tele", "target_ra_dec": [5.5, 10.25], "stack_total_sec": 0, "lp_filter": lp})
}

fn plan(items: Vec<Value>) -> Value {
    json!({"plan_name": "Plan a", "plan_target_af": false, "list": items, "viewplan_gohome": true, "update_time_seestar": "2026.12.16"})
}

#[test]
fn the_recorded_shape_parses_in_order() {
    let list = (0..13).map(|i| item(&format!("T{i}"), 1020 + 60 * i, 60, i % 2 == 1)).collect();
    let p = parse(&plan(list)).unwrap();
    assert_eq!((p.items.len(), p.go_home), (13, true));
    assert_eq!((p.items[0].name.as_str(), p.items[0].exposure_ms, p.items[0].lp, p.items[1].lp), ("T0", 10_000, false, true));
    assert_eq!(p.items[2].ra_dec, (5.5, 10.25));
}

#[test]
fn a_plan_that_cannot_run_is_refused_207() {
    assert_eq!(parse(&plan(vec![])).err(), Some(207));
    let mut no_target = item("a", 0, 60, false);
    no_target["target_ra_dec"] = json!("M 31");
    assert_eq!(parse(&plan(vec![no_target])).err(), Some(207));
    let mut no_exposure = item("a", 0, 60, false);
    no_exposure["camera"]["exp_ms"]["stack_l"] = json!(0);
    assert_eq!(parse(&plan(vec![no_exposure])).err(), Some(207));
    assert_eq!(parse(&plan(vec![item("a", 0, 0, false)])).err(), Some(207));
    assert_eq!(parse(&json!({"plan_name": "x"})).err(), Some(207));
}

fn win(start: i64, duration: i64, at: u64) -> Window {
    window(&parse(&plan(vec![item("a", start, duration, false)])).unwrap().items[0], at)
}

#[test]
fn a_window_waits_opens_and_passes() {
    assert_eq!(win(1200, 60, 19 * 3600 + 59 * 60 + 59), Window::Waiting(1));
    assert_eq!(win(1200, 60, 20 * 3600), Window::Open(3600));
    assert_eq!(win(1200, 60, 20 * 3600 + 59 * 60 + 59), Window::Open(1));
    assert_eq!(win(1200, 60, 21 * 3600), Window::Passed);
    // the recording: 17:00 had passed by 20:49
    assert_eq!(win(1020, 60, 20 * 3600 + 49 * 60), Window::Passed);
}

#[test]
fn a_window_past_midnight_is_open_after_it() {
    assert_eq!(win(1380, 120, 30 * 60), Window::Open(1800));
    // start values of 1440 and over mean the next day: 1500 is 01:00
    assert_eq!(win(1500, 60, 3600 + 600), Window::Open(3000));
    assert_eq!(win(1500, 60, 600), Window::Waiting(3000));
}
