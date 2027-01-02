// SPDX-License-Identifier: GPL-3.0-or-later
//! A fake guider, view daemon and stack daemon that share one call log.
use super::*;
use crate::events::Listener;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::Mutex;

pub(crate) struct Lines(pub(crate) Mutex<Vec<String>>);
impl Listener for Lines {
    fn deliver(&self, line: &str) -> bool {
        self.0.lock().unwrap().push(line.to_string());
        true
    }
}

#[derive(Clone, Default)]
pub(crate) struct World {
    pub(crate) log: Arc<Mutex<Vec<String>>>,
    /// How far in Dec each solve finds the mount from the target, in turn (the last repeats); `None` in it does not solve.
    pub(crate) offsets: Arc<Mutex<Vec<Option<f64>>>>,
    /// How far in Dec a wide (whole-sky) solve finds the mount from the target; `None` does not solve.
    pub(crate) wide: Option<f64>,
    /// The mount's code for a goto (0 accepts).
    pub(crate) refuse: i64,
    /// The slew does not end by itself.
    pub(crate) hangs: Arc<AtomicBool>,
    pub(crate) stacking: bool,
    /// The stack daemon reports its stack as failed (the camera died).
    pub(crate) stack_failed: Arc<AtomicBool>,
    /// How many aborts the guider refuses before it takes one.
    pub(crate) abort_refusals: Arc<AtomicUsize>,
    /// How many parks the guider refuses before it takes one.
    pub(crate) park_refusals: Arc<AtomicUsize>,
    /// How long the front waits for a slew to end (0: the default).
    pub(crate) slew_limit: Duration,
    /// How many more looks find the mount moving after an abort (the guider clears its watch on its next poll).
    pub(crate) settling: Arc<AtomicUsize>,
    /// Looks an abort leaves the mount busy for (0: the usual 3); on the unit it clears backlash for about ten seconds.
    pub(crate) backlash: usize,
    /// A slew was sent while the mount was still busy: the real mount ignores it.
    pub(crate) ignored: Arc<AtomicBool>,
    /// How long the stack daemon takes to answer for its state.
    pub(crate) slow_state: Duration,
    /// The params of each `iscope_start_view` the view daemon was sent.
    pub(crate) view_starts: Arc<Mutex<Vec<Value>>>,
    /// The params of each `save_frame` the view daemon was sent.
    pub(crate) frame_asks: Arc<Mutex<Vec<Value>>>,
    /// How many looks find the mount still slewing after a goto is sent (0: it is there at once).
    pub(crate) slewing: Arc<AtomicUsize>,
}

/// Opposite the Sun, so it is never near it whenever the tests run.
pub(crate) fn far() -> (f64, f64) {
    let (ra, dec) = crate::sun::position(unix_now());
    ((ra + 180.0).rem_euclid(360.0) / 15.0, -dec)
}

impl World {
    pub(crate) fn solving(offsets: &[Option<f64>]) -> World {
        World { offsets: Arc::new(Mutex::new(offsets.to_vec())), ..World::default() }
    }

    pub(crate) fn daemon(&self, name: &str) -> PathBuf {
        let sock = std::env::temp_dir().join(format!("fs-goto-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).unwrap();
        let w = self.clone();
        std::thread::spawn(move || {
            for c in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let q: Value = serde_json::from_str(&line).unwrap();
                let m = q["method"].as_str().unwrap().to_string();
                if m != "get_stack_state" {
                    w.log.lock().unwrap().push(m.clone());
                }
                if m == "get_stack_state" {
                    std::thread::sleep(w.slow_state);
                }
                if m == "iscope_start_view" {
                    w.view_starts.lock().unwrap().push(q["params"].clone());
                }
                if m == "save_frame" {
                    w.frame_asks.lock().unwrap().push(q["params"].clone());
                }
                let r = match m.as_str() {
                    "get_stack_state" => json!({"code": 0, "result": {"stacking": w.stacking, "state": if w.stack_failed.load(Ordering::SeqCst) { "fail" } else { "working" }}}),
                    "save_frame" => json!({"code": 0, "result": {"exposure_ms": 500}}),
                    "solve_frame" if q["params"]["wide"] == true => match w.wide {
                        Some(off) => json!({"code": 0, "result": {"ra": q["params"]["ra"], "dec": q["params"]["dec"].as_f64().unwrap() + off}}),
                        None => json!({"code": 251, "error": "solve failed"}),
                    },
                    "solve_frame" => {
                        let mut o = w.offsets.lock().unwrap();
                        let off = if o.len() > 1 { o.remove(0) } else { o[0] };
                        match off {
                            Some(off) => json!({"code": 0, "result": {"ra": q["params"]["ra"], "dec": q["params"]["dec"].as_f64().unwrap() + off}}),
                            None => json!({"code": 251, "error": "solve failed"}),
                        }
                    }
                    _ => json!({"code": 0, "result": 0, "events": []}),
                };
                writeln!(&c, "{r}").unwrap();
            }
        });
        sock
    }

    pub(crate) fn mount(&self) -> Mount {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mount = Mount(listener.local_addr().unwrap(), if self.slew_limit.is_zero() { crate::mount::SLEW_LIMIT } else { self.slew_limit });
        let w = self.clone();
        std::thread::spawn(move || {
            for c in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let q: Value = serde_json::from_str(line.trim()).unwrap();
                let m = q["method"].as_str().unwrap().to_string();
                if m != "scope_is_moving" && m != "scope_get_ra_dec" {
                    w.log.lock().unwrap().push(m.clone());
                }
                let (code, result) = match m.as_str() {
                    "scope_goto" => {
                        if w.settling.load(Ordering::SeqCst) > 0 {
                            w.ignored.store(true, Ordering::SeqCst);
                        }
                        (w.refuse, json!(0))
                    }
                    "scope_is_moving" => {
                        let settling = w.settling.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok();
                        let slewing = w.count("scope_goto") > 0 && w.slewing.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok();
                        (0, json!(if settling || slewing || (w.hangs.load(Ordering::SeqCst) && w.count("scope_goto") > 0) { "ScopeGoto" } else { "none" }))
                    }
                    // on the way: two degrees of declination short of the target of `far()`
                    "scope_get_ra_dec" => (0, json!([far().0, far().1 - 2.0, 0.0])),
                    "scope_park" if w.park_refusals.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() => (203, json!(0)),
                    "scope_abort_slew" if w.abort_refusals.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() => (207, json!(0)),
                    "scope_abort_slew" => {
                        w.hangs.store(false, Ordering::SeqCst);
                        w.settling.store(if w.backlash == 0 { 3 } else { w.backlash }, Ordering::SeqCst);
                        (0, json!(0))
                    }
                    _ => (0, json!(0)),
                };
                // an event first: the reply is picked by id
                write!(&c, "{{\"Event\":\"ScopeGoto\"}}\r\n{}\r\n", json!({"id": q["id"], "code": code, "result": result})).unwrap();
            }
        });
        mount
    }

