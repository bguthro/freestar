// SPDX-License-Identifier: GPL-3.0-or-later
//! A wedge with a wrong axis behind a fake guider, view daemon and stack daemon: the camera sees what a telescope fixed to the ground
//! would, so the whole run from the app's request to its events is exercised. The site is made up.
use super::*;
use crate::events::Listener;
use crate::goto::tests::Lines;
use crate::polar_math::{alt_az, dir, rotate, tests::turned};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixListener;
use std::sync::Mutex;

const SITE: Site = (45.0, 10.0);
/// The axis: 0.8 degrees east of the pole and 0.5 below it.
const AZ: f64 = 0.8;
const ALT: f64 = -0.5;

struct Wedge {
    axis: Dir,
    telescope: Frame,
    log: Vec<String>,
    solves: u32,
    /// Every solve from this one on fails.
    blind_from: u32,
    alt_az: bool,
    tracking: bool,
    /// A move never ends.
    hangs: bool,
    /// The view daemon gives no frame.
    dead_view: bool,
    /// The mount's idea of where it points is wrong: only a whole-sky solve works until it is synced.
    unsynced: bool,
}

/// The place of date (hours, degrees) and roll that a camera with this frame would be solved to now.
fn solved(f: Frame) -> (f64, f64, f64) {
    let now = unix_now();
    let sky = |d: Dir| {
        let (alt, az) = alt_az(d);
        let (alt, az, lat) = (alt.to_radians(), az.to_radians(), SITE.0.to_radians());
        // refraction is a few arcseconds this high; the test's tolerances cover it
        let dec = (lat.sin() * alt.sin() + lat.cos() * alt.cos() * az.cos()).asin();
        let ha = (-az.sin() * alt.cos()).atan2(alt.sin() * lat.cos() - alt.cos() * lat.sin() * az.cos());
        ((freestar_sun::sidereal_hours(now, SITE.1) - ha.to_degrees() / 15.0).rem_euclid(24.0), dec.to_degrees())
    };
    let (ra, dec) = sky(f[0]);
    let step = 0.01_f64.to_radians();
    let (ra2, dec2) = sky([0, 1, 2].map(|i| f[0][i] * step.cos() + f[1][i] * step.sin()));
    let east = ((ra2 - ra + 12.0).rem_euclid(24.0) - 12.0) * 15.0 * dec.to_radians().cos();
    (ra, dec, (-(dec2 - dec)).atan2(-east).to_degrees())
}

#[derive(Clone)]
struct World(Arc<Mutex<Wedge>>);

impl World {
    fn new() -> World {
        let axis = dir(SITE.0 + ALT, AZ);
        let b = dir(75.0, 250.0);
        let x = dir(0.0, 340.0);
        let third = [b[1] * x[2] - b[2] * x[1], b[2] * x[0] - b[0] * x[2], b[0] * x[1] - b[1] * x[0]];
        World(Arc::new(Mutex::new(Wedge { axis, telescope: [b, x, third], log: vec![], solves: 0, blind_from: u32::MAX, alt_az: false, tracking: true, hangs: false, dead_view: false, unsynced: false })))
    }

