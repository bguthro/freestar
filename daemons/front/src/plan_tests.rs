// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::events::Hub;
use crate::goto::tests::{far, rig, Rig, World};
use serde_json::json;
use std::sync::Mutex;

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
    assert_eq!(p.items[2].params["target_ra_dec"], json!([5.5, 10.25]));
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
    const DAY: u64 = 86_400;
    // seconds count from the midnight of the day the plan started, so the next day is 86400 and over
    assert_eq!(win(1380, 120, DAY + 30 * 60), Window::Open(1800));
    // start values of 1440 and over mean the next day: 1500 is 01:00 tomorrow, and reached at 22:00 tonight it is still ahead
    assert_eq!(win(1500, 60, DAY + 3600 + 600), Window::Open(3000));
    assert_eq!(win(1500, 60, DAY + 600), Window::Waiting(3000));
    assert_eq!(win(1500, 60, 22 * 3600), Window::Waiting(3 * 3600));
}

#[test]
fn the_unit_offset_from_utc_is_read_from_date() {
    assert_eq!(parse_offset("+0100"), Some(3600));
    assert_eq!(parse_offset("-0530"), Some(-19_800));
    assert_eq!(parse_offset("bad"), None);
}

// ---- the runner ----

fn unix_now() -> f64 {
    crate::goto::unix_now()
}

/// A made-up site where the Sun is well below the horizon now, and one where it is well above.
fn site(dark: bool) -> (f64, f64) {
    let now = unix_now();
    let altitude = |lon: i32| crate::sun::altitude(now, 0.0, f64::from(lon));
    let lon = (0..360).step_by(10).find(|&lon| if dark { altitude(lon) < -30.0 } else { altitude(lon) > 30.0 }).unwrap();
    (0.0, f64::from(lon))
}

struct PRig {
    r: Rig,
    clock: Arc<Mutex<u64>>,
    site: Arc<Mutex<Option<(f64, f64)>>>,
    stacked: Arc<Mutex<Vec<(String, bool, u64)>>>,
    /// The end time each stack was given.
    deadlines: Arc<Mutex<Vec<f64>>>,
    stack_starts: Arc<Mutex<bool>>,
    wheel_opened: Arc<Mutex<u32>>,
    /// The mosaic names the runner asked to be composed.
    composed: Arc<Mutex<Vec<String>>>,
    /// The time each of those composes was told to count tiles from.
    composed_since: Arc<Mutex<Vec<f64>>>,
    /// While true the compose does not finish.
    compose_hold: Arc<std::sync::atomic::AtomicBool>,
    /// What the runner did to an item, in order: `focus NAME`, `stack NAME`.
    order: Arc<Mutex<Vec<String>>>,
}

fn prig(world: World, name: &str, start: u64) -> PRig {
    PRig {
        r: rig(world, name),
        clock: Arc::new(Mutex::new(start)),
        site: Arc::new(Mutex::new(Some(site(true)))),
        stacked: Arc::default(),
        deadlines: Arc::default(),
        stack_starts: Arc::new(Mutex::new(true)),
        wheel_opened: Arc::default(),
        composed: Arc::default(),
        composed_since: Arc::default(),
        compose_hold: Arc::default(),
        order: Arc::default(),
    }
}

impl PRig {
    fn env(&self) -> Env {
        let (clock, site, stacked, ok, opened) = (self.clock.clone(), self.site.clone(), self.stacked.clone(), self.stack_starts.clone(), self.wheel_opened.clone());
        let (order_stack, order_focus) = (self.order.clone(), self.order.clone());
        let (composed, hold, since_of) = (self.composed.clone(), self.compose_hold.clone(), self.composed_since.clone());
        let deadlines = self.deadlines.clone();
        Env {
            view: self.r.view.clone(),
            stack: self.r.stack.clone(),
            mount: self.r.mount,
            clock: Arc::new(move || (*clock.lock().unwrap(), unix_now())),
            site: Arc::new(move || *site.lock().unwrap()),
            start_stack: Arc::new(move |i: &Item, until: f64| {
                deadlines.lock().unwrap().push(until);
                stacked.lock().unwrap().push((i.name.clone(), i.lp, i.exposure_ms));
                order_stack.lock().unwrap().push(format!("stack {}", i.name));
                *ok.lock().unwrap()
            }),
            focus: Arc::new(move |i: &Item| order_focus.lock().unwrap().push(format!("focus {}", i.name))),
            end_stack: Arc::new(move || *opened.lock().unwrap() += 1),
            compose: Arc::new(move |name: &str, since: f64| {
                since_of.lock().unwrap().push(since);
                while hold.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                composed.lock().unwrap().push(name.to_owned());
            }),
            pause: Duration::from_millis(10),
        }
    }