    pub(crate) fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    pub(crate) fn count(&self, method: &str) -> usize {
        self.log().iter().filter(|m| *m == method).count()
    }
}

pub(crate) struct Rig {
    pub(crate) world: World,
    pub(crate) view: PathBuf,
    pub(crate) stack: PathBuf,
    pub(crate) mount: Mount,
    pub(crate) hub: Arc<Hub>,
    pub(crate) lines: Arc<Lines>,
}

pub(crate) fn rig(world: World, name: &str) -> Rig {
    let (view, stack, mount) = (world.daemon(&format!("{name}-v")), world.daemon(&format!("{name}-s")), world.mount());
    let hub = Arc::new(Hub::default());
    let lines = Arc::new(Lines(Mutex::new(Vec::new())));
    let weak: std::sync::Weak<Lines> = Arc::downgrade(&lines);
    hub.add(weak);
    Rig { world, view, stack, mount, hub, lines }
}

fn goto_to(ra: f64, dec: f64) -> Value {
    json!({"id": 7, "method": "iscope_start_view", "params": {"mode": "star", "target_ra_dec": [ra, dec], "target_name": "T"}})
}

impl Rig {
    fn begin(&self, request: &Value) -> Option<Value> {
        begin(request, &self.view, &self.stack, self.mount, &self.hub).map(|l| serde_json::from_str(&l[0]).unwrap())
    }

    fn go(&self) -> Value {
        let (ra, dec) = far();
        self.begin(&goto_to(ra, dec)).unwrap()
    }