    fn wedge(&self) -> std::sync::MutexGuard<'_, Wedge> {
        self.0.lock().unwrap()
    }

    fn turn_knobs(&self, az: f64, alt: f64) {
        let mut w = self.wedge();
        let was = w.axis;
        w.telescope = w.telescope.map(|v| turned(v, was, az, alt));
        w.axis = turned(was, was, az, alt);
    }

    fn daemon(&self, name: &str) -> PathBuf {
        let sock = std::env::temp_dir().join(format!("fs-pa-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).unwrap();
        let w = self.clone();
        std::thread::spawn(move || {
            for c in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let q: Value = serde_json::from_str(&line).unwrap();
                let m = q["method"].as_str().unwrap().to_string();
                let mut wedge = w.wedge();
                if m != "get_stack_state" {
                    wedge.log.push(m.clone());
                }
                let r = match m.as_str() {
                    "save_frame" if wedge.dead_view => json!({"code": 207, "error": "fail to operate"}),
                    "save_frame" => json!({"code": 0, "result": {"exposure_ms": 2000}}),
                    "solve_frame" => {
                        wedge.solves += 1;
                        if wedge.solves >= wedge.blind_from || (wedge.unsynced && q["params"]["wide"] != true) {
                            json!({"code": 251, "error": "solve failed"})
                        } else {
                            let (ra, dec, roll) = solved(wedge.telescope);
                            json!({"code": 0, "result": {"ra": ra, "dec": dec, "roll": roll}})
                        }
                    }
                    _ => json!({"code": 0, "result": {"stacking": false}, "events": []}),
                };
                drop(wedge);
                writeln!(&c, "{r}").unwrap();
            }
        });
        sock
    }

    fn mount(&self) -> Mount {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mount = Mount(listener.local_addr().unwrap(), Duration::from_secs(5));
        let w = self.clone();
        std::thread::spawn(move || {
            for c in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let q: Value = serde_json::from_str(line.trim()).unwrap();
                let m = q["method"].as_str().unwrap().to_string();
                let mut wedge = w.wedge();
                if m != "scope_is_moving" && m != "scope_get_ra_dec" {
                    wedge.log.push(m.clone());
                }
                if m == "scope_move_left_by_angle" {
                    let degree = q["params"]["degree"].as_f64().unwrap();
                    let axis = wedge.axis;
                    // the mount overshoots what it is asked, as stock's did, and a positive angle turns it westward (seen on a unit,
                    // 2026-12-28): a right-handed turn about the axis is eastward
                    wedge.telescope = wedge.telescope.map(|v| rotate(v, axis, -degree * 1.2));
                }
                if m == "scope_sync" {
                    wedge.unsynced = false;
                }
                if m == "scope_set_track_state" {
                    wedge.tracking = q["params"].as_bool().unwrap();
                }
                let result = match m.as_str() {
                    "scope_is_moving" => json!(if wedge.hangs && wedge.log.iter().any(|m| m == "scope_goto") { "ScopeGoto" } else { "none" }),
                    "scope_get_mode" => json!(if wedge.alt_az { "alt_az" } else { "eq" }),
                    "scope_get_track_state" => json!(wedge.tracking),
                    "scope_get_ra_dec" => {
                        let (ra, dec, _) = solved(wedge.telescope);
                        json!([ra, dec, 0.0])
                    }
                    _ => json!(0),
                };
                drop(wedge);
                writeln!(&c, "{}", json!({"id": q["id"], "code": 0, "result": result})).unwrap();
            }
        });
        mount
    }
}

struct Rig {
    world: World,
    hub: Arc<Hub>,
    lines: Arc<Lines>,
    view: PathBuf,
    stack: PathBuf,
    mount: Mount,
}

fn rig(name: &str) -> Rig {
    let world = World::new();
    let (hub, lines) = (Arc::new(Hub::default()), Arc::new(Lines(Mutex::new(vec![]))));
    let listener: Arc<dyn Listener> = lines.clone();
    hub.add(Arc::downgrade(&listener));
    let (view, stack, mount) = (world.daemon(&format!("v{name}")), world.daemon(&format!("s{name}")), world.mount());
    Rig { world, hub, lines, view, stack, mount }
}

impl Rig {
    fn ask(&self, params: Value) -> Value {
        let request = json!({"id": 7, "method": "start_polar_align", "params": params});
        let site = || Some(SITE);
        let lines = begin_with(&request, &self.view, &self.stack, self.mount, &self.hub, &site, Duration::from_millis(1)).expect("ours");
        serde_json::from_str(&lines[0]).unwrap()
    }

    fn events(&self, name: &str) -> Vec<Value> {
        self.lines.0.lock().unwrap().iter().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|v| v["Event"] == name).collect()
    }

    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < end, "timed out waiting for {what}: {:?}", self.lines.0.lock().unwrap());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn last_error(&self) -> Option<(f64, f64)> {
        let e = self.events("EqModePA").into_iter().rfind(|e| e["state"] == "complete")?;
        Some((e["x"].as_f64()?, e["y"].as_f64()?))
    }

    fn reads(&self, az: f64, alt: f64) -> bool {
        // stock's x runs the other way from azimuth
        self.last_error().is_some_and(|(x, y)| (x + az).abs() < 0.02 && (y - alt).abs() < 0.02)
    }

    fn stop(&self) {
        let lines = stop(&json!({"id": 8, "method": "stop_polar_align"}), self.mount, &self.hub);
        assert_eq!(serde_json::from_str::<Value>(&lines[0]).unwrap()["code"], 0);
        self.until("the run to end", || !self.hub.polar_running.load(Ordering::SeqCst));
    }
}

