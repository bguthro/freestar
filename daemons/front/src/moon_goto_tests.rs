// SPDX-License-Identifier: GPL-3.0-or-later
//! The Moon button on a simulated sky: the Moon is somewhere the computed place misses, and the picture is turned and maybe mirrored.
use super::tests::Lines;
use super::*;
use crate::moon;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixListener;
use std::sync::Mutex;

/// A made-up site.
const SITE: (f64, f64) = (40.0, -100.0);
const DISC_RADIUS_PX: f64 = 375.0;

#[derive(Clone)]
struct Sky {
    /// Where the mount points (RA hours, Dec degrees).
    pos: Arc<Mutex<(f64, f64)>>,
    moon: (f64, f64),
    roll_deg: f64,
    mirror: bool,
    gotos: Arc<Mutex<Vec<(f64, f64)>>>,
    /// After this many slews the app presses stop.
    stop_after: Option<(usize, Arc<Hub>)>,
    /// How far the sky is from where the mount thinks it points (RA hours, Dec degrees): the true pointing is `pos` plus this.
    err: Arc<Mutex<(f64, f64)>>,
    /// Whether a solve finds stars (a clear sky away from the Moon) and, if so, whether the app presses stop in the middle of it.
    stars: bool,
    stop_in_solve: bool,
    hub: Option<Arc<Hub>>,
    solves: Arc<Mutex<Vec<Value>>>,
    frames: Arc<Mutex<Vec<Value>>>,
    syncs: Arc<Mutex<Vec<(f64, f64)>>>,
    /// The disc is not seen after each of these many slews (a move that took it out of the picture).
    blind_after: Vec<usize>,
    /// No frame can be taken after this many slews; with `true` because the app pressed stop.
    no_frame: Option<(usize, bool)>,
}

impl Sky {
    /// The Moon `off` degrees (along RA, of Dec) from where the almanac puts it for `now`.
    fn new(now: f64, off: (f64, f64), roll_deg: f64, mirror: bool) -> Sky {
        let home = moon::moved(freestar_sun::moon::topocentric(now, SITE.0, SITE.1), off.0, off.1);
        Sky {
            pos: Arc::new(Mutex::new((0.0, 0.0))),
            moon: home,
            roll_deg,
            mirror,
            gotos: Arc::default(),
            stop_after: None,
            err: Arc::default(),
            stars: false,
            stop_in_solve: false,
            hub: None,
            solves: Arc::default(),
            frames: Default::default(),
            syncs: Arc::default(),
            blind_after: Vec::new(),
            no_frame: None,
        }
    }

    /// The mount's idea of where it points is `ra_hours` and `dec` off the sky, and a solve finds stars.
    fn out_by(self, ra_hours: f64, dec: f64) -> Sky {
        *self.err.lock().unwrap() = (ra_hours, dec);
        Sky { stars: true, ..self }
    }

    /// Where the camera really points.
    fn truth(&self) -> (f64, f64) {
        let (pos, err) = (*self.pos.lock().unwrap(), *self.err.lock().unwrap());
        ((pos.0 + err.0).rem_euclid(24.0), pos.1 + err.1)
    }

    /// The disc as `find_disc` would report it from where the mount points.
    fn disc(&self) -> Value {
        if self.blind_after.contains(&self.gotos.lock().unwrap().len()) {
            return json!({"found": false});
        }
        let (ra, dec) = self.truth();
        let (a, d) = ((self.moon.0 - ra) * 15.0 * dec.to_radians().cos(), self.moon.1 - dec);
        let (s, c) = (self.roll_deg.to_radians().sin() * 1500.0, self.roll_deg.to_radians().cos() * 1500.0);
        let (x, y) = (c * a - s * d, s * a + c * d);
        let (cx, cy) = (540.0 + if self.mirror { -x } else { x }, 960.0 + y);
        if (cx - 540.0).abs() > 540.0 + DISC_RADIUS_PX || (cy - 960.0).abs() > 960.0 + DISC_RADIUS_PX {
            return json!({"found": false});
        }
        let edge = cx < DISC_RADIUS_PX || cy < DISC_RADIUS_PX || 1080.0 - cx < DISC_RADIUS_PX || 1920.0 - cy < DISC_RADIUS_PX;
        json!({"found": true, "cx": cx, "cy": cy, "area": 400_000, "touches_edge": edge, "width": 1080, "height": 1920})
    }

