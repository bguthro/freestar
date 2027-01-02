// SPDX-License-Identifier: GPL-3.0-or-later
//! A fake stock (the wheel) and a fake stack daemon that share one call log, so the order across both is what is checked.
use super::*;
use crate::events::Listener;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Default)]
struct World {
    log: Arc<Mutex<Vec<String>>>,
    /// Is there a master; does the dark start fail; does the job never end by itself; does the wheel refuse to close.
    dark: bool,
    dark_fails: bool,
    job_hangs: bool,
    wheel_stuck: bool,
    continuous: bool,
    /// The exposure the app is set to, as the stack daemon reports it.
    exposure: Option<u64>,
    /// The app's light-pollution filter is on (stock's `stack_lenhance`).
    lp: bool,
    answers_prepare: bool,
    stacking: bool,
    /// The app has stack dither on (stock's `stack_dither`); the stack daemon counts a frame at each look.
    dither: bool,
    frames: Arc<AtomicU64>,
    /// The view daemon reports a working scenery view.
    scenery: bool,
    /// Events waiting in the daemon's queue, handed out by the first `poll_events`.
    queued: Arc<Mutex<Vec<Value>>>,
    /// The params of each `iscope_start_stack` the daemon was sent.
    started: Arc<Mutex<Vec<Value>>>,
}

struct Lines(Mutex<Vec<String>>);
impl Listener for Lines {
    fn deliver(&self, line: &str) -> bool {
        self.0.lock().unwrap().push(line.to_string());
        true
    }
}

impl World {
    fn new() -> World {
        World { continuous: true, ..World::default() }
    }