#[test]
fn a_run_reports_the_stages_then_the_error_and_follows_the_knobs() {
    let r = rig("run");
    assert_eq!(r.ask(json!({"restart": true, "dec_pos_index": 3}))["code"], 0);
    r.until("the first error", || r.reads(AZ, ALT));
    let stages: Vec<(String, u64)> = r.events("3PPA").iter().map(|e| (e["state"].as_str().unwrap().to_owned(), e["state_code"].as_u64().unwrap())).collect();
    let want = [("start", 1), ("move1", 5), ("delay1", 6), ("move2", 10), ("delay2", 11), ("calc3", 14)];
    assert_eq!(stages, want.map(|(s, c)| (s.to_owned(), c)));
    let result = &r.events("3PPA")[5]["pa_error"];
    assert!((result["x"].as_f64().unwrap() + AZ).abs() < 0.02 && (result["y_arcsec"].as_f64().unwrap() - ALT * 3600.0).abs() < 72.0, "{result}");
    assert!(r.hub.goto_running.load(Ordering::SeqCst), "the camera is held while it adjusts");
    r.world.turn_knobs(-0.8, 0.5);
    r.until("the knobs to be seen", || r.reads(0.0, 0.0));
    r.stop();
    let log = r.world.wedge().log.clone();
    let at = |m: &str| log.iter().position(|x| x == m).unwrap_or_else(|| panic!("no {m}: {log:?}"));
    assert!(at("scope_goto") < at("scope_set_track_state") && at("scope_set_track_state") < at("save_frame"), "{log:?}");
    assert_eq!(log.iter().filter(|m| *m == "scope_move_left_by_angle").count(), 2);
    assert!(!r.hub.goto_running.load(Ordering::SeqCst));
}

#[test]
fn the_two_turns_are_eastward_as_stocks_are() {
    // seen on a unit, 2026-12-28: the run turned westward, where stock turns east across the meridian
    let r = rig("east");
    let before = solved(r.world.wedge().telescope).0;
    assert_eq!(r.ask(json!({"restart": true, "dec_pos_index": 3}))["code"], 0);
    r.until("the first error", || r.last_error().is_some());
    let turned = ((solved(r.world.wedge().telescope).0 - before + 12.0).rem_euclid(24.0) - 12.0) * 15.0;
    r.stop();
    assert!(turned > 30.0, "right ascension grows eastward: it went {turned} degrees");
}

#[test]
fn a_recheck_without_restart_ends_the_adjustment_with_one_fresh_reading() {
    let r = rig("recheck");
    r.ask(json!({"restart": true}));
    r.until("the first error", || r.reads(AZ, ALT));
    r.world.turn_knobs(-0.5, 0.0);
    assert_eq!(r.ask(json!({"restart": false}))["code"], 0);
    r.until("the run to end", || !r.hub.polar_running.load(Ordering::SeqCst));
    let last = r.events("3PPA").pop().unwrap();
    assert_eq!((last["state"].as_str(), last["state_code"].as_u64()), (Some("calc4"), Some(17)));
    assert!(r.reads(AZ - 0.5, ALT), "{:?}", r.last_error());
    // and again after it has ended: one more reading, without moving the mount
    r.world.turn_knobs(-0.3, 0.0);
    let moves = r.world.wedge().log.iter().filter(|m| m.starts_with("scope_move") || *m == "scope_goto").count();
    assert_eq!(r.ask(json!({"restart": false}))["code"], 0);
    r.until("the second reading", || r.reads(0.0, ALT));
    r.until("it to end", || !r.hub.polar_running.load(Ordering::SeqCst));
    assert_eq!(r.world.wedge().log.iter().filter(|m| m.starts_with("scope_move") || *m == "scope_goto").count(), moves);
}

#[test]
fn a_sky_that_does_not_solve_ends_the_run_with_251() {
    let r = rig("blind");
    r.world.wedge().blind_from = 1;
    r.ask(json!({"restart": true}));
    r.until("the failure", || r.events("EqModePA").iter().any(|e| e["state"] == "fail"));
    let fail = r.events("EqModePA").pop().unwrap();
    assert_eq!((fail["code"].as_i64(), fail["error"].as_str()), (Some(251), Some("solve failed")));
    assert!(r.events("3PPA").iter().any(|e| e["retry_cnt"].as_u64() > Some(0)));
    r.until("the camera to be free", || !r.hub.goto_running.load(Ordering::SeqCst));
}

#[test]
fn a_stop_from_elsewhere_ends_it_quietly_and_a_second_start_is_busy() {
    let r = rig("stop");
    r.ask(json!({"restart": true}));
    assert_eq!(r.ask(json!({"restart": true}))["code"], 203, "one at a time");
    r.until("the first error", || r.reads(AZ, ALT));
    // the app stops the view: the run lets go of the camera
    r.hub.view_stopped();
    r.until("the run to end", || !r.hub.polar_running.load(Ordering::SeqCst));
    assert!(!r.events("EqModePA").iter().any(|e| e["state"] == "fail"));
}

#[test]
fn the_one_star_form_is_left_to_stock() {
    let r = rig("onestar");
    let request = json!({"id": 1, "method": "start_polar_align", "params": {"restart": true, "is_one_star": true}});
    assert!(begin_with(&request, &r.view, &r.stack, r.mount, &r.hub, &|| Some(SITE), Duration::ZERO).is_none());
    assert!(begin_with(&json!({"id": 1, "method": "get_view_state"}), &r.view, &r.stack, r.mount, &r.hub, &|| Some(SITE), Duration::ZERO).is_none());
}