    /// How far (degrees) the Moon is from the middle of the picture.
    fn miss(&self) -> f64 {
        let (ra, dec) = self.truth();
        (((self.moon.0 - ra) * 15.0 * dec.to_radians().cos()).powi(2) + (self.moon.1 - dec).powi(2)).sqrt()
    }

    fn daemon(&self, name: &str, reply: impl Fn(&str, &Value) -> Value + Send + 'static) -> PathBuf {
        let sock = std::env::temp_dir().join(format!("fs-moon-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).unwrap();
        std::thread::spawn(move || {
            for c in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let q: Value = serde_json::from_str(&line).unwrap();
                writeln!(&c, "{}", reply(q["method"].as_str().unwrap(), &q["params"])).unwrap();
            }
        });
        sock
    }

    fn view(&self, name: &str) -> PathBuf {
        let (frames, sky) = (self.frames.clone(), self.clone());
        self.daemon(&format!("{name}-v"), move |m, params| if m == "save_frame" {
            if let Some((_, stop)) = sky.no_frame.filter(|(n, _)| *n == sky.gotos.lock().unwrap().len()) {
                if let Some(hub) = sky.hub.as_ref().filter(|_| stop) {
                    hub.goto_cancels.fetch_add(1, Ordering::SeqCst);
                }
                return json!({"code": 207, "error": "no frame"});
            }
            frames.lock().unwrap().push(params.clone()); json!({"code": 0, "result": {"exposure_ms": 1}}) } else { json!({"code": 0, "result": 0, "events": []}) })
    }

    fn stack(&self, name: &str) -> PathBuf {
        let sky = self.clone();
        self.daemon(&format!("{name}-s"), move |m, params| match m {
            "get_stack_state" => json!({"code": 0, "result": {"stacking": false}}),
            "find_disc" => json!({"code": 0, "result": sky.disc()}),
            "solve_frame" => {
                sky.solves.lock().unwrap().push(params.clone());
                if let Some(hub) = sky.hub.as_ref().filter(|_| sky.stop_in_solve) {
                    hub.goto_cancels.fetch_add(1, Ordering::SeqCst);
                }
                if sky.stars {
                    let (ra, dec) = sky.truth();
                    json!({"code": 0, "result": {"ra": ra, "dec": dec}})
                } else {
                    json!({"code": 251, "error": "solve failed"})
                }
            }
            _ => json!({"code": 0, "result": 0, "events": []}),
        })
    }

    fn mount(&self) -> Mount {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mount = Mount(listener.local_addr().unwrap(), crate::mount::SLEW_LIMIT);
        let sky = self.clone();
        std::thread::spawn(move || {
            for c in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let q: Value = serde_json::from_str(line.trim()).unwrap();
                let result = match q["method"].as_str().unwrap() {
                    "scope_goto" => {
                        let to = (q["params"]["ra"].as_f64().unwrap(), q["params"]["dec"].as_f64().unwrap());
                        *sky.pos.lock().unwrap() = to;
                        let mut gotos = sky.gotos.lock().unwrap();
                        gotos.push(to);
                        if let Some((n, hub)) = &sky.stop_after {
                            if gotos.len() == *n {
                                hub.goto_cancels.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                        json!(0)
                    }
                    "scope_sync" => {
                        let to = (q["params"]["ra"].as_f64().unwrap(), q["params"]["dec"].as_f64().unwrap());
                        // the mount now believes it points at `to`; the sky did not move
                        let truth = sky.truth();
                        *sky.err.lock().unwrap() = (truth.0 - to.0, truth.1 - to.1);
                        *sky.pos.lock().unwrap() = to;
                        sky.syncs.lock().unwrap().push(to);
                        json!(0)
                    }
                    "scope_is_moving" => json!("none"),
                    _ => json!(0),
                };
                write!(&c, "{}\r\n", json!({"id": q["id"], "code": 0, "result": result})).unwrap();
            }
        });
        mount
    }
}

/// A moment when the almanac's Moon is far from the real Sun, so the tests do not depend on the phase.
fn a_safe_time() -> f64 {
    let sun = crate::sun::position(unix_now());
    (0..40)
        .map(|d| unix_now() + f64::from(d) * 86_400.0)
        .find(|&t| {
            let (ra, dec) = freestar_sun::moon::topocentric(t, SITE.0, SITE.1);
            crate::sun::separation((ra * 15.0, dec), sun) > 90.0
        })
        .unwrap()
}

fn moon_button() -> Value {
    json!({"id": 7, "method": "iscope_start_view", "params": {"mode": "solar_sys", "target_name": "Moon", "target_type": "moon", "lp_filter": false}})
}

struct Run {
    sky: Sky,
    hub: Arc<Hub>,
    lines: Arc<Lines>,
}

fn press(name: &str, now: f64, mut sky: Sky, stop_after: Option<usize>, site: Option<(f64, f64)>) -> (Run, Option<Vec<String>>) {
    let hub = Arc::new(Hub::default());
    let lines = Arc::new(Lines(Mutex::new(Vec::new())));
    let weak: std::sync::Weak<Lines> = Arc::downgrade(&lines);
    hub.add(weak);
    sky.stop_after = stop_after.map(|n| (n, hub.clone()));
    sky.hub = Some(hub.clone());
    let (view, stack, mount) = (sky.view(name), sky.stack(name), sky.mount());
    let answer = begin_with(&moon_button(), &view, &stack, mount, &hub, &|| site, now);
    let t = Instant::now();
    while hub.initializing.load(Ordering::SeqCst) && answer.is_some() {
        assert!(t.elapsed() < Duration::from_secs(30), "the goto never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(50));
    (Run { sky, hub, lines }, answer)
}

impl Run {
    fn end(&self) -> Value {
        let lines = self.lines.0.lock().unwrap();
        lines.iter().rev().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|e| e["Event"] == "AutoGoto" && e["page"].is_null()).unwrap()
    }
}

#[test]
fn the_moon_button_slews_to_the_computed_moon_then_centers_the_disc() {
    for (n, (off, roll, mirror)) in [((0.7, -0.4), 30.0, false), ((-0.5, 0.9), 200.0, true), ((0.0, 0.0), 0.0, false)].into_iter().enumerate() {
        let now = a_safe_time();
        let (run, answer) = press(&format!("center{n}"), now, Sky::new(now, off, roll, mirror), None, Some(SITE));
        assert_eq!(serde_json::from_str::<Value>(&answer.unwrap()[0]).unwrap()["code"], 0);
        let first = run.sky.gotos.lock().unwrap()[0];
        let home = freestar_sun::moon::topocentric(now, SITE.0, SITE.1);
        assert!((first.0 - home.0).abs() < 1e-9 && (first.1 - home.1).abs() < 1e-9, "the first slew goes to the computed place: {first:?} {home:?}");
        assert!(run.sky.miss() <= 0.06, "case {n}: the Moon is {} degrees from the middle", run.sky.miss());
        assert_eq!(run.end()["state"], "complete");
    }
}

#[test]
fn a_moon_nowhere_near_ends_where_it_was_computed_and_the_goto_still_completes() {
    let now = a_safe_time();
    let (run, _) = press("nowhere", now, Sky::new(now, (6.0, 0.0), 0.0, false), None, Some(SITE));
    let (last, home) = (*run.sky.gotos.lock().unwrap().last().unwrap(), freestar_sun::moon::topocentric(now, SITE.0, SITE.1));
    assert!((last.0 - home.0).abs() < 1e-9 && (last.1 - home.1).abs() < 1e-9, "it comes back to the computed place: {last:?}");
    assert_eq!(run.sky.gotos.lock().unwrap().len(), 1 + 16 + 1 + 1 + 1, "the slew, two rings of eight, the way home, the star field and the way home again");
    assert_eq!(run.sky.solves.lock().unwrap().len(), 1, "one solve, which found no stars");
    assert!(run.sky.syncs.lock().unwrap().is_empty(), "the mount is not synced to nothing");
    assert_eq!(run.end()["state"], "complete");
}

#[test]
fn a_stop_during_the_centering_sends_no_further_slew() {
    let now = a_safe_time();
    let (run, _) = press("stopped", now, Sky::new(now, (0.7, -0.4), 30.0, false), Some(3), Some(SITE));
    assert_eq!(run.sky.gotos.lock().unwrap().len(), 3, "nothing after the stop");
    assert_eq!(run.end()["state"], "cancel");
    assert!(!run.hub.goto_running.load(Ordering::SeqCst) && !run.hub.initializing.load(Ordering::SeqCst));
}

#[test]
fn without_a_site_the_moon_button_is_not_ours() {
    let now = a_safe_time();
    let (run, answer) = press("nosite", now, Sky::new(now, (0.0, 0.0), 0.0, false), None, None);
    assert!(answer.is_none(), "left to the view daemon, as before");
    assert!(run.sky.gotos.lock().unwrap().is_empty());
}

/// The index of the slew to the star field in a goto whose first search fails: the slew, two rings of eight, the way home, then the field.
const FIELD_SLEW: usize = 1 + 16 + 1 + 1;

#[test]
fn a_mount_that_is_out_is_synced_on_a_star_field_and_then_the_disc_is_found_and_centered() {
    let now = a_safe_time();
    // seven and a half degrees out in RA: far past the rings
    let (run, _) = press("recover", now, Sky::new(now, (0.4, -0.3), 30.0, false).out_by(0.5, 0.0), None, Some(SITE));
    assert_eq!(run.sky.syncs.lock().unwrap().len(), 1, "synced once");
    let solves = run.sky.solves.lock().unwrap();
    assert_eq!(solves.len(), 1);
    assert_eq!(solves[0]["wide"], true, "the whole sky, as a star goto's recovery does");
    // the star field's frame: the star view's gain (the Moon view's own shows no stars), and short enough for the camera to take
    let frames = run.sky.frames.lock().unwrap();
    let starry: Vec<_> = frames.iter().filter(|f| f["stars"] == true).collect();
    assert_eq!(starry.len(), 1, "{frames:?}");
    assert!(starry[0]["exposure_ms"].as_u64().unwrap() <= 3000, "{frames:?}");
    let hint = (solves[0]["ra"].as_f64().unwrap(), solves[0]["dec"].as_f64().unwrap());
    let moon = freestar_sun::moon::topocentric(now, SITE.0, SITE.1);
    assert!(freestar_sun::separation((hint.0 * 15.0, hint.1), (moon.0 * 15.0, moon.1)) >= moon::KEEP_FROM_MOON_DEG, "the star field is away from the Moon: {hint:?}");
    assert!(run.sky.miss() <= 0.06, "the Moon is {} degrees from the middle", run.sky.miss());
    assert_eq!(run.end()["state"], "complete");
}

#[test]
fn a_stop_on_the_way_to_the_star_field_sends_nothing_more() {
    let now = a_safe_time();
    let (run, _) = press("recover-stop-slew", now, Sky::new(now, (0.4, -0.3), 30.0, false).out_by(0.5, 0.0), Some(FIELD_SLEW), Some(SITE));
    assert_eq!(run.sky.gotos.lock().unwrap().len(), FIELD_SLEW);
    assert!(run.sky.solves.lock().unwrap().is_empty() && run.sky.syncs.lock().unwrap().is_empty());
    assert_eq!(run.end()["state"], "cancel");
    assert!(!run.hub.goto_running.load(Ordering::SeqCst) && !run.hub.initializing.load(Ordering::SeqCst));
}

#[test]
fn a_stop_during_the_star_solve_is_not_followed_by_a_sync_or_a_slew() {
    let now = a_safe_time();
    let mut sky = Sky::new(now, (0.4, -0.3), 30.0, false).out_by(0.5, 0.0);
    sky.stop_in_solve = true;
    let (run, _) = press("recover-stop-solve", now, sky, None, Some(SITE));
    assert_eq!(run.sky.gotos.lock().unwrap().len(), FIELD_SLEW, "no slew after the stop");
    assert!(run.sky.syncs.lock().unwrap().is_empty(), "no sync after the stop");
    assert_eq!(run.end()["state"], "cancel");
}

#[test]
fn the_recovery_runs_once_and_a_disc_that_is_still_not_there_ends_at_the_computed_place() {
    let now = a_safe_time();
    // the Moon is 20 degrees from where it is computed even once the mount is right: the finder, not the mount, is at fault
    let (run, _) = press("recover-once", now, Sky::new(now, (20.0, 0.0), 0.0, false).out_by(0.5, 0.0), None, Some(SITE));
    assert_eq!(run.sky.syncs.lock().unwrap().len(), 1);
    assert_eq!(run.sky.solves.lock().unwrap().len(), 1, "one recovery");
    let (last, home) = (*run.sky.gotos.lock().unwrap().last().unwrap(), freestar_sun::moon::topocentric(now, SITE.0, SITE.1));
    assert!((last.0 - home.0).abs() < 1e-9 && (last.1 - home.1).abs() < 1e-9, "it ends at the computed place: {last:?}");
    assert_eq!(run.sky.gotos.lock().unwrap().len(), FIELD_SLEW + 1 + 16 + 1, "the field, the way back, a second search and home");
    assert_eq!(run.end()["state"], "complete");
}

#[test]
fn a_move_that_loses_the_disc_is_taken_back_and_tried_again_smaller() {
    // seen on the unit: the first centering move overshot, the disc was gone, and the mount was left looking past it
    let now = a_safe_time();
    let mut sky = Sky::new(now, (0.2, -0.15), 30.0, false);
    // slews: the computed place, the two test moves, back, then the first correction, which is the one that sees nothing
    sky.blind_after = vec![5];
    let (run, _) = press("lost", now, sky, None, Some(SITE));
    let gotos = run.sky.gotos.lock().unwrap().clone();
    assert_eq!(gotos[5], gotos[0], "back to where the disc was seen: {gotos:?}");
    assert!(run.sky.miss() <= 0.06, "the Moon is {} degrees from the middle", run.sky.miss());
    assert_eq!(run.end()["state"], "complete");
}

#[test]
fn losing_the_disc_twice_still_centers_it() {
    // review: quarter moves never met the rule that a move must take 0.3 off the miss, so every second pass remapped
    let now = a_safe_time();
    let mut sky = Sky::new(now, (0.3, -0.5), 30.0, false);
    sky.blind_after = vec![5, 10];
    let (run, _) = press("lost-twice", now, sky, None, Some(SITE));
    assert!(run.sky.miss() <= 0.06, "the Moon is {} degrees from the middle", run.sky.miss());
}

#[test]
fn a_look_that_gets_no_frame_leaves_the_mount_where_the_disc_was_seen() {
    let now = a_safe_time();
    let mut sky = Sky::new(now, (0.2, -0.15), 30.0, false);
    // slews: the computed place, the two test moves, back, then the first correction, after which no frame comes
    sky.no_frame = Some((5, false));
    let (run, _) = press("no-frame", now, sky, None, Some(SITE));
    let gotos = run.sky.gotos.lock().unwrap().clone();
    assert_eq!(gotos.get(5), gotos.first(), "back to where the disc was seen: {gotos:?}");
}

#[test]
fn a_stop_during_a_look_ends_the_goto_as_canceled_not_complete() {
    let now = a_safe_time();
    let mut sky = Sky::new(now, (0.2, -0.15), 30.0, false);
    sky.no_frame = Some((5, true));
    let (run, _) = press("stop-in-look", now, sky, None, Some(SITE));
    assert_eq!(run.end()["state"], "cancel");
    assert_eq!(run.sky.gotos.lock().unwrap().len(), 5, "no slew after the stop");
}