    pub(crate) fn settle(&self) {
        let t = Instant::now();
        while self.hub.initializing.load(Ordering::SeqCst) {
            assert!(t.elapsed() < Duration::from_secs(20), "the goto never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        // the end is told just after the job lets go
        std::thread::sleep(Duration::from_millis(50));
    }

    pub(crate) fn until_slewing(&self) {
        let t = Instant::now();
        while self.world.count("scope_goto") == 0 {
            assert!(t.elapsed() < Duration::from_secs(20), "no slew");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The last overall `AutoGoto` event.
    pub(crate) fn end(&self) -> Value {
        let lines = self.lines.0.lock().unwrap();
        lines.iter().rev().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|e| e["Event"] == "AutoGoto" && e["page"].is_null()).unwrap()
    }
}

#[test]
fn a_goto_solves_on_2_second_frames_as_stock_does() {
    // the view's own 0.5 s frames carry a handful of stars in haze or moonlight; stock's goto solves on 2 s ones (`Exposure-AutoGoto`)
    let r = rig(World::solving(&[Some(0.5), Some(0.02)]), "solveexposure");
    assert_eq!(r.go()["code"], 0);
    r.settle();
    let asks = r.world.frame_asks.lock().unwrap().clone();
    assert_eq!(asks.len(), 2, "{asks:?}");
    assert!(asks.iter().all(|a| a["exposure_ms"] == 2000), "{asks:?}");
}

#[test]
fn a_goto_slews_then_centers() {
    let r = rig(World::solving(&[Some(0.5), Some(0.02)]), "center");
    assert_eq!(r.go()["code"], 0);
    r.settle();
    assert_eq!(r.world.log(), ["iscope_start_view", "scope_goto", "save_frame", "solve_frame", "scope_sync", "scope_goto", "save_frame", "solve_frame"]);
    let end = r.end();
    assert_eq!((end["state"].clone(), end["count"].clone()), (json!("complete"), json!(2)), "{end}");
}

/// Stock sends `ScopeGoto working` about once a second through a slew, with where the mount is (`cur_ra_dec`) and how far it has to go
/// (`dist_deg`); the app draws the pointing from them (seen missing on a unit, 2026-12-24: nothing moved on the app's chart).
#[test]
fn a_slew_reports_where_the_mount_is_about_once_a_second() {
    // 12 looks 200 ms apart: the slew takes about 2.4 s
    let w = World { slewing: Arc::new(AtomicUsize::new(12)), ..World::solving(&[Some(0.02)]) };
    let r = rig(w, "slewreport");
    assert_eq!(r.go()["code"], 0);
    r.settle();
    let lines = r.lines.0.lock().unwrap().clone();
    let events: Vec<Value> = lines.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|e| e["Event"] == "ScopeGoto").collect();
    let working: Vec<&Value> = events.iter().filter(|e| e["state"] == "working" && !e["cur_ra_dec"].is_null()).collect();
    assert!((1..=3).contains(&working.len()), "about one a second over 2.4 s: {events:?}");
    let (ra, dec) = far();
    let e = working[0];
    assert_eq!(e["route"], json!(["View", "AutoGoto"]));
    // (the fake's place follows the Sun's, which moves a little between the two readings of it)
    assert!((e["cur_ra_dec"][0].as_f64().unwrap() - ra).abs() < 1e-3 && (e["cur_ra_dec"][1].as_f64().unwrap() - (dec - 2.0)).abs() < 1e-3, "{e}");
    assert!((e["dist_deg"].as_f64().unwrap() - 2.0).abs() < 1e-3, "two degrees to go: {e}");
    // the one that ends the slew comes after them
    let last = events.iter().rposition(|e| e["state"] == "complete").unwrap();
    assert!(events.iter().position(|e| e["state"] == "working" && !e["cur_ra_dec"].is_null()).unwrap() < last);
}

/// A slew that is over at the first look says nothing on the way, and the mount is not asked where it is.
#[test]
fn a_slew_that_ends_at_once_sends_no_progress() {
    let r = rig(World::solving(&[Some(0.02)]), "noslewreport");
    assert_eq!(r.go()["code"], 0);
    r.settle();
    let lines = r.lines.0.lock().unwrap().clone();
    assert!(!lines.iter().any(|l| l.contains("\"working\"") && l.contains("ScopeGoto") && l.contains("cur_ra_dec")), "{lines:?}");
}

/// The app asks `iscope_match_target_name` (no params) just before it starts a stack and titles the picture from the answer
/// (seen on a unit, 2026-12-24: answered 103, the title read "Unknown Target"). We match nothing: both names are the target's.
#[test]
fn the_target_name_asked_before_a_stack_is_the_one_the_view_was_started_with() {
    let hub = Hub::default();
    let ask = json!({"id": 31, "method": "iscope_match_target_name"});
    let reply = |hub: &Hub| -> Value { serde_json::from_str(&match_target_name(&ask, hub).unwrap()[0]).unwrap() };
    let none = reply(&hub);
    assert_eq!((none["code"].clone(), none["id"].clone()), (json!(0), json!(31)));
    assert_eq!(none["result"], json!({"original_name": "Unknown", "matched_name": "Unknown", "changed": false}), "no target yet: stock's literal");
    hub.remember_target(&json!({"method": "iscope_start_view", "params": {"mode": "star", "target_name": "M 37", "target_ra_dec": [5.87, 32.5]}}));
    assert_eq!(reply(&hub)["result"], json!({"original_name": "M 37", "matched_name": "M 37", "changed": false}));
    assert!(match_target_name(&json!({"id": 1, "method": "iscope_start_stack"}), &hub).is_none(), "nothing else is answered here");
}

#[test]
fn three_corrections_and_no_more() {
    let r = rig(World::solving(&[Some(0.5)]), "three");
    r.go();
    r.settle();
    assert_eq!((r.world.count("scope_goto"), r.world.count("scope_sync")), (4, 3));
    assert_eq!((r.end()["state"].clone(), r.end()["code"].clone()), (json!("fail"), json!(251)));
}

#[test]
fn a_target_near_the_sun_moves_nothing() {
    let r = rig(World::solving(&[Some(0.0)]), "sun");
    let (ra, dec) = crate::sun::position(unix_now());
    assert_eq!(r.begin(&goto_to(ra / 15.0, dec)).unwrap()["code"], 207);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(r.world.log(), Vec::<String>::new());
}

#[test]
fn without_a_solve_the_slew_stands_and_the_app_is_told() {
    let r = rig(World::solving(&[None]), "nosolve");
    r.go();
    r.settle();
    // the wide solve is asked once too, and does not solve either
    assert_eq!(r.world.log(), ["iscope_start_view", "scope_goto", "save_frame", "solve_frame", "save_frame", "solve_frame"], "no sync, no stop of the view");
    assert_eq!((r.end()["state"].clone(), r.end()["code"].clone()), (json!("fail"), json!(251)));
}

#[test]
fn a_wrong_solve_is_not_synced() {
    let r = rig(World::solving(&[Some(20.0)]), "wrong");
    r.go();
    r.settle();
    assert_eq!(r.world.count("scope_sync"), 0);
    assert_eq!(r.end()["state"], "fail");
    // a solve that is not believed is not reported as a good one
    let lines = r.lines.0.lock().unwrap();
    let solves: Vec<Value> = lines.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|e| e["Event"] == "PlateSolve").collect();
    assert!(solves.iter().all(|e| e["state"] != "complete") && solves.iter().any(|e| e["state"] == "fail" && e["code"] == 251), "{solves:?}");
}

#[test]
fn stop_aborts_the_slew_and_nothing_follows() {
    let world = World::solving(&[Some(0.5)]);
    world.hangs.store(true, Ordering::SeqCst);
    let r = rig(world, "stop");
    r.go();
    r.until_slewing();
    let stopped = stop(&json!({"id": 8, "method": "iscope_stop_view", "params": {"stage": "AutoGoto"}}), r.mount, &r.hub).expect("answered here");
    assert_eq!(serde_json::from_str::<Value>(&stopped[0]).unwrap()["code"], 0);
    r.settle();
    assert_eq!((r.world.count("scope_abort_slew"), r.world.count("scope_goto"), r.world.count("iscope_stop_view")), (1, 1, 0));
    assert_eq!(r.end()["state"], "cancel");
}

#[test]
fn a_stop_of_the_whole_view_aborts_and_is_left_to_the_view() {
    let world = World::solving(&[Some(0.5)]);
    world.hangs.store(true, Ordering::SeqCst);
    let r = rig(world, "stopall");
    r.go();
    r.until_slewing();
    assert!(stop(&json!({"id": 8, "method": "iscope_stop_view"}), r.mount, &r.hub).is_none());
    r.settle();
    assert_eq!((r.world.count("scope_abort_slew"), r.world.count("scope_goto")), (1, 1));
}

#[test]
fn a_park_or_abort_from_the_app_ends_the_goto() {
    for method in ["scope_park", "scope_abort_slew"] {
        let world = World::solving(&[Some(0.5)]);
        world.hangs.store(true, Ordering::SeqCst);
        let r = rig(world, method);
        r.go();
        r.until_slewing();
        interrupted(&r.hub, r.mount, &json!({"id": 9, "method": method}).to_string());
        r.settle();
        // the guider refuses a park while the slew runs, so it is stopped and waited out first; an abort does that itself
        let aborts = usize::from(method == "scope_park");
        assert_eq!((r.world.count("scope_goto"), r.world.count("scope_abort_slew")), (1, aborts), "{method}");
        assert_eq!(r.end()["state"], "cancel");
    }
}

#[test]
fn a_second_goto_is_busy_and_so_is_one_over_a_stack() {
    let world = World::solving(&[Some(0.0)]);
    world.hangs.store(true, Ordering::SeqCst);
    let r = rig(world, "busy");
    r.go();
    r.until_slewing();
    assert_eq!(r.go()["code"], 203);
    r.world.hangs.store(false, Ordering::SeqCst);
    r.settle();
    assert_eq!(r.end()["state"], "complete");
    let stacking = rig(World { stacking: true, ..World::solving(&[Some(0.0)]) }, "stacking");
    assert_eq!(stacking.go()["code"], 203);
    assert_eq!(stacking.world.log(), Vec::<String>::new());
}

#[test]
fn a_start_without_a_target_is_not_a_goto() {
    let r = rig(World::solving(&[Some(0.0)]), "none");
    assert!(r.begin(&goto_to(-1.0, -1.0)).is_none());
    assert!(r.begin(&json!({"id": 1, "method": "iscope_start_view", "params": {"mode": "star"}})).is_none());
}

#[test]
fn a_refused_slew_reports_the_guiders_code() {
    let r = rig(World { refuse: 270, ..World::solving(&[Some(0.0)]) }, "below");
    r.go();
    r.settle();
    assert_eq!((r.end()["state"].clone(), r.end()["code"].clone()), (json!("fail"), json!(270)));
}

#[test]
fn a_view_stop_the_job_sees_first_still_aborts_the_slew() {
    let world = World::solving(&[Some(0.5)]);
    world.hangs.store(true, Ordering::SeqCst);
    let r = rig(world, "stopfirst");
    r.go();
    r.until_slewing();
    // the front counts the stop before it asks for the goto to end, and its own stops of the view (before a stack or dark) only count
    r.hub.view_stopped();
    r.settle();
    assert_eq!((r.world.count("scope_abort_slew"), r.world.count("scope_goto")), (1, 1));
}

#[test]
fn a_park_is_let_through_only_when_the_mount_is_idle() {
    let world = World::solving(&[Some(0.5)]);
    world.hangs.store(true, Ordering::SeqCst);
    let r = rig(world, "parkidle");
    r.go();
    r.until_slewing();
    interrupted(&r.hub, r.mount, r#"{"id":9,"method":"scope_park"}"#);
    assert!(!r.world.hangs.load(Ordering::SeqCst), "the slew was not stopped");
    assert_eq!(r.world.settling.load(Ordering::SeqCst), 0, "the park would be refused");
    r.settle();
}

#[test]
fn a_park_while_the_goto_is_still_starting_stops_it_before_it_slews() {
    let r = rig(World { slow_state: Duration::from_millis(300), ..World::solving(&[Some(0.0)]) }, "early");
    std::thread::scope(|s| {
        let start = s.spawn(|| r.go());
        std::thread::sleep(Duration::from_millis(100));
        interrupted(&r.hub, r.mount, r#"{"id":9,"method":"scope_park"}"#);
        start.join().unwrap();
    });
    r.settle();
    assert_eq!(r.world.count("scope_goto"), 0);
    assert_eq!(r.end()["state"], "cancel");
}

#[test]
fn a_request_for_the_camera_is_busy_and_leaves_the_goto_alone() {
    let hub = Hub::default();
    let items = vec![(PathBuf::from("stack"), json!({"id": 5, "method": "iscope_start_stack"}))];
    let prelude = vec![(PathBuf::from("view"), json!({"method": "iscope_stop_view"}))];
    assert!(busy(&hub, &items, &prelude).is_none(), "no goto");
    hub.goto_running.store(true, Ordering::SeqCst);
    let lines = busy(&hub, &items, &prelude).expect("refused here");
    let reply: Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!((reply["code"].clone(), reply["id"].clone()), (json!(203), json!(5)));
    assert!(busy(&hub, &items, &[]).is_none(), "a request that does not take the camera goes on");
}

#[test]
fn a_park_waits_out_a_long_backlash_clearing() {
    let world = World { backlash: 40, ..World::solving(&[Some(0.5)]) };
    world.hangs.store(true, Ordering::SeqCst);
    let r = rig(world, "backlash");
    r.go();
    r.until_slewing();
    interrupted(&r.hub, r.mount, r#"{"id":9,"method":"scope_park"}"#);
    assert_eq!(r.world.settling.load(Ordering::SeqCst), 0, "the mount would ignore the park");
    r.settle();
}

#[test]
fn a_goto_right_after_a_stop_waits_for_the_mount() {
    let r = rig(World::solving(&[Some(0.0)]), "after");
    r.world.settling.store(5, Ordering::SeqCst);
    r.go();
    r.settle();
    assert!(!r.world.ignored.load(Ordering::SeqCst), "slewed while the mount was busy");
    assert_eq!((r.world.count("scope_goto"), r.end()["state"].clone()), (1, json!("complete")));
}

#[test]
fn a_stop_after_the_goto_has_ended_still_sends_what_the_app_waits_for() {
    let r = rig(World::solving(&[None]), "ended");
    r.go();
    r.settle();
    let lines = stop(&json!({"id": 8, "method": "iscope_stop_view", "params": {"stage": "AutoGoto"}}), r.mount, &r.hub).expect("answered here");
    let v: Vec<Value> = lines.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(v[0]["code"], 0);
    let events: Vec<_> = v[1..].iter().map(|e| (e["Event"].clone(), e["state"].clone(), e["page"].clone())).collect();
    assert_eq!(events, [(json!("AutoGoto"), json!("fail"), json!("preview")), (json!("AutoGoto"), json!("cancel"), Value::Null), (json!("ContinuousExposure"), json!("working"), Value::Null)]);
    assert_eq!(v[1]["code"], 253);
    assert_eq!(r.world.count("scope_abort_slew"), 0);
}

impl Rig {
    /// The last event told.
    fn last(&self) -> (Value, Value) {
        let e: Value = serde_json::from_str(self.lines.0.lock().unwrap().last().unwrap()).unwrap();
        (e["Event"].clone(), e["state"].clone())
    }
}

#[test]
fn a_goto_that_ends_leaves_the_app_in_the_continuous_exposure() {
    let exposing = (json!("ContinuousExposure"), json!("working"));
    for (name, offsets) in [("expok", Some(0.0)), ("expfail", None)] {
        let r = rig(World::solving(&[offsets]), name);
        r.go();
        r.settle();
        assert_eq!(r.last(), exposing, "{name}");
    }
    let world = World::solving(&[Some(0.5)]);
    world.hangs.store(true, Ordering::SeqCst);
    let r = rig(world, "expstop");
    r.go();
    r.until_slewing();
    stop(&json!({"id": 8, "method": "iscope_stop_view", "params": {"stage": "AutoGoto"}}), r.mount, &r.hub);
    r.settle();
    assert_eq!(r.last(), exposing);
}

#[test]
fn a_goto_ended_with_the_view_does_not_say_the_view_is_exposing() {
    let world = World::solving(&[Some(0.5)]);
    world.hangs.store(true, Ordering::SeqCst);
    let r = rig(world, "expview");
    r.go();
    r.until_slewing();
    r.hub.view_stopped();
    r.settle();
    assert_eq!(r.last(), (json!("AutoGoto"), json!("cancel")));
}

#[test]
fn a_stop_of_the_goto_alone_is_not_a_stop_of_the_view() {
    assert!(!stops_the_view(&json!({"method": "iscope_stop_view", "params": {"stage": "AutoGoto"}})));
    assert!(stops_the_view(&json!({"method": "iscope_stop_view"})));
    assert!(stops_the_view(&json!({"method": "iscope_stop_view", "params": {"stage": "Stack"}})));
    assert!(!stops_the_view(&json!({"method": "iscope_start_view"})));
    // review R06: a stop of the stack while its dark or focus runs was answered 0 by stackd, which does nothing then, and the opening steps
    // never saw it: the stack started when the dark ended
    assert!(stops_the_view(&json!({"method": "iscope_stop_stack"})));
}

#[test]
fn a_slew_that_overruns_is_aborted() {
    let world = World { slew_limit: Duration::from_millis(400), ..World::solving(&[Some(0.0)]) };
    world.hangs.store(true, Ordering::SeqCst);
    let r = rig(world, "overrun");
    r.go();
    r.settle();
    assert_eq!(r.world.count("scope_abort_slew"), 1);
    assert_eq!(r.end()["state"], "fail");
}

#[test]
fn an_abort_the_guider_refuses_is_asked_again() {
    let world = World::solving(&[Some(0.5)]);
    world.hangs.store(true, Ordering::SeqCst);
    world.abort_refusals.store(1, Ordering::SeqCst);
    let r = rig(world, "retry");
    r.go();
    r.until_slewing();
    stop(&json!({"id": 8, "method": "iscope_stop_view", "params": {"stage": "AutoGoto"}}), r.mount, &r.hub);
    r.settle();
    assert_eq!(r.world.count("scope_abort_slew"), 2);
    assert!(!r.world.hangs.load(Ordering::SeqCst), "the slew was never stopped");
}

#[test]
fn a_park_in_a_batch_is_seen_by_a_running_goto() {
    let world = World::solving(&[Some(0.5)]);
    world.hangs.store(true, Ordering::SeqCst);
    let r = rig(world, "batch");
    r.go();
    r.until_slewing();
    interrupted(&r.hub, r.mount, r#"[{"id":1,"method":"test_connection"},{"id":2,"method":"scope_park"}]"#);
    r.settle();
    assert_eq!((r.world.count("scope_goto"), r.end()["state"].clone()), (1, json!("cancel")));
}

#[test]
fn solves_that_each_pull_the_mount_a_little_cannot_add_up_to_a_long_way() {
    let r = rig(World::solving(&[Some(3.0)]), "drift");
    r.go();
    r.settle();
    // 3 degrees is believed once; a second 3 would have moved the mount 6 degrees by syncs
    assert_eq!(r.world.count("scope_sync"), 1);
    assert_eq!((r.end()["state"].clone(), r.end()["code"].clone()), (json!("fail"), json!(251)));
}

impl Rig {
    fn go_blocking(&self, ra: f64, dec: f64, outside: Box<dyn Fn() -> bool + Send>) -> Outcome {
        go(&json!({"mode": "star", "target_ra_dec": [ra, dec], "target_name": "T"}), &self.view, &self.stack, self.mount, &self.hub, outside)
    }
}

#[test]
fn go_returns_centered_on_a_clean_solve() {
    let r = rig(World::solving(&[Some(0.0)]), "go-center");
    let (ra, dec) = far();
    assert!(matches!(r.go_blocking(ra, dec, Box::new(|| false)), Outcome::Centered));
    assert!(!r.hub.goto_running.load(Ordering::SeqCst) && !r.hub.initializing.load(Ordering::SeqCst));
    assert_eq!(r.end()["state"], "complete");
    // the view is not announced as running again: a plan stacks next
    assert!(!r.lines.0.lock().unwrap().iter().any(|l| l.contains("ContinuousExposure")));
}

#[test]
fn go_near_the_sun_fails_207_without_a_slew() {
    let r = rig(World::solving(&[Some(0.0)]), "go-sun");
    let (ra, dec) = crate::sun::position(unix_now());
    assert!(matches!(r.go_blocking(ra / 15.0, dec, Box::new(|| false)), Outcome::Failed(207)));
    assert_eq!(r.world.count("scope_goto"), 0);
}

#[test]
fn go_ended_from_outside_aborts_the_slew() {
    let world = World::solving(&[Some(0.0)]);
    world.hangs.store(true, Ordering::SeqCst);
    let r = rig(world, "go-outside");
    let (ra, dec) = far();
    let world = r.world.clone();
    let outside: Box<dyn Fn() -> bool + Send> = Box::new(move || world.count("scope_goto") > 0);
    assert!(matches!(r.go_blocking(ra, dec, outside), Outcome::Canceled));
    assert_eq!(r.world.count("scope_abort_slew"), 1);
}

#[test]
fn go_while_stacking_fails_203() {
    let r = rig(World { stacking: true, ..World::solving(&[Some(0.0)]) }, "go-stacking");
    let (ra, dec) = far();
    assert!(matches!(r.go_blocking(ra, dec, Box::new(|| false)), Outcome::Failed(203)));
    assert_eq!(r.world.count("scope_goto"), 0);
}

fn wide_world(offsets: &[Option<f64>], wide: Option<f64>) -> World {
    World { wide, ..World::solving(offsets) }
}

#[test]
fn a_solve_that_fails_gets_one_wide_solve_then_a_sync_and_a_second_goto() {
    // the mount is far from where it thinks it is: the hinted solve finds nothing, the wide one finds the truth, 40 degrees away
    let r = rig(wide_world(&[None, Some(0.02)], Some(40.0)), "wide-none");
    r.go();
    r.settle();
    assert_eq!(
        r.world.log(),
        ["iscope_start_view", "scope_goto", "save_frame", "solve_frame", "save_frame", "solve_frame", "scope_sync", "scope_goto", "save_frame", "solve_frame"]
    );
    let end = r.end();
    assert_eq!((end["state"].clone(), end["count"].clone()), (json!("complete"), json!(2)), "{end}");
    let lines = r.lines.0.lock().unwrap();
    let events: Vec<Value> = lines.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).collect();
    assert!(events.iter().any(|e| e["Event"] == "AutoGotoStep" && e["state"] == "fail" && e["code"] == 251), "stock reports the failed step");
}

#[test]
fn a_solve_far_from_the_target_gets_the_wide_solve_too() {
    let r = rig(wide_world(&[Some(20.0), Some(0.02)], Some(20.0)), "wide-far");
    r.go();
    r.settle();
    assert_eq!((r.world.count("scope_sync"), r.world.count("scope_goto")), (1, 2));
    assert_eq!(r.end()["state"], "complete");
}

#[test]
fn the_wide_solve_is_tried_once_per_goto() {
    // after the sync the hinted solve still finds nothing: no second wide solve, no second far sync
    let r = rig(wide_world(&[None], Some(40.0)), "wide-once");
    r.go();
    r.settle();
    assert_eq!(r.world.count("scope_sync"), 1);
    assert_eq!(r.world.log().iter().filter(|m| *m == "solve_frame").count(), 3, "a hinted, a wide, a hinted solve");
    assert_eq!((r.end()["state"].clone(), r.end()["code"].clone()), (json!("fail"), json!(251)));
}

#[test]
fn a_wide_solve_that_does_not_solve_leaves_the_mount_alone() {
    let r = rig(wide_world(&[Some(20.0)], None), "wide-fails");
    r.go();
    r.settle();
    assert_eq!((r.world.count("scope_sync"), r.world.count("scope_goto")), (0, 1));
    assert_eq!(r.end()["state"], "fail");
}

fn moon_to(ra: f64, dec: f64, kind: &str) -> Value {
    json!({"id": 7, "method": "iscope_start_view", "params": {"mode": "solar_sys", "target_type": kind, "target_name": "Moon", "target_ra_dec": [ra, dec], "lp_filter": false}})
}

/// The events of the Moon sequence as `Event state` (the overall `AutoGoto` only when it ends).
fn moon_events(r: &Rig) -> Vec<String> {
    let lines = r.lines.0.lock().unwrap();
    lines
        .iter()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|e| {
            let name = e["Event"].as_str().unwrap_or("");
            (matches!(name, "ScopeGoto" | "PlateSolve") && e["page"].is_null())
                || matches!(name, "AutoGotoStep" | "AutoFocus")
                || (name == "AutoGoto" && e["page"].is_null() && e["state"] == "complete")
        })
        .map(|e| format!("{} {}", e["Event"].as_str().unwrap(), e["state"].as_str().unwrap_or("")))
        .collect()
}

#[test]
fn a_moon_goto_slews_twice_and_never_solves() {
    let r = rig(World::solving(&[Some(0.0)]), "moon-slews");
    let (ra, dec) = far();
    assert_eq!(r.begin(&moon_to(ra, dec, "moon")).unwrap()["code"], 0);
    r.settle();
    assert_eq!(r.world.log(), ["iscope_start_view", "scope_goto", "scope_goto"]);
    assert_eq!(r.end()["state"], "complete");
}

#[test]
fn a_moon_goto_sends_stocks_events_in_order() {
    let r = rig(World::solving(&[Some(0.0)]), "moon-events");
    let (ra, dec) = far();
    r.begin(&moon_to(ra, dec, "moon"));
    r.settle();
    assert_eq!(
        moon_events(&r),
        ["ScopeGoto complete", "PlateSolve working", "PlateSolve fail", "AutoGotoStep fail", "ScopeGoto complete", "PlateSolve working", "PlateSolve complete", "AutoGoto complete", "AutoFocus fail"]
    );
}

#[test]
fn the_moon_focus_event_names_the_middle_of_the_1080_by_1920_picture() {
    let r = rig(World::solving(&[Some(0.0)]), "moon-focus-center");
    let (ra, dec) = far();
    r.begin(&moon_to(ra, dec, "moon"));
    r.settle();
    let lines = r.lines.0.lock().unwrap();
    let focus = lines.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|e| e["Event"] == "AutoFocus").unwrap();
    assert_eq!(focus["center_xy"], json!([540, 960]), "the app draws its focus box here; stock sends this for that picture");
}

#[test]
fn a_moon_view_starts_in_solar_sys_mode_and_the_view_event_says_so() {
    let r = rig(World::solving(&[Some(0.0)]), "moon-view");
    let (ra, dec) = far();
    r.begin(&moon_to(ra, dec, "moon"));
    r.settle();
    assert_eq!(*r.world.view_starts.lock().unwrap(), vec![json!({"mode": "solar_sys", "target_type": "moon"})]);
    let lines = r.lines.0.lock().unwrap();
    let view = lines.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|e| e["Event"] == "View" && e["state"] == "working").unwrap();
    assert_eq!((view["mode"].clone(), view["target_type"].clone()), (json!("solar_sys"), json!("moon")), "{view}");
}

#[test]
fn a_moon_near_the_sun_is_refused() {
    let r = rig(World::solving(&[Some(0.0)]), "moon-sun");
    let (ra, dec) = crate::sun::position(unix_now());
    assert_eq!(r.begin(&moon_to(ra / 15.0, dec, "moon")).unwrap()["code"], 207);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(r.world.log(), Vec::<String>::new());
}

#[test]
fn a_planet_answers_207_and_moves_nothing() {
    let r = rig(World::solving(&[Some(0.0)]), "planet");
    let (ra, dec) = far();
    assert_eq!(r.begin(&moon_to(ra, dec, "jupiter")).unwrap()["code"], 207);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(r.world.log(), Vec::<String>::new());
}

#[test]
fn a_moon_while_stacking_is_busy() {
    let r = rig(World { stacking: true, ..World::solving(&[Some(0.0)]) }, "moon-busy");
    let (ra, dec) = far();
    assert_eq!(r.begin(&moon_to(ra, dec, "moon")).unwrap()["code"], 203);
}

#[test]
fn a_stop_during_a_moon_slew_releases_the_claim() {
    let world = World::solving(&[Some(0.0)]);
    world.hangs.store(true, Ordering::SeqCst);
    let r = rig(world, "moon-stop");
    let (ra, dec) = far();
    r.begin(&moon_to(ra, dec, "moon"));
    r.until_slewing();
    stop(&json!({"id": 8, "method": "iscope_stop_view", "params": {"stage": "AutoGoto"}}), r.mount, &r.hub).expect("answered here");
    r.settle();
    assert!(!r.hub.goto_running.load(Ordering::SeqCst) && !r.hub.initializing.load(Ordering::SeqCst));
    assert_eq!(r.end()["state"], "cancel");
}

#[test]
fn a_stack_daemon_that_does_not_answer_in_time_is_taken_to_be_stacking_not_idle() {
    // review R05: a timed-out state read counted as "not stacking", so a goto took the camera from a stack that was running
    let r = rig(World { slow_state: crate::backend::CALL_TIMEOUT + Duration::from_secs(1), ..World::solving(&[Some(0.0)]) }, "slow-claim");
    let (ra, dec) = far();
    assert_eq!(claim((ra, dec), &r.stack, &r.hub), Err(203));
    assert!(!r.hub.goto_running.load(Ordering::SeqCst), "the claim was taken");
    // and a stack daemon that is not there at all is idle
    assert!(!maybe_stacking(&std::env::temp_dir().join("fs-nobody-home.sock")));
}


#[test]
fn a_park_refused_while_the_mount_clears_an_abort_is_asked_again() {
    // review: a plan that parks right after a slew was aborted got 203 and left the arm open
    let world = World::solving(&[Some(0.0)]);
    world.park_refusals.store(3, Ordering::SeqCst);
    world.mount().park();
    assert_eq!(world.count("scope_park"), 4);
}

#[test]
fn the_apps_solve_is_answered_from_our_frame() {
    // stock has no camera under the hand-over, so its own solve always failed (D113)
    let r = rig(World::solving(&[Some(0.5)]), "appsolve");
    let ask = |m: &str| solve_request(&json!({"id": 3, "method": m}), &r.view, &r.stack, r.mount, &r.hub).map(|l| serde_json::from_str::<Value>(&l[0]).unwrap());
    assert!(ask("get_solve_result").is_none(), "nothing of ours yet: stock answers");
    assert_eq!(ask("start_solve").unwrap()["code"], 0);
    let end = r.solve_end();
    assert_eq!((end["state"].clone(), end["page"].clone()), (json!("complete"), json!("preview")), "{end}");
    let (ra, dec) = (far().0, far().1 - 2.0); // where the fake mount says it is, the hint
    let got = ask("get_solve_result").unwrap();
    let at = |i: usize| got["result"]["ra_dec"][i].as_f64().unwrap();
    assert!(got["code"] == 0 && (at(0) - ra).abs() < 1e-6 && (at(1) - (dec + 0.5)).abs() < 1e-6, "{got}"); // `far` moves with the clock
    assert_eq!(end["result"], got["result"]);
    assert_eq!(r.world.count("scope_goto") + r.world.count("scope_sync"), 0, "a solve moves and changes nothing");
}

#[test]
fn a_solve_that_finds_nothing_says_so_and_keeps_no_result() {
    let r = rig(World::solving(&[None]), "appsolvefail");
    let ask = |m: &str| solve_request(&json!({"id": 3, "method": m}), &r.view, &r.stack, r.mount, &r.hub).map(|l| serde_json::from_str::<Value>(&l[0]).unwrap());
    assert_eq!(ask("start_solve").unwrap()["code"], 0);
    let end = r.solve_end();
    assert_eq!((end["state"].clone(), end["code"].clone(), end["error"].clone()), (json!("fail"), json!(251), json!("solve failed")), "{end}");
    let got = ask("get_solve_result").unwrap();
    assert_eq!((got["code"].clone(), got["error"].clone()), (json!(215), json!("no solve data")), "{got}");
}

impl Rig {
    /// The `PlateSolve` event that ends the app's solve.
    fn solve_end(&self) -> Value {
        let t = Instant::now();
        loop {
            let lines = self.lines.0.lock().unwrap().clone();
            let end = lines.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|e| e["Event"] == "PlateSolve" && ["complete", "fail"].contains(&e["state"].as_str().unwrap_or("")));
            if let Some(e) = end {
                return e;
            }
            assert!(t.elapsed() < Duration::from_secs(10), "the solve never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