#[test]
fn a_view_stop_during_a_move_stops_the_motor() {
    let r = rig("abort");
    r.world.wedge().hangs = true;
    r.ask(json!({"restart": true}));
    r.until("the goto", || r.world.wedge().log.iter().any(|m| m == "scope_goto"));
    r.hub.view_stopped();
    r.until("the run to end", || !r.hub.polar_running.load(Ordering::SeqCst));
    assert!(r.world.wedge().log.iter().any(|m| m == "scope_abort_slew"), "{:?}", r.world.wedge().log);
}

#[test]
fn a_recheck_with_nothing_measured_and_a_running_plan_move_nothing() {
    let r = rig("refused");
    assert_eq!(r.ask(json!({"restart": false}))["code"], 207);
    r.hub.plan_running.store(true, Ordering::SeqCst);
    assert_eq!(r.ask(json!({"restart": true}))["code"], 203);
    assert!(r.world.wedge().log.is_empty(), "{:?}", r.world.wedge().log);
}

#[test]
fn an_alt_azimuth_mount_is_not_slewed() {
    let r = rig("altaz");
    r.world.wedge().alt_az = true;
    r.ask(json!({"restart": true}));
    r.until("the failure", || r.events("EqModePA").iter().any(|e| e["state"] == "fail" && e["code"] == 207));
    assert!(!r.world.wedge().log.iter().any(|m| m == "scope_goto"));
}

#[test]
fn a_stop_from_the_alignment_screen_closes_the_view_we_opened() {
    let r = rig("closes");
    r.ask(json!({"restart": true}));
    r.until("the first error", || r.reads(AZ, ALT));
    r.stop();
    assert!(r.world.wedge().log.iter().any(|m| m == "iscope_stop_view"));
}

#[test]
fn a_dead_view_ends_the_adjustment() {
    let r = rig("dead");
    r.ask(json!({"restart": true}));
    r.until("the first error", || r.reads(AZ, ALT));
    r.world.wedge().dead_view = true;
    r.until("the failure", || r.events("EqModePA").iter().any(|e| e["state"] == "fail" && e["code"] == 207));
}

#[test]
fn a_mount_left_tracking_gives_no_live_figure() {
    let r = rig("tracking");
    r.ask(json!({"restart": true}));
    r.until("the first error", || r.reads(AZ, ALT));
    r.world.wedge().tracking = true;
    r.until("a figure to be withheld", || r.events("EqModePA").last().is_some_and(|e| e["state"] == "working"));
    r.stop();
}

#[test]
fn a_mount_that_does_not_know_where_it_points_is_synced_from_a_whole_sky_solve() {
    let r = rig("unsynced");
    r.world.wedge().unsynced = true;
    r.ask(json!({"restart": true}));
    r.until("the first error", || r.reads(AZ, ALT));
    assert!(r.world.wedge().log.iter().any(|m| m == "scope_sync"));
    r.stop();
}

#[test]
fn a_stop_tells_the_app_at_once_and_nothing_follows_it() {
    let r = rig("cancel");
    r.ask(json!({"restart": true}));
    r.until("the first error", || r.reads(AZ, ALT));
    let lines = stop(&json!({"id": 8, "method": "stop_polar_align"}), r.mount, &r.hub);
    assert_eq!(serde_json::from_str::<Value>(&lines[0]).unwrap()["code"], 0);
    assert_eq!(r.events("EqModePA").last().unwrap()["state"], "cancel", "not left to the run thread, which may be in a long solve");
    r.until("the run to end", || !r.hub.polar_running.load(Ordering::SeqCst));
    assert_eq!(r.events("EqModePA").last().unwrap()["state"], "cancel");
}

/// The app's cancel button sends `pause_polar_align`, not stop (recorded 2026-12-27).
#[test]
fn a_pause_ends_the_run_and_says_so() {
    let r = rig("pause");
    r.ask(json!({"restart": true}));
    r.until("the first error", || r.reads(AZ, ALT));
    let lines = stop(&json!({"id": 8, "method": "pause_polar_align"}), r.mount, &r.hub);
    assert_eq!(serde_json::from_str::<Value>(&lines[0]).unwrap()["code"], 0);
    let stage = r.events("3PPA").pop().unwrap();
    assert_eq!((stage["paused"].as_bool(), stage["state"].as_str(), stage["state_code"].as_u64()), (Some(true), Some("calc3"), Some(14)));
    assert_eq!(r.events("EqModePA").pop().unwrap()["state"], "cancel");
    r.until("the run to end", || !r.hub.polar_running.load(Ordering::SeqCst));
}