    fn start(&self, name: &str) -> (std::path::PathBuf, std::net::SocketAddr) {
        let sock = std::env::temp_dir().join(format!("fs-init-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let stack = UnixListener::bind(&sock).unwrap();
        let w = self.clone();
        std::thread::spawn(move || {
            for c in stack.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let q: Value = serde_json::from_str(&line).unwrap();
                let m = q["method"].as_str().unwrap().to_string();
                if m != "get_job_state" && m != "poll_events" {
                    let extra = if m == "start_auto_focuse" { format!(" {}", q["params"]["route"]) } else if m == "start_create_dark" { format!(" {}x{}ms", q["params"]["count"], q["params"]["exposure_ms"]) } else if q["params"]["mode"] == "scenery" { " scenery".to_string() } else { String::new() };
                    w.log.lock().unwrap().push(format!("{m}{extra}"));
                }
                let r = match m.as_str() {
                    "prepare_stack" if !w.continuous && !w.answers_prepare => json!({"code": 103, "error": "method not found"}),
                    "prepare_stack" => json!({"code": 0, "result": {"continuous": w.continuous, "dark": w.dark, "exposure_ms": q["params"]["exposure_ms"].as_u64().or(w.exposure)}}),
                    "poll_events" => json!({"code": 0, "result": std::mem::take(&mut *w.queued.lock().unwrap())}),
                    "get_stack_state" => json!({"code": 0, "result": {"stacking": w.stacking, "stacked_frame": w.frames.fetch_add(1, Ordering::SeqCst)}}),
                    "get_view_state" if w.scenery => json!({"code": 0, "result": {"View": {"state": "working", "mode": "scenery"}}}),
                    "get_job_state" => json!({"code": 0, "result": {"working": w.job_hangs && !w.log.lock().unwrap().iter().any(|l| l == "stop_create_dark")}}),
                    "start_create_dark" if !w.dark_fails => {
                        w.queued.lock().unwrap().push(json!({"Event": "DarkLibrary", "state": "complete"}));
                        json!({"code": 0, "result": 0, "events": []})
                    }
                    "start_create_dark" if w.dark_fails => json!({"code": 207, "error": "fail to operate"}),
                    "iscope_start_stack" => {
                        w.started.lock().unwrap().push(q["params"].clone());
                        json!({"code": 0, "result": 0, "events": [{"Event": "Stack", "state": "working", "cont_capt_frame": 0}]})
                    }
                    _ => json!({"code": 0, "result": 0, "events": []}),
                };
                writeln!(&c, "{r}").unwrap();
            }
        });
        let stock = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = stock.local_addr().unwrap();
        let w = self.clone();
        std::thread::spawn(move || {
            let position = Arc::new(AtomicUsize::new(if w.lp { 2 } else { 1 }));
            for c in stock.incoming().flatten() {
                let (w, position) = (w.clone(), position.clone());
                std::thread::spawn(move || {
                    let mut r = BufReader::new(c.try_clone().unwrap());
                    let mut c = c;
                    let mut line = String::new();
                    while r.read_line(&mut line).unwrap_or(0) > 0 {
                        let q: Value = serde_json::from_str(line.trim()).unwrap();
                        let id = q["id"].clone();
                        let result = if q["method"] == "set_wheel_position" {
                            let n = q["params"][0].as_u64().unwrap() as usize;
                            w.log.lock().unwrap().push(format!("wheel {n}"));
                            if !(w.wheel_stuck && n == 0) {
                                position.store(n, Ordering::SeqCst);
                            }
                            json!(0)
                        } else if q["method"] == "scope_set_track_state" {
                            w.log.lock().unwrap().push(format!("track {}", q["params"]));
                            json!(0)
                        } else if q["method"] == "get_setting" {
                            // stock reports the filter from where the wheel is: with the wheel closed it says the filter is off
                            json!({"stack_lenhance": w.lp && position.load(Ordering::SeqCst) == 2, "stack_dither": {"pix": 50, "interval": 1, "enable": w.dither}})
                        } else {
                            json!(position.load(Ordering::SeqCst))
                        };
                        // an event first: the reply is picked by id, not by being the next line
                        write!(c, "{{\"Event\":\"PiStatus\"}}\r\n{}\r\n", json!({"id": id, "code": 0, "result": result})).unwrap();
                        line.clear();
                    }
                });
            }
        });
        (sock, addr)
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

fn request() -> Value {
    json!({"id": 7, "method": "iscope_start_stack", "params": {"restart": true}})
}

fn hub() -> (Arc<Hub>, Arc<Lines>) {
    let hub = Arc::new(Hub::default());
    let lines = Arc::new(Lines(Mutex::new(Vec::new())));
    let weak: std::sync::Weak<Lines> = Arc::downgrade(&lines);
    hub.add(weak);
    (hub, lines)
}

/// Waits for the sequence's thread to end.
fn settle(hub: &Hub) {
    let t = Instant::now();
    while hub.initializing.load(Ordering::SeqCst) {
        assert!(t.elapsed() < Duration::from_secs(20), "the sequence never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The events as `Name state`.
fn seen(lines: &Lines) -> Vec<String> {
    lines.0.lock().unwrap().iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|e| e["Event"] != "View" && e["Event"] != "ContinuousExposure").map(|e| format!("{} {}", e["Event"].as_str().unwrap(), e["state"].as_str().unwrap())).collect()
}

fn run(w: &World, name: &str) -> (Arc<Hub>, Arc<Lines>, Vec<String>) {
    let (sock, addr) = w.start(name);
    let (hub, lines) = hub();
    let reply = begin(&request(), &sock, &[], addr, &hub, None).expect("handled");
    let first: Value = serde_json::from_str(&reply[0]).unwrap();
    assert_eq!((first["code"].clone(), first["id"].clone(), first["method"].clone()), (json!(0), json!(7), json!("iscope_start_stack")));
    settle(&hub);
    (hub, lines, w.log())
}

#[test]
fn a_daemon_that_cannot_say_is_left_to_the_ordinary_path() {
    let w = World { continuous: false, ..World::new() };
    let (sock, addr) = w.start("single");
    let (hub, _lines) = hub();
    assert!(begin(&request(), &sock, &[], addr, &hub, None).is_none());
    assert_eq!(w.log(), vec!["prepare_stack"]);
}

#[test]
fn with_no_master_the_wheel_closes_for_a_dark_and_reopens_before_the_stack() {
    let w = World::new();
    let (_, lines, log) = run(&w, "nodark");
    assert_eq!(log, vec!["prepare_stack", "wheel 0", "start_create_dark 5x10000ms", "wheel 1", "iscope_start_stack"]);
    // stock: no Initialise in this case, and the dark's `complete` only after the wheel is open again
    assert_eq!(seen(&lines), vec!["DarkLibrary working", "DarkLibrary complete", "Stack working"]);
}

#[test]
fn with_a_master_the_wheel_moves_and_focuses_inside_initialize() {
    let w = World { dark: true, ..World::new() };
    let (_, lines, log) = run(&w, "dark");
    assert_eq!(log, vec!["prepare_stack", "wheel 0", "wheel 1", r#"start_auto_focuse ["View","Initialise"]"#, "iscope_start_stack"]);
    assert_eq!(seen(&lines), vec!["Initialise working", "Initialise complete", "Stack working"]);
}

#[test]
fn a_dark_that_will_not_start_still_reopens_the_wheel_and_stacks() {
    let w = World { dark_fails: true, ..World::new() };
    let (_, _, log) = run(&w, "darkfail");
    assert_eq!(log, vec!["prepare_stack", "wheel 0", "start_create_dark 5x10000ms", "wheel 1", "iscope_start_stack"]);
}

#[test]
fn a_wheel_that_will_not_close_ends_the_stack_with_a_failure() {
    let w = World { wheel_stuck: true, ..World::new() };
    let (_, lines, log) = run(&w, "stuck");
    assert_eq!(log, vec!["prepare_stack", "wheel 0", "wheel 1"], "no dark, no stack, and the wheel is left open");
    assert_eq!(seen(&lines).last().unwrap(), "Stack fail");
}

#[test]
fn a_stop_during_the_dark_stops_the_job_reopens_the_wheel_and_starts_nothing() {
    let w = World { job_hangs: true, ..World::new() };
    let (sock, addr) = w.start("cancel");
    let (hub, _lines) = hub();
    begin(&request(), &sock, &[], addr, &hub, None).expect("handled");
    let t = Instant::now();
    while !w.log().iter().any(|l| l.starts_with("start_create_dark")) {
        assert!(t.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    let again = begin(&request(), &sock, &[], addr, &hub, None).expect("handled");
    assert_eq!(serde_json::from_str::<Value>(&again[0]).unwrap()["code"], 259, "one at a time (the spec code for a second stack start)");
    hub.view_stopped();
    settle(&hub);
    let log: Vec<_> = w.log().into_iter().filter(|l| l != "prepare_stack").collect();
    assert_eq!(log, vec!["wheel 0", "start_create_dark 5x10000ms", "stop_create_dark", "wheel 1"]);
}

#[test]
fn a_jobs_last_event_is_sent_before_what_follows_it() {
    // Seen on the unit (release 443): "AutoFocus fail" arrived after "Initialise complete" and "Stack start".
    let w = World { dark: true, ..World::new() };
    w.queued.lock().unwrap().push(json!({"Event": "AutoFocus", "state": "fail"}));
    let (_, lines, _) = run(&w, "lastevent");
    assert_eq!(seen(&lines), vec!["Initialise working", "AutoFocus fail", "Initialise complete", "Stack working"]);
}

#[test]
fn the_darks_complete_waits_for_the_wheel_to_reopen() {
    let w = World::new();
    let (sock, addr) = w.start("held");
    let (hub, _lines) = hub();
    // what the log already holds when the client is told the dark is complete
    struct At(World, Mutex<Vec<String>>);
    impl Listener for At {
        fn deliver(&self, line: &str) -> bool {
            if line.contains("DarkLibrary") {
                *self.1.lock().unwrap() = self.0.log();
            }
            true
        }
    }
    let at = Arc::new(At(w.clone(), Mutex::new(Vec::new())));
    let weak: std::sync::Weak<At> = Arc::downgrade(&at);
    hub.add(weak);
    begin(&request(), &sock, &[], addr, &hub, None).expect("handled");
    settle(&hub);
    assert!(at.1.lock().unwrap().iter().any(|l| l == "wheel 1"), "{:?}", at.1.lock().unwrap());
}

#[test]
fn the_view_event_of_a_stack_says_the_light_pollution_filter_is_on_when_it_is() {
    let w = World { dark: true, lp: true, ..World::new() };
    let (_, lines, _) = run(&w, "view-lp");
    let view = lines.0.lock().unwrap().iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|e| e["Event"] == "View").unwrap();
    assert_eq!(view["lp_filter"], true);
}

#[test]
fn a_stack_opens_with_stocks_two_view_events_in_full() {
    // Recorded on stock: without them the app never shows the recording, and its stop stays dimmed. A `View` without `mode` or
    // `cam_id` threw the app out of the view (release 446), so the shape is stock's, member for member.
    let w = World { dark: true, ..World::new() };
    let (_, lines, _) = run(&w, "view");
    let all: Vec<Value> = lines.0.lock().unwrap().iter().map(|l| serde_json::from_str(l).unwrap()).collect();
    let mut first: Vec<Value> = all.into_iter().take(2).collect();
    for e in &mut first {
        e.as_object_mut().unwrap().remove("Timestamp");
    }
    assert_eq!(
        first,
        vec![
            json!({"Event": "ContinuousExposure", "state": "cancel", "lapse_ms": 0, "fps": 0.0, "route": ["View"]}),
            json!({"Event": "View", "state": "working", "lapse_ms": 0, "mode": "star", "cam_id": 0, "lp_filter": false, "gain": 80, "route": []}),
        ]
    );
}

#[test]
fn the_dark_is_announced_before_the_wheel_closes_as_stock_does() {
    let w = World::new();
    let (sock, addr) = w.start("announce");
    let (hub, _lines) = hub();
    // the first event about the dark, with what had happened by then
    struct First(World, Mutex<Option<(String, Vec<String>)>>);
    impl Listener for First {
        fn deliver(&self, line: &str) -> bool {
            if line.contains("DarkLibrary") {
                self.1.lock().unwrap().get_or_insert_with(|| (line.to_string(), self.0.log()));
            }
            true
        }
    }
    let first = Arc::new(First(w.clone(), Mutex::new(None)));
    let weak: std::sync::Weak<First> = Arc::downgrade(&first);
    hub.add(weak);
    begin(&request(), &sock, &[], addr, &hub, None).expect("handled");
    settle(&hub);
    let (line, log) = first.1.lock().unwrap().clone().expect("an event about the dark");
    let e: Value = serde_json::from_str(&line).unwrap();
    assert_eq!((e["state"].clone(), e["percent"].as_f64(), e["route"].clone()), (json!("working"), Some(0.0), json!(["View"])));
    assert!(!log.iter().any(|l| l.starts_with("wheel")), "{log:?}");
}

fn stop_request(stage: Option<&str>) -> Value {
    match stage {
        Some(stage) => json!({"id": 9, "method": "iscope_stop_view", "params": {"stage": stage}}),
        None => json!({"id": 9, "method": "iscope_stop_view"}),
    }
}

#[test]
fn a_stop_of_the_stack_stage_stops_the_stack_and_brings_the_view_back() {
    // Seen with the app (release 455): the stop went to the view daemon only, and the stack ran on for minutes.
    let w = World::new();
    let (sock, _) = w.start("stopstage");
    let (hub, _lines) = hub();
    let reply = stop(&stop_request(Some("Stack")), &sock, &sock, &hub).expect("handled");
    let v: Value = serde_json::from_str(&reply[0]).unwrap();
    assert_eq!((v["code"].clone(), v["id"].clone(), v["method"].clone()), (json!(0), json!(9), json!("iscope_stop_view")));
    let t = Instant::now();
    while !w.log().iter().any(|l| l == "iscope_start_view") {
        assert!(t.elapsed() < Duration::from_secs(10), "{:?}", w.log());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(w.log(), vec!["iscope_stop_stack", "iscope_start_view"]);
}

#[test]
fn a_stop_of_the_whole_view_stops_the_stack_too_and_goes_on_to_the_view() {
    let w = World::new();
    let (sock, _) = w.start("stopall");
    let (hub, _lines) = hub();
    assert!(stop(&stop_request(None), &sock, &sock, &hub).is_none(), "the ordinary path stops the view");
    assert_eq!(w.log(), vec!["iscope_stop_stack"]);
}

#[test]
fn a_stop_of_another_stage_leaves_the_stack_alone() {
    let w = World::new();
    let (sock, _) = w.start("stopother");
    let (hub, _lines) = hub();
    assert!(stop(&stop_request(Some("AutoGoto")), &sock, &sock, &hub).is_none());
    assert!(w.log().is_empty(), "{:?}", w.log());
}

#[test]
fn resuming_a_stack_runs_no_opening_steps() {
    // the fake refuses prepare_stack for a stack that is not continuous; this one answers it
    let w = World { continuous: false, dark: true, answers_prepare: true, ..World::new() };
    let (sock, addr) = w.start("resume");
    let (hub, _lines) = hub();
    let resume = json!({"id": 7, "method": "iscope_start_stack", "params": {"restart": false}});
    assert!(begin(&resume, &sock, &[], addr, &hub, None).is_none());
    assert_eq!(w.log(), vec!["prepare_stack"]);
}

#[test]
fn a_normal_stack_with_a_master_goes_straight_to_stacking() {
    // Stock does this once it has initialized, and the app's stop works then; with our opening steps in front it stayed dimmed.
    let w = World { continuous: false, dark: true, answers_prepare: true, ..World::new() };
    let (_, lines, log) = run(&w, "straight");
    assert_eq!(log, vec!["prepare_stack", "iscope_start_stack"]);
    assert_eq!(seen(&lines), vec!["Stack working"]);
}

#[test]
fn autofocus_goes_to_the_view_daemon_only_while_scenery_is_up() {
    for (name, scenery, want) in [("af-scenery", true, true), ("af-stars", false, false)] {
        let w = World { scenery, ..World::new() };
        let (sock, _) = w.start(name);
        assert_eq!(for_scenery("start_auto_focuse", &sock), want);
        assert_eq!(for_scenery("stop_auto_focuse", &sock), want);
        assert!(!for_scenery("iscope_stop_stack", &sock), "nothing else is taken");
    }
}

/// Stock refuses a dark run while a View function is active: 524 `function conflict` (seen on the unit, 2026-12-21). Only `start_create_dark`,
/// and only while the view daemon reports a working view.
#[test]
fn a_dark_run_is_refused_with_524_while_a_view_works() {
    let dark = json!({"id": 7, "method": "start_create_dark", "params": {"wide_cam": false}});
    let w = World { scenery: true, ..World::new() };
    let (sock, _) = w.start("dark-in-view");
    let lines = dark_in_view(&dark, &sock).expect("refused");
    let r: Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!((r["code"].clone(), r["error"].clone(), r["id"].clone()), (json!(524), json!("function conflict"), json!(7)));
    assert!(dark_in_view(&json!({"id": 8, "method": "start_exposure"}), &sock).is_none(), "nothing else is refused here");
    let (idle, _) = World::new().start("dark-no-view");
    assert!(dark_in_view(&dark, &idle).is_none(), "no view, no conflict");
}

/// The spec gives a bias or flat run the same refusal: 524 first if a View function is active.
#[test]
fn a_calibration_frame_run_is_refused_with_524_while_a_view_works() {
    let calib = json!({"id": 9, "method": "start_create_calib_frame", "params": {"customer_library": true}});
    let w = World { scenery: true, ..World::new() };
    let (sock, _) = w.start("calib-in-view");
    let r: Value = serde_json::from_str(&dark_in_view(&calib, &sock).expect("refused")[0]).unwrap();
    assert_eq!((r["code"].clone(), r["id"].clone()), (json!(524), json!(9)));
    let (idle, _) = World::new().start("calib-no-view");
    assert!(dark_in_view(&calib, &idle).is_none(), "no view, no conflict");
}

fn scenery() -> Value {
    json!({"id": 3, "method": "iscope_start_view", "params": {"mode": "scenery"}})
}

#[test]
fn a_scenery_start_moves_the_wheel_to_1_first() {
    let w = World::new();
    let (sock, stock) = w.start("scenery");
    let (hub, _) = hub();
    assert!(start_view(&scenery(), &sock, &sock, stock, &hub).is_none(), "the view daemon answers it");
    assert_eq!(w.log(), vec!["get_stack_state", "track false", "wheel 1"]);
}

#[test]
fn a_scenery_start_during_a_stack_comes_back_as_scenery() {
    let w = World { stacking: true, ..World::new() };
    let (sock, stock) = w.start("scenery-stack");
    let (hub, _) = hub();
    start_view(&scenery(), &sock, &sock, stock, &hub).expect("handled");
    let t = Instant::now();
    while !w.log().iter().any(|l| l.starts_with("iscope_start_view")) {
        assert!(t.elapsed() < Duration::from_secs(10), "no restart: {:?}", w.log());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(w.log(), vec!["get_stack_state", "iscope_stop_stack", "track false", "wheel 1", "iscope_start_view scenery"]);
}

#[test]
fn a_view_start_during_a_stack_ends_the_stack_and_brings_the_view_up() {
    // Stock does this; ours answered "camera service unavailable" (the app: "target switch failed").
    let w = World { stacking: true, ..World::new() };
    let (sock, stock) = w.start("viewstart");
    let (hub, _lines) = hub();
    let request = json!({"id": 3, "method": "iscope_start_view", "params": {"mode": "star"}});
    let reply = start_view(&request, &sock, &sock, stock, &hub).expect("handled");
    let v: Value = serde_json::from_str(&reply[0]).unwrap();
    assert_eq!((v["code"].clone(), v["id"].clone()), (json!(0), json!(3)));
    let t = Instant::now();
    while !w.log().iter().any(|l| l == "iscope_start_view") {
        assert!(t.elapsed() < Duration::from_secs(10), "{:?}", w.log());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(w.log(), vec!["get_stack_state", "iscope_stop_stack", "iscope_start_view"]);
}

#[test]
fn a_view_start_with_no_stack_goes_the_ordinary_way() {
    let w = World::new();
    let (sock, stock) = w.start("viewidle");
    let (hub, _lines) = hub();
    assert!(start_view(&json!({"id": 3, "method": "iscope_start_view"}), &sock, &sock, stock, &hub).is_none());
    assert_eq!(w.log(), vec!["get_stack_state"]);
}

// The restart after a stack waits for the camera (up to an exposure), and the view daemon answers one request at a time: a
// stop or start sent meanwhile timed out with 207 (seen on release 466).
#[test]
fn a_stop_while_the_view_is_coming_back_is_answered_at_once() {
    let w = World::new();
    let (sock, _) = w.start("stopwhile");
    let (hub, _lines) = hub();
    hub.restart_pending();
    hub.view_stopped();
    let reply = stop(&stop_request(None), &sock, &sock, &hub).expect("answered here");
    let v: Value = serde_json::from_str(&reply[0]).unwrap();
    assert_eq!((v["code"].clone(), v["method"].clone()), (json!(0), json!("iscope_stop_view")));
    let last: Value = serde_json::from_str(reply.last().unwrap()).unwrap();
    assert_eq!((last["Event"].clone(), last["state"].clone(), last["mode"].clone()), (json!("View"), json!("cancel"), json!("none")));
    assert_eq!(w.log(), vec!["iscope_stop_stack"], "the view daemon is not asked");
    assert!(hub.restart_canceled());
}

#[test]
fn a_start_while_the_view_is_coming_back_keeps_it_coming() {
    let w = World::new();
    let (sock, stock) = w.start("startwhile");
    let (hub, _lines) = hub();
    hub.restart_pending();
    hub.view_stopped();
    let reply = start_view(&json!({"id": 4, "method": "iscope_start_view"}), &sock, &sock, stock, &hub).expect("answered here");
    assert_eq!(serde_json::from_str::<Value>(&reply[0]).unwrap()["code"], 0);
    assert!(!hub.restart_canceled(), "the stop before it no longer cancels the restart");
    assert!(w.log().is_empty(), "{:?}", w.log());
}

#[test]
fn with_the_light_pollution_filter_on_the_wheel_goes_back_to_it_not_to_the_open_hole() {
    for (name, dark) in [("lpnodark", false), ("lpdark", true)] {
        let w = World { lp: true, dark, ..World::new() };
        let (_, _, log) = run(&w, name);
        let wheel: Vec<_> = log.iter().filter(|l| l.starts_with("wheel")).collect();
        assert_eq!(wheel, ["wheel 0", "wheel 2"], "{name}");
    }
}

fn start_view_of(name: &str) -> Value {
    json!({"id": 3, "method": "iscope_start_view", "params": {"mode": "star", "target_ra_dec": [5.5, -5.4], "target_name": name}})
}

#[test]
fn a_stack_after_a_goto_names_its_target_in_the_view_event() {
    // Seen on the unit (2026-12-24): the app takes its title from this event, and without the target it reads "Unknown Target".
    let w = World { dark: true, ..World::new() };
    let (sock, addr) = w.start("named");
    let (hub, lines) = hub();
    hub.remember_target(&json!({"id": 3, "method": "iscope_start_view", "params": {"mode": "star", "target_ra_dec": [5.5, -5.4], "target_name": "M 42"}}));
    begin(&json!({"id": 5, "method": "iscope_start_stack", "params": {"restart": true}}), &sock, &[], addr, &hub, None).expect("handled");
    settle(&hub);
    let mut view: Value = lines.0.lock().unwrap().iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|e| e["Event"] == "View").unwrap();
    view.as_object_mut().unwrap().remove("Timestamp");
    assert_eq!(
        view,
        json!({"Event": "View", "state": "working", "lapse_ms": 0, "mode": "star", "cam_id": 0, "target_ra_dec": [5.5, -5.4], "target_name": "M 42",
               "lp_filter": false, "gain": 80, "route": []})
    );
}

fn view_of_a_stack(name: &str, view: Value, ask: Value) -> Value {
    let w = World { dark: true, ..World::new() };
    let (sock, addr) = w.start(name);
    let (hub, lines) = hub();
    hub.remember_target(&view);
    begin(&ask, &sock, &[], addr, &hub, None).expect("handled");
    settle(&hub);
    let lines = lines.0.lock().unwrap();
    lines.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|e| e["Event"] == "View").unwrap()
}

#[test]
fn the_view_event_names_the_stacks_own_target_not_an_earlier_views_place() {
    let ask = json!({"id": 7, "method": "iscope_start_stack", "params": {"restart": true, "target_name": "M 31"}});
    let view = view_of_a_stack("own-name", start_view_of("M 42"), ask);
    assert_eq!(view["target_name"], "M 31", "{view}");
    assert!(view.get("target_ra_dec").is_none(), "{view}");
}

#[test]
fn a_stack_that_repeats_the_views_name_keeps_the_views_place() {
    // a plan item's stack names itself
    let ask = json!({"id": 7, "method": "iscope_start_stack", "params": {"restart": true, "target_name": "M 42"}});
    assert_eq!(view_of_a_stack("same-name", start_view_of("M 42"), ask)["target_ra_dec"], json!([5.5, -5.4]));
}

#[test]
fn a_target_without_coordinates_is_named_with_no_null_member() {
    let start = json!({"id": 3, "method": "iscope_start_view", "params": {"mode": "star", "target_name": "X"}});
    let view = view_of_a_stack("no-radec", start, request());
    assert_eq!(view["target_name"], "X", "{view}");
    assert!(view.get("target_ra_dec").is_none(), "{view}");
}

#[test]
fn a_view_start_without_a_name_or_a_move_elsewhere_forgets_the_target() {
    for gone in [
        json!({"method": "iscope_start_view", "params": {"mode": "scenery"}}),
        json!({"method": "iscope_start_view"}),
        json!({"method": "scope_park"}),
        json!({"method": "scope_goto"}),
        json!({"method": "scope_move_to_horizon"}),
    ] {
        let (hub, _lines) = hub();
        hub.remember_target(&start_view_of("M 42"));
        hub.remember_target(&gone);
        assert_eq!((hub.target_name(), hub.target_ra_dec()), (None, Value::Null), "{gone}");
    }
    // a nudge to reframe, or a question, is the same target
    for kept in ["scope_speed_move", "get_view_state"] {
        let (hub, _lines) = hub();
        hub.remember_target(&start_view_of("M 42"));
        hub.remember_target(&json!({"method": kept}));
        assert_eq!(hub.target_name().as_deref(), Some("M 42"), "{kept}");
    }
}

fn started_with(w: &World, name: &str, view: Option<Value>, ask: Value) -> Vec<Value> {
    let (sock, addr) = w.start(name);
    let (hub, _lines) = hub();
    if let Some(v) = view {
        hub.remember_target(&v);
    }
    begin(&ask, &sock, &[], addr, &hub, None).expect("handled");
    settle(&hub);
    let started = w.started.lock().unwrap().clone();
    started
}

#[test]
fn a_stack_without_a_name_takes_the_one_the_view_was_started_on() {
    let w = World { dark: true, ..World::new() };
    let started = started_with(&w, "name-taken", Some(start_view_of("M42")), request());
    assert_eq!(started.len(), 1);
    assert_eq!(started[0]["target_name"], "M42");
}

#[test]
fn the_dark_and_the_stack_take_the_exposure_the_daemon_says_the_app_is_set_to() {
    let w = World { exposure: Some(20_000), ..World::new() };
    let started = started_with(&w, "app-exposure", None, request());
    assert_eq!(started[0]["exposure_ms"], 20_000);
    assert!(w.log().iter().any(|l| l == "start_create_dark 5x20000ms"), "{:?}", w.log());
}

#[test]
fn a_stack_that_names_itself_keeps_its_name() {
    let w = World { dark: true, ..World::new() };
    let ask = json!({"id": 7, "method": "iscope_start_stack", "params": {"restart": true, "target_name": "M31"}});
    let started = started_with(&w, "name-kept", Some(start_view_of("M42")), ask);
    assert_eq!(started[0]["target_name"], "M31");
}

#[test]
fn a_stack_with_no_view_before_it_is_left_unnamed() {
    let w = World { dark: true, ..World::new() };
    let started = started_with(&w, "name-none", None, request());
    assert!(started[0].get("target_name").is_none(), "{started:?}");
}

#[test]
fn the_fronts_events_keep_the_member_order_they_had_before_the_events_crate() {
    // the front keeps member order on the wire, so the order is part of what a client reads
    use freestar_events::{goto, stack};
    assert_eq!(goto::initialise("working", Some(0)).to_string(), r#"{"Event":"Initialise","state":"working","lapse_ms":0,"route":["View"]}"#);
    assert_eq!(goto::initialise("complete", None).to_string(), r#"{"Event":"Initialise","state":"complete","route":["View"]}"#);
    let moon = stack::AutoFocus { state: "fail", route: Some(json!(["View"])), lapse_ms: Some(0), center_xy: Some([540, 960]), error: Some("fail to operate"), code: Some(207), ..Default::default() };
    assert_eq!(
        stack::auto_focus(&moon).to_string(),
        r#"{"Event":"AutoFocus","state":"fail","lapse_ms":0,"center_xy":[540,960],"route":["View"],"code":207,"error":"fail to operate"}"#
    );
}

/// A fake guider that keeps the `scope_fine_move` params it was sent.
fn guider() -> (std::net::SocketAddr, Arc<Mutex<Vec<Value>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let moves = Arc::new(Mutex::new(Vec::new()));
    let m = moves.clone();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let mut line = String::new();
            BufReader::new(&c).read_line(&mut line).unwrap();
            let q: Value = serde_json::from_str(&line).unwrap();
            let result = match q["method"].as_str().unwrap() {
                "scope_fine_move" => {
                    m.lock().unwrap().push(q["params"].clone());
                    json!(0)
                }
                "scope_is_moving" => json!("none"),
                "scope_get_horiz_coord" => json!([40.0, 120.0]),
                _ => json!("[1.0,20.0,3.0]"),
            };
            let mut w = &c;
            let _ = writeln!(w, "{}", json!({"id": q["id"], "code": 0, "result": result}));
        }
    });
    (addr, moves)
}

fn moves_after(moves: &Arc<Mutex<Vec<Value>>>, n: usize) -> usize {
    let end = Instant::now() + Duration::from_secs(8);
    while moves.lock().unwrap().len() < n && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    moves.lock().unwrap().len()
}

#[test]
fn a_stack_the_app_dithers_has_its_mount_stepped_once_it_starts_and_a_stop_of_the_view_ends_it() {
    let w = World { stacking: true, dither: true, ..World::new() };
    let (sock, addr) = w.start("dither-wired");
    let (guider, moves) = guider();
    let (hub, _lines) = hub();
    let dither = crate::dither::Dither { mount: crate::mount::Mount(guider, Duration::from_secs(5)), speed_per_pixel: 0.1, wobble_period: 0.0 };
    begin(&request(), &sock, &[], addr, &hub, Some(dither)).expect("handled");
    settle(&hub);
    assert!(moves_after(&moves, 1) >= 1, "the stack started and the mount was never stepped");
    hub.view_stopped();
    std::thread::sleep(Duration::from_millis(2500));
    let settled = moves.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(moves.lock().unwrap().len(), settled, "the watch went on after the stop");
}

#[test]
fn a_stack_without_dither_on_does_not_move_the_mount() {
    let w = World { stacking: true, dither: false, ..World::new() };
    let (sock, addr) = w.start("dither-off");
    let (guider, moves) = guider();
    let (hub, _lines) = hub();
    let dither = crate::dither::Dither { mount: crate::mount::Mount(guider, Duration::from_secs(5)), speed_per_pixel: 0.1, wobble_period: 0.0 };
    begin(&request(), &sock, &[], addr, &hub, Some(dither)).expect("handled");
    settle(&hub);
    std::thread::sleep(Duration::from_millis(2500));
    assert!(moves.lock().unwrap().is_empty());
}

#[test]
fn only_the_latest_dither_watch_goes_on_and_a_stop_of_the_view_ends_it() {
    let hub = Arc::new(Hub::default());
    let stops = hub.stops();
    let first = hub.dither_canceled(stops);
    assert!(!first());
    let second = hub.dither_canceled(stops);
    assert!(first(), "a new stack's watch replaces the one before it");
    assert!(!second());
    hub.view_stopped();
    assert!(second());
}

#[test]
fn a_dark_run_gets_the_time_its_frames_need_not_a_flat_five_minutes() {
    // review R13: five frames of 60 s cannot finish in 300 s, so the run was cut off and a stack at that exposure never had a dark
    assert_eq!(job_limit("start_create_dark", 10_000), Duration::from_secs(300), "the usual case keeps the old limit");
    assert!(job_limit("start_create_dark", 60_000) >= Duration::from_secs(5 * 60 + 60), "{:?}", job_limit("start_create_dark", 60_000));
    assert!(job_limit("start_create_dark", 600_000) >= Duration::from_secs(5 * 600));
    assert_eq!(job_limit("start_auto_focuse", 600_000), Duration::from_secs(300), "other jobs keep it");
}

#[test]
fn a_stop_that_comes_before_the_direct_start_keeps_the_stack_from_starting() {
    // review R06: the stack that goes straight on (a master is there) never looked at a stop that came while it asked the wheel where it was
    let w = World { dark: true, continuous: false, answers_prepare: true, ..World::new() };
    let (stack, stock) = w.start("stop-direct");
    let hub = Arc::new(Hub::default());
    let sequence = Sequence { stack, stock, hub: hub.clone(), stops: hub.stops(), params: json!({"restart": true}), plan_cancels: None, dither: None };
    hub.view_stopped();
    sequence.run(false, false);
    assert!(w.started.lock().unwrap().is_empty(), "the stack started after the stop: {:?}", w.started.lock().unwrap());
}


/// Stock's hot-pixel run closes the wheel itself and puts it back where it was.
#[test]
fn a_hot_pixel_run_closes_the_wheel_around_the_job_and_puts_it_back() {
    let w = World { lp: true, ..World::new() };
    let (sock, addr) = w.start("hpc");
    let (hub, _lines) = hub();
    let request = json!({"id": 11, "method": "start_create_hpc"});
    let r: Value = serde_json::from_str(&hot_pixels(&request, &sock, &[], addr, &hub).expect("handled")[0]).unwrap();
    assert_eq!((r["code"].clone(), r["id"].clone(), r["method"].clone()), (json!(0), json!(11), json!("start_create_hpc")));
    settle(&hub);
    assert_eq!(w.log(), vec!["wheel 0", "start_create_hpc", "wheel 2"]);
}

#[test]
fn a_hot_pixel_run_whose_wheel_will_not_close_starts_no_job_and_says_so() {
    let w = World { wheel_stuck: true, ..World::new() };
    let (sock, addr) = w.start("hpc-stuck");
    let (hub, lines) = hub();
    hot_pixels(&json!({"id": 12, "method": "start_create_hpc"}), &sock, &[], addr, &hub).expect("handled");
    settle(&hub);
    assert_eq!(w.log(), vec!["wheel 0", "wheel 1"]);
    assert_eq!(seen(&lines), vec!["CreateHPC fail"]);
}

/// A fake `freestar-optics`: a wheel that is where it was last sent, and each request noted.
fn fake_optics(name: &str) -> (std::path::PathBuf, Arc<Mutex<Vec<String>>>) {
    let sock = std::env::temp_dir().join(format!("fs-optics-{name}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);
    let l = UnixListener::bind(&sock).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = seen.clone();
    let sock_name = name.to_owned();
    std::thread::spawn(move || {
        let (mut at, mut busy) = (1, sock_name.contains("busy"));
        for c in l.incoming().flatten() {
            let mut line = String::new();
            let _ = BufReader::new(&c).read_line(&mut line);
            let q: Value = serde_json::from_str(line.trim()).unwrap();
            s.lock().unwrap().push(format!("{} {}", q["method"].as_str().unwrap(), q["params"]));
            let reply = if q["method"] == "set_wheel_position" && std::mem::take(&mut busy) {
                json!({"code": 203})
            } else if q["method"] == "get_setting" {
                json!({"code": 0, "result": {"stack_lenhance": true}, "events": []})
            } else if q["method"] == "set_wheel_position" {
                at = q["params"][0].as_u64().unwrap();
                json!({"code": 0, "result": 0, "events": [{"Event": "WheelMove", "state": "start"}]})
            } else {
                json!({"code": 0, "result": at, "events": []})
            };
            writeln!(&c, "{reply}").unwrap();
        }
    });
    (sock, seen)
}

#[test]
fn the_wheel_is_moved_by_the_optics_daemon_and_its_events_reach_the_app() {
    let (sock, seen) = fake_optics("wheel");
    let hub = Arc::new(Hub::default());
    hub.optics.set(sock).unwrap();
    let client = Arc::new(Lines(Mutex::new(Vec::new())));
    let listener: Arc<dyn Listener> = client.clone();
    hub.add(Arc::downgrade(&listener));
    // stock at an address nothing answers on: it must not be asked
    assert!(wheel(&hub, "127.0.0.1:1".parse().unwrap(), 2));
    assert_eq!(*seen.lock().unwrap(), ["set_wheel_position [2]", "get_wheel_position {}"]);
    assert!(client.0.lock().unwrap().iter().any(|l| l.contains("\"Event\":\"WheelMove\"")));
}

#[test]
fn a_wheel_still_moving_is_waited_for() {
    let (sock, seen) = fake_optics("busy-wheel");
    let hub = Arc::new(Hub::default());
    hub.optics.set(sock).unwrap();
    assert!(wheel(&hub, "127.0.0.1:1".parse().unwrap(), 0));
    assert_eq!(seen.lock().unwrap().iter().filter(|r| r.starts_with("set_wheel_position")).count(), 2);
}

#[test]
fn the_light_pollution_filter_is_the_optics_daemons_and_stock_is_not_told() {
    let (sock, seen) = fake_optics("lp");
    let hub = Arc::new(Hub::default());
    hub.optics.set(sock).unwrap();
    let nobody = "127.0.0.1:1".parse().unwrap();
    assert_eq!(open_position(&hub, nobody), 2);
    set_lp(&hub, nobody, false);
    assert_eq!(seen.lock().unwrap().last().unwrap(), r#"set_setting {"stack_lenhance":false}"#);
}