    fn start(&self, list: Vec<Value>, home: bool) -> Value {
        self.start_with(list, home, false)
    }

    fn start_with(&self, list: Vec<Value>, home: bool, target_af: bool) -> Value {
        let mut params = plan(list);
        params["viewplan_gohome"] = json!(home);
        params["plan_target_af"] = json!(target_af);
        let request = json!({"id": 5, "method": "set_view_plan", "params": params});
        let reply: Value = serde_json::from_str(&begin(&request, self.env(), &self.r.hub).unwrap()[0]).unwrap();
        // the runner takes over from a plan it replaces on its own thread
        let t = Instant::now();
        while reply["code"] == 0 && !self.r.hub.plan_running.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(2));
        }
        reply
    }

    fn set_clock(&self, secs: u64) {
        *self.clock.lock().unwrap() = secs;
    }

    fn ended(&self) {
        let t = Instant::now();
        while self.r.hub.plan_running.load(Ordering::SeqCst) {
            assert!(t.elapsed() < Duration::from_secs(30), "the plan never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(30));
    }

    fn until(&self, what: &str, f: impl Fn(&PRig) -> bool) {
        let t = Instant::now();
        while !f(self) {
            assert!(t.elapsed() < Duration::from_secs(30), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The plan's own events, as (event, state, code).
    fn events(&self) -> Vec<(String, String, i64)> {
        let lines = self.r.lines.0.lock().unwrap();
        lines
            .iter()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|e| e["Event"] == "ViewPlan" || e["Event"] == "Target")
            .map(|e| (e["Event"].as_str().unwrap().to_owned(), e["state"].as_str().unwrap().to_owned(), e["code"].as_i64().unwrap_or(0)))
            .collect()
    }
}

fn ev(e: &str, s: &str, c: i64) -> (String, String, i64) {
    (e.to_owned(), s.to_owned(), c)
}

/// An item whose window is open from 20:00 for an hour, aimed away from the Sun.
fn tonight(name: &str, lp: bool) -> Value {
    let (ra, dec) = far();
    let mut i = item(name, 1200, 60, lp);
    i["target_ra_dec"] = json!([ra, dec]);
    i
}

const EIGHT_PM: u64 = 20 * 3600;

#[test]
fn items_run_in_order_with_the_recorded_events() {
    let p = prig(World::solving(&[Some(0.0)]), "order", EIGHT_PM);
    let mut second = tonight("B", true);
    second["start_min"] = json!(1260);
    assert_eq!(p.start(vec![tonight("A", false), second], false)["code"], 0);
    p.until("the first stack", |p| p.stacked.lock().unwrap().len() == 1);
    // the first window closes as the second opens
    p.set_clock(EIGHT_PM + 3600);
    p.until("the second stack", |p| p.stacked.lock().unwrap().len() == 2);
    p.set_clock(EIGHT_PM + 7200);
    p.ended();
    assert_eq!(*p.stacked.lock().unwrap(), vec![("A".into(), false, 10_000), ("B".into(), true, 10_000)]);
    assert_eq!(
        p.events(),
        [ev("ViewPlan", "working", 0), ev("Target", "working", 0), ev("Target", "complete", 0), ev("Target", "working", 0), ev("Target", "complete", 0), ev("ViewPlan", "complete", 0)]
    );
    assert_eq!(p.r.world.count("iscope_stop_stack"), 2);
    assert_eq!(p.r.world.count("scope_park"), 0, "no park unless the plan asks");
}

#[test]
fn a_skipped_item_is_not_run() {
    let p = prig(World::solving(&[Some(0.0)]), "skip", EIGHT_PM);
    let mut skipped = tonight("S", false);
    skipped["skip"] = json!(true);
    p.start(vec![skipped, tonight("A", false)], false);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    p.set_clock(EIGHT_PM + 3600);
    p.ended();
    assert_eq!(p.stacked.lock().unwrap().iter().map(|s| s.0.clone()).collect::<Vec<_>>(), ["A"]);
}

#[test]
fn a_passed_window_fails_513_and_the_next_runs() {
    let p = prig(World::solving(&[Some(0.0)]), "passed", EIGHT_PM + 1800);
    let mut old = tonight("Old", false);
    old["start_min"] = json!(1020);
    p.start(vec![old, tonight("A", false)], false);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    p.set_clock(EIGHT_PM + 3600);
    p.ended();
    assert_eq!(&p.events()[..4], [ev("ViewPlan", "working", 0), ev("Target", "working", 0), ev("Target", "fail", 513), ev("Target", "working", 0)]);
}

#[test]
fn a_future_window_waits_then_runs() {
    let p = prig(World::solving(&[Some(0.0)]), "future", EIGHT_PM - 600);
    p.start(vec![tonight("A", false)], false);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!((p.events(), p.r.world.count("scope_goto")), (vec![ev("ViewPlan", "working", 0)], 0));
    p.set_clock(EIGHT_PM);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    p.set_clock(EIGHT_PM + 3600);
    p.ended();
}

#[test]
fn a_refused_goto_fails_the_target_and_the_plan_goes_on() {
    let p = prig(World::solving(&[Some(0.0)]), "sun", EIGHT_PM);
    let mut sun = tonight("Sun", false);
    let (ra, dec) = crate::sun::position(unix_now());
    sun["target_ra_dec"] = json!([ra / 15.0, dec]);
    p.start(vec![sun, tonight("A", false)], false);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    p.set_clock(EIGHT_PM + 3600);
    p.ended();
    assert_eq!(&p.events()[1..3], [ev("Target", "working", 0), ev("Target", "fail", 207)]);
    assert_eq!(p.stacked.lock().unwrap().len(), 1);
}

#[test]
fn daylight_fails_the_target_and_an_unreadable_site_counts_as_daylight() {
    for (name, site) in [("day", Some(site(false))), ("nosite", None)] {
        let p = prig(World::solving(&[Some(0.0)]), name, EIGHT_PM);
        *p.site.lock().unwrap() = site;
        p.start(vec![tonight("A", false)], false);
        p.until("the target to fail", |p| p.events().contains(&ev("Target", "fail", 207)));
        p.ended();
        assert!(p.stacked.lock().unwrap().is_empty(), "{name}: a stack was started in daylight");
    }
}

#[test]
fn a_stack_that_does_not_start_fails_the_target() {
    let p = prig(World::solving(&[Some(0.0)]), "nostack", EIGHT_PM);
    *p.stack_starts.lock().unwrap() = false;
    p.start(vec![tonight("A", false)], false);
    p.ended();
    assert_eq!(p.events().last(), Some(&ev("ViewPlan", "complete", 0)));
    assert!(p.events().contains(&ev("Target", "fail", 207)));
}

#[test]
fn the_wheel_is_opened_after_each_items_stack_not_left_at_the_filter() {
    let p = prig(World::solving(&[Some(0.0)]), "wheel", EIGHT_PM);
    p.start(vec![tonight("A", true)], false);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    assert_eq!(*p.wheel_opened.lock().unwrap(), 0, "opened while the item is still stacking");
    p.set_clock(EIGHT_PM + 3600);
    p.ended();
    assert_eq!(*p.wheel_opened.lock().unwrap(), 1);
}

#[test]
fn with_target_af_each_item_is_focused_after_its_goto_and_before_its_stack_and_without_it_never() {
    let p = prig(World::solving(&[Some(0.0), Some(0.0)]), "af", EIGHT_PM);
    let mut second = tonight("B", false);
    second["start_min"] = json!(1260);
    p.start_with(vec![tonight("A", false), second], false, true);
    p.until("the first stack", |p| p.order.lock().unwrap().len() >= 2);
    assert_eq!(*p.order.lock().unwrap(), vec!["focus A", "stack A"], "focused after the goto, before the stack");
    p.set_clock(EIGHT_PM + 3600);
    p.until("the second stack", |p| p.order.lock().unwrap().len() >= 4);
    p.set_clock(EIGHT_PM + 7200);
    p.ended();
    assert_eq!(*p.order.lock().unwrap(), vec!["focus A", "stack A", "focus B", "stack B"]);
    let q = prig(World::solving(&[Some(0.0)]), "no-af", EIGHT_PM);
    q.start(vec![tonight("A", false)], false);
    q.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    assert_eq!(*q.order.lock().unwrap(), vec!["stack A"]);
}

#[test]
fn the_arm_is_parked_at_the_end_only_when_asked() {
    let p = prig(World::solving(&[Some(0.0)]), "home", EIGHT_PM);
    p.start(vec![tonight("A", false)], true);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    assert_eq!(p.r.world.count("scope_park"), 0, "parked before the end");
    p.set_clock(EIGHT_PM + 3600);
    p.ended();
    assert_eq!(p.r.world.count("scope_park"), 1);
}

#[test]
fn a_plan_item_is_the_current_target_until_the_arm_is_parked() {
    let p = prig(World::solving(&[Some(0.0)]), "title", EIGHT_PM);
    p.r.hub.remember_target(&json!({"method": "iscope_start_view", "params": {"target_name": "M 42", "target_ra_dec": [5.5, -5.4]}}));
    let a = tonight("A", false);
    let ra_dec = a["target_ra_dec"].clone();
    p.start(vec![a], true);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    assert_eq!((p.r.hub.target_name().as_deref(), p.r.hub.target_ra_dec()), (Some("A"), ra_dec));
    p.set_clock(EIGHT_PM + 3600);
    p.ended();
    assert_eq!(p.r.hub.target_name(), None);
}

#[test]
fn a_bad_plan_is_refused_207_and_starts_nothing() {
    let p = prig(World::solving(&[Some(0.0)]), "bad", EIGHT_PM);
    assert_eq!(p.start(vec![], false)["code"], 207);
    assert!(!p.r.hub.plan_running.load(Ordering::SeqCst));
    assert!(p.events().is_empty());
}

#[test]
fn a_request_that_is_not_a_plan_start_is_left_alone() {
    let p = prig(World::solving(&[Some(0.0)]), "other", EIGHT_PM);
    assert!(begin(&json!({"id": 1, "method": "iscope_start_view", "params": {}}), p.env(), &p.r.hub).is_none());
}

#[test]
fn a_cancel_while_waiting_ends_with_the_cancel_event_and_no_park() {
    let p = prig(World::solving(&[Some(0.0)]), "cancel-wait", EIGHT_PM - 600);
    p.start(vec![tonight("A", false)], true);
    std::thread::sleep(Duration::from_millis(100));
    p.r.hub.plan_cancels.fetch_add(1, Ordering::SeqCst);
    p.ended();
    assert_eq!(p.events(), [ev("ViewPlan", "working", 0), ev("ViewPlan", "cancel", 0)]);
    assert_eq!((p.r.world.count("scope_park"), p.r.world.count("scope_goto")), (0, 0));
}

#[test]
fn a_cancel_mid_stack_stops_the_stack_and_does_not_park() {
    let p = prig(World::solving(&[Some(0.0)]), "cancel-stack", EIGHT_PM);
    p.start(vec![tonight("A", false)], true);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    p.r.hub.plan_cancels.fetch_add(1, Ordering::SeqCst);
    p.ended();
    assert_eq!(p.r.world.count("iscope_stop_stack"), 1);
    assert_eq!(*p.wheel_opened.lock().unwrap(), 1, "a canceled stack leaves the wheel open too");
    assert_eq!(&p.events()[2..], [ev("Target", "cancel", 0), ev("ViewPlan", "cancel", 0)]);
    assert_eq!(p.r.world.count("scope_park"), 0);
}

#[test]
fn a_cancel_mid_goto_aborts_the_slew_and_ends_the_plan() {
    let world = World::solving(&[Some(0.0)]);
    world.hangs.store(true, Ordering::SeqCst);
    let p = prig(world, "cancel-goto", EIGHT_PM);
    p.start(vec![tonight("A", false)], true);
    p.r.until_slewing();
    p.r.hub.plan_cancels.fetch_add(1, Ordering::SeqCst);
    p.ended();
    assert_eq!(p.r.world.count("scope_abort_slew"), 1);
    assert_eq!(&p.events()[2..], [ev("Target", "cancel", 0), ev("ViewPlan", "cancel", 0)]);
    assert!(p.stacked.lock().unwrap().is_empty());
}

#[test]
fn a_second_plan_replaces_the_first() {
    let p = prig(World::solving(&[Some(0.0)]), "replace", EIGHT_PM);
    p.start(vec![tonight("A", false)], true);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    assert_eq!(p.start(vec![tonight("B", false)], false)["code"], 0);
    p.until("B stacked", |p| p.stacked.lock().unwrap().iter().any(|s| s.0 == "B"));
    p.set_clock(EIGHT_PM + 3600);
    p.ended();
    let e = p.events();
    // the old plan ends before the new one begins, and the old one never parks
    let (cancel, second) = (e.iter().position(|x| *x == ev("ViewPlan", "cancel", 0)).unwrap(), e.iter().rposition(|x| *x == ev("ViewPlan", "working", 0)).unwrap());
    assert!(cancel < second, "{e:?}");
    assert_eq!(p.r.world.count("scope_park"), 0);
}

#[test]
fn stop_func_ends_a_running_plan_with_the_recorded_cancel_events() {
    let p = prig(World::solving(&[Some(0.0)]), "stop-func", EIGHT_PM);
    p.start(vec![tonight("A", false)], true);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    let reply = stop(&json!({"id": 9, "method": "stop_func", "params": {"name": "ViewPlan"}}), &p.r.hub).unwrap();
    assert!(reply[0].contains("\"code\":0"), "{reply:?}");
    p.ended();
    assert_eq!(&p.events()[2..], [ev("Target", "cancel", 0), ev("ViewPlan", "cancel", 0)]);
}

#[test]
fn clear_view_plan_ends_it_too_and_another_stop_func_is_not_ours() {
    let p = prig(World::solving(&[Some(0.0)]), "clear", EIGHT_PM - 600);
    p.start(vec![tonight("A", false)], false);
    assert!(stop(&json!({"id": 1, "method": "stop_func", "params": {"name": "Exposure"}}), &p.r.hub).is_none());
    assert!(p.r.hub.plan_running.load(Ordering::SeqCst));
    assert!(stop(&json!({"id": 2, "method": "clear_view_plan"}), &p.r.hub).is_some());
    p.ended();
    assert_eq!(p.events().last(), Some(&ev("ViewPlan", "cancel", 0)));
}

#[test]
fn a_park_or_a_stop_of_the_view_from_the_app_ends_a_running_plan() {
    for (i, line) in [r#"{"id":1,"method":"scope_park"}"#, r#"{"id":1,"method":"iscope_stop_view"}"#, r#"[{"id":1,"method":"get_device_state"},{"id":2,"method":"iscope_stop_stack"}]"#].iter().enumerate() {
        let p = prig(World::solving(&[Some(0.0)]), &format!("interrupt{i}"), EIGHT_PM - 600);
        p.start(vec![tonight("A", false)], true);
        interrupted(&p.r.hub, r#"{"id":1,"method":"get_device_state"}"#);
        std::thread::sleep(Duration::from_millis(50));
        assert!(p.r.hub.plan_running.load(Ordering::SeqCst), "an ordinary request ended the plan");
        interrupted(&p.r.hub, line);
        p.ended();
        assert_eq!(p.events().last(), Some(&ev("ViewPlan", "cancel", 0)), "{line}");
    }
}

#[test]
fn the_app_cannot_take_the_camera_from_a_running_plan() {
    let p = prig(World::solving(&[Some(0.0)]), "busy", EIGHT_PM - 600);
    p.start(vec![tonight("A", false)], false);
    let ask = vec![(p.r.stack.clone(), json!({"id": 3, "method": "iscope_start_stack"}))];
    let prelude = vec![(p.r.view.clone(), json!({"id": 0, "method": "iscope_stop_view"}))];
    let refused = crate::goto::busy(&p.r.hub, &ask, &prelude).unwrap();
    assert!(refused[0].contains("203"), "{refused:?}");
    assert!(crate::goto::busy(&p.r.hub, &ask, &[]).is_none(), "a request that takes no camera is let through");
    stop(&json!({"id": 4, "method": "clear_view_plan"}), &p.r.hub);
    p.ended();
}

#[test]
fn a_plan_stops_stacking_when_the_sun_comes_up() {
    let p = prig(World::solving(&[Some(0.0)]), "dawn", EIGHT_PM);
    p.start(vec![tonight("A", false)], true);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    // the window is still open; the Sun is not
    *p.site.lock().unwrap() = Some(site(false));
    p.ended();
    assert_eq!(p.r.world.count("iscope_stop_stack"), 1);
    assert_eq!(&p.events()[2..], [ev("Target", "complete", 0), ev("ViewPlan", "complete", 0)]);
}

/// Tells the hub to stop the plan at the moment the plan says it is complete.
struct StopOnComplete(Arc<Hub>);
impl crate::events::Listener for StopOnComplete {
    fn deliver(&self, line: &str) -> bool {
        if line.contains("\"ViewPlan\"") && line.contains("\"complete\"") {
            self.0.plan_cancels.fetch_add(1, Ordering::SeqCst);
        }
        true
    }
}

#[test]
fn a_late_stop_does_not_park() {
    // told to stop after the last check and before the park: the arm stays where it is
    let p = prig(World::solving(&[Some(0.0)]), "late", EIGHT_PM + 7200);
    let stopper = Arc::new(StopOnComplete(p.r.hub.clone()));
    let weak: std::sync::Weak<StopOnComplete> = Arc::downgrade(&stopper);
    p.r.hub.add(weak);
    let mut old = tonight("Old", false);
    old["start_min"] = json!(1020);
    p.start(vec![old], true);
    p.ended();
    assert!(p.events().contains(&ev("ViewPlan", "complete", 0)));
    assert_eq!(p.r.world.count("scope_park"), 0);
}

#[test]
fn the_opening_steps_of_a_stack_give_up_when_the_plan_is_stopped_or_they_run_too_long() {
    let hub = Arc::new(Hub::default());
    // stopped: the sequence is told to give up through the stop counter it watches, so it cannot start a stack later
    hub.initializing.store(true, Ordering::SeqCst);
    let cancels = hub.plan_cancels.load(Ordering::SeqCst);
    hub.plan_cancels.fetch_add(1, Ordering::SeqCst);
    let before = hub.stops();
    assert!(!wait_for_start(&hub, cancels, Duration::from_secs(5), Duration::from_millis(5), &|| true));
    assert_eq!(hub.stops(), before + 1);
    // too long
    let before = hub.stops();
    let cancels = hub.plan_cancels.load(Ordering::SeqCst);
    assert!(!wait_for_start(&hub, cancels, Duration::from_millis(30), Duration::from_millis(5), &|| true));
    assert_eq!(hub.stops(), before + 1);
    // done in time: nothing is stopped
    hub.initializing.store(false, Ordering::SeqCst);
    let before = hub.stops();
    assert!(wait_for_start(&hub, cancels, Duration::from_secs(1), Duration::from_millis(5), &|| true));
    assert_eq!(hub.stops(), before);
}

#[test]
fn a_replacement_does_not_hold_up_the_app_and_a_stop_during_it_wins() {
    let world = World::solving(&[Some(0.0)]);
    world.hangs.store(true, Ordering::SeqCst);
    let p = prig(world, "replace-slow", EIGHT_PM);
    p.start(vec![tonight("A", false)], false);
    p.r.until_slewing();
    // the old plan is mid-slew and takes a while to end: the app is still answered at once
    let t = Instant::now();
    assert_eq!(p.start(vec![tonight("B", false)], false)["code"], 0);
    assert!(t.elapsed() < Duration::from_secs(3), "the replacement waited for the old plan");
    // a stop that arrives before the new plan has begun ends it before it starts
    stop(&json!({"id": 3, "method": "clear_view_plan"}), &p.r.hub);
    p.ended();
    std::thread::sleep(Duration::from_millis(200));
    assert!(p.stacked.lock().unwrap().is_empty(), "a stopped replacement ran");
}

#[test]
fn the_app_cannot_start_a_view_with_a_target_while_a_plan_runs() {
    let p = prig(World::solving(&[Some(0.0)]), "busy-view", EIGHT_PM - 600);
    p.start(vec![tonight("A", false)], false);
    let go = vec![(p.r.view.clone(), json!({"id": 3, "method": "iscope_start_view", "params": {"target_ra_dec": [5.0, 10.0]}}))];
    assert!(crate::goto::busy(&p.r.hub, &go, &[]).unwrap()[0].contains("203"));
    let plain = vec![(p.r.view.clone(), json!({"id": 4, "method": "iscope_start_view", "params": {"mode": "star"}}))];
    assert!(crate::goto::busy(&p.r.hub, &plain, &[]).is_none(), "a view start with no target is let through");
    stop(&json!({"id": 5, "method": "clear_view_plan"}), &p.r.hub);
    p.ended();
}

#[test]
fn an_item_with_a_stacking_time_ends_when_it_is_reached_though_its_window_is_open() {
    let p = prig(World::solving(&[Some(0.0)]), "cap", EIGHT_PM);
    let mut capped = tonight("A", false);
    capped["stack_total_sec"] = json!(1);
    p.start(vec![capped, tonight("B", false)], false);
    p.until("the first stack", |p| !p.stacked.lock().unwrap().is_empty());
    let began = Instant::now();
    // the window stays open (the clock does not move): only the cap ends the first item and lets the second begin
    p.until("the second stack", |p| p.stacked.lock().unwrap().len() == 2);
    assert!(began.elapsed() >= Duration::from_millis(900), "ended early: {:?}", began.elapsed());
    assert_eq!(p.r.world.count("iscope_stop_stack"), 1);
    p.set_clock(EIGHT_PM + 3600);
    p.ended();
    assert_eq!(p.events()[..4], [ev("ViewPlan", "working", 0), ev("Target", "working", 0), ev("Target", "complete", 0), ev("Target", "working", 0)]);
}

/// The plan of a mosaic of `scale`, cut to its first `keep` centers and a second of stacking each, so a test does not run for minutes.
fn mosaic_request(scale: f64, keep: usize) -> Value {
    let (ra, dec) = far();
    let mut r = crate::mosaic::plan_request(&json!({"id": 9, "method": "iscope_start_view", "params": {"mode": "star", "target_ra_dec": [ra, dec], "target_name": "Sky", "mosaic": {"scale": scale, "angle": 0.0}}}), &|| None).unwrap();
    let list = r["params"]["list"].as_array_mut().unwrap();
    list.truncate(keep);
    for i in list {
        i["stack_total_sec"] = json!(1);
    }
    r
}

fn begin_mosaic(p: &PRig, request: &Value) {
    assert_eq!(serde_json::from_str::<Value>(&begin(request, p.env(), &p.r.hub).unwrap()[0]).unwrap()["code"], 0);
    let t = Instant::now();
    while !p.r.hub.plan_running.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_mosaic_plan_stacks_each_center_then_composes_once() {
    let p = prig(World::solving(&[Some(0.0)]), "mosaic", EIGHT_PM);
    let request = mosaic_request(1.5, 3);
    let before = unix_now();
    begin_mosaic(&p, &request);
    p.ended();
    p.until("the compose", |p| !p.composed.lock().unwrap().is_empty());
    let names: Vec<String> = (0..3).map(|i| format!("Sky_tile_{i}")).collect();
    assert_eq!(p.stacked.lock().unwrap().iter().map(|s| s.0.clone()).collect::<Vec<_>>(), names);
    assert_eq!(*p.composed.lock().unwrap(), vec!["Sky".to_owned()], "composed once, when the plan ended");
    let since = p.composed_since.lock().unwrap()[0];
    assert!(since >= before && since - before < 1.0, "tiles count from the plan's start: {since} against {before}");
    assert_eq!(p.r.hub.mosaic_running.load(Ordering::SeqCst), 0);
}

#[test]
fn the_app_stack_start_is_absorbed_while_a_mosaic_runs_and_refused_for_a_plan() {
    let p = prig(World::solving(&[Some(0.0)]), "mosaicbusy", EIGHT_PM - 600);
    let ask = vec![(p.r.stack.clone(), json!({"id": 3, "method": "iscope_start_stack", "params": {"restart": true}}))];
    let prelude = vec![(p.r.view.clone(), json!({"id": 0, "method": "iscope_stop_view"}))];
    // a plan of the app's own: the camera is busy
    p.start(vec![tonight("A", false)], false);
    assert!(crate::goto::busy(&p.r.hub, &ask, &prelude).unwrap()[0].contains("203"));
    stop(&json!({"id": 4, "method": "clear_view_plan"}), &p.r.hub);
    p.ended();
    // a mosaic: the app's start is the one the plan already makes, so it is answered done and nothing is sent on
    begin_mosaic(&p, &mosaic_request(2.0, 3));
    assert!((p.r.hub.mosaic_running.load(Ordering::SeqCst) != 0), "set before the app is answered, so its stack start cannot slip in");
    let absorbed = crate::goto::busy(&p.r.hub, &ask, &prelude).unwrap();
    assert!(absorbed[0].contains("\"code\":0"), "{absorbed:?}");
    stop(&json!({"id": 4, "method": "clear_view_plan"}), &p.r.hub);
    p.ended();
    assert_eq!(p.r.hub.mosaic_running.load(Ordering::SeqCst), 0);
    assert!(crate::goto::busy(&p.r.hub, &ask, &[]).is_none());
}

#[test]
fn a_stopped_mosaic_still_composes_what_was_stacked() {
    let p = prig(World::solving(&[Some(0.0)]), "mosaicstop", EIGHT_PM);
    begin_mosaic(&p, &mosaic_request(1.5, 3));
    p.until("the first center", |p| !p.stacked.lock().unwrap().is_empty());
    stop(&json!({"id": 4, "method": "clear_view_plan"}), &p.r.hub);
    p.ended();
    p.until("the compose", |p| !p.composed.lock().unwrap().is_empty());
    assert_eq!(*p.composed.lock().unwrap(), vec!["Sky".to_owned()]);
}

#[test]
fn a_mosaic_that_replaces_a_mosaic_keeps_the_claim_on_the_apps_stack_start() {
    let p = prig(World::solving(&[Some(0.0)]), "mosaicreplace", EIGHT_PM);
    begin_mosaic(&p, &mosaic_request(1.5, 3));
    p.until("the first mosaic stacking", |p| !p.stacked.lock().unwrap().is_empty());
    begin_mosaic(&p, &mosaic_request(2.0, 3));
    // the second begins once the first has let go, and the first's end must not clear what the second claimed
    p.until("the second mosaic stacking", |p| p.stacked.lock().unwrap().len() >= 2);
    std::thread::sleep(Duration::from_millis(100));
    assert!(p.r.hub.plan_running.load(Ordering::SeqCst));
    assert!(p.r.hub.mosaic_running.load(Ordering::SeqCst) != 0, "the claim of the running mosaic");
    stop(&json!({"id": 4, "method": "clear_view_plan"}), &p.r.hub);
    p.ended();
    p.until("the composes", |p| p.composed.lock().unwrap().len() == 2);
    assert_eq!(p.r.hub.mosaic_running.load(Ordering::SeqCst), 0);
}

#[test]
fn a_plan_that_replaces_a_mosaic_does_not_wait_for_its_compose() {
    let p = prig(World::solving(&[Some(0.0)]), "composewait", EIGHT_PM);
    p.compose_hold.store(true, Ordering::SeqCst);
    begin_mosaic(&p, &mosaic_request(1.5, 3));
    p.until("the mosaic stacking", |p| !p.stacked.lock().unwrap().is_empty());
    stop(&json!({"id": 4, "method": "clear_view_plan"}), &p.r.hub);
    // the mosaic is composing now (held); a new plan takes the mount and camera at once
    p.start(vec![tonight("B", false)], false);
    p.until("the new plan stacking", |p| p.stacked.lock().unwrap().iter().any(|s| s.0 == "B"));
    assert_eq!(p.r.hub.mosaic_running.load(Ordering::SeqCst), 0, "the app's stack start is not swallowed while a compose runs");
    stop(&json!({"id": 5, "method": "clear_view_plan"}), &p.r.hub);
    p.ended();
    p.compose_hold.store(false, Ordering::SeqCst);
    p.until("the compose", |p| p.composed.lock().unwrap().len() == 1);
}

#[test]
fn only_a_lone_stack_start_is_absorbed_while_a_mosaic_runs() {
    let p = prig(World::solving(&[Some(0.0)]), "mosaicbatch", EIGHT_PM - 600);
    begin_mosaic(&p, &mosaic_request(2.0, 3));
    let batch = vec![
        (p.r.stack.clone(), json!({"id": 3, "method": "iscope_start_stack", "params": {}})),
        (p.r.view.clone(), json!({"id": 4, "method": "scope_goto", "params": {}})),
    ];
    let prelude = vec![(p.r.view.clone(), json!({"id": 0, "method": "iscope_stop_view"}))];
    let r = crate::goto::busy(&p.r.hub, &batch, &prelude).unwrap();
    assert!(r.iter().all(|l| l.contains("203")), "a batch with anything else is the busy answer for every item: {r:?}");
    stop(&json!({"id": 4, "method": "clear_view_plan"}), &p.r.hub);
    p.ended();
}

#[test]
fn on_the_unit_the_compose_is_asked_of_the_stack_daemon() {
    // the front runs as an unprivileged user and cannot write the album: the stack daemon, which owns it, makes the picture
    let r = rig(World::solving(&[Some(0.0)]), "composeask");
    compose_via(&r.stack, "Sky", 1.0e9);
    assert_eq!(r.world.count("compose_mosaic"), 1);
}

#[test]
fn a_stack_that_fails_ends_its_item_at_once_not_at_the_end_of_the_window() {
    // review R17: the camera dies five minutes into a three-hour item, and the plan idled to dawn and called the item complete
    let world = World::solving(&[Some(0.0)]);
    let failed = world.stack_failed.clone();
    let p = prig(world, "stack-fails", EIGHT_PM);
    p.start(vec![tonight("A", false)], false);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    failed.store(true, Ordering::SeqCst);
    p.ended(); // the window is an hour of clock that does not move: only the state can end it
    assert_eq!(p.stacked.lock().unwrap().len(), 2, "the item is started again once, and the second failure ends it");
    assert_eq!(p.r.world.count("iscope_stop_stack"), 2);
    assert_eq!(*p.wheel_opened.lock().unwrap(), 2);
    let events = p.events();
    assert_eq!(events[2].1, "fail", "{events:?}");
    assert!(!events.iter().any(|e| e.1 == "complete" && e.0 == "Target"), "{events:?}");
}

#[test]
fn a_stack_that_fails_once_is_started_again_and_the_item_goes_on() {
    let world = World::solving(&[Some(0.0)]);
    let failed = world.stack_failed.clone();
    let p = prig(world, "stack-restarts", EIGHT_PM);
    p.start(vec![tonight("A", false)], false);
    p.until("a stack", |p| !p.stacked.lock().unwrap().is_empty());
    failed.store(true, Ordering::SeqCst);
    p.until("the second stack", |p| p.stacked.lock().unwrap().len() == 2);
    failed.store(false, Ordering::SeqCst); // the camera is back
    std::thread::sleep(Duration::from_millis(400)); // several looks at the state
    assert_eq!(p.stacked.lock().unwrap().len(), 2, "no third start while it stacks");
    p.r.hub.plan_cancels.fetch_add(1, Ordering::SeqCst);
    p.ended();
    let events = p.events();
    assert!(!events.iter().any(|e| e.1 == "fail"), "{events:?}");
}


#[test]
fn a_stack_is_given_the_time_the_plan_would_end_it_and_a_minute() {
    // D90: the stack daemon stops itself there if the front, and the plan with it, is gone
    let p = prig(World::solving(&[Some(0.0)]), "deadline", EIGHT_PM);
    p.start(vec![tonight("A", false)], false);
    p.until("a stack", |p| !p.deadlines.lock().unwrap().is_empty());
    let left = p.deadlines.lock().unwrap()[0] - unix_now();
    assert!((3600.0..=3661.0).contains(&left), "{left}");
    p.set_clock(EIGHT_PM + 3600);
    p.ended();
}

#[test]
fn the_deadline_is_dawn_when_the_window_runs_past_it() {
    let now = unix_now();
    let dark = site(true);
    let day = stack_deadline(now, 48 * 3600, Some(dark)) - now;
    assert!(day < 24.0 * 3600.0, "the Sun rises within a day: {day}");
    assert!(stack_deadline(now, 48 * 3600, Some(site(false))) - now <= 61.0, "already light");
    assert_eq!(stack_deadline(now, 100, None), now + 160.0, "no site: the window alone");
}
