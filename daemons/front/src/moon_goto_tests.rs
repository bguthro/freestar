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
}

impl Sky {
    /// The Moon `off` degrees (along RA, of Dec) from where the almanac puts it for `now`.
    fn new(now: f64, off: (f64, f64), roll_deg: f64, mirror: bool) -> Sky {
        let home = moon::moved(freestar_sun::moon::topocentric(now, SITE.0, SITE.1), off.0, off.1);
        Sky { pos: Arc::new(Mutex::new((0.0, 0.0))), moon: home, roll_deg, mirror, gotos: Arc::default(), stop_after: None }
    }

    /// The disc as `find_disc` would report it from where the mount points.
    fn disc(&self) -> Value {
        let (ra, dec) = *self.pos.lock().unwrap();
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
        let (ra, dec) = *self.pos.lock().unwrap();
        (((self.moon.0 - ra) * 15.0 * dec.to_radians().cos()).powi(2) + (self.moon.1 - dec).powi(2)).sqrt()
    }

    fn daemon(&self, name: &str, reply: impl Fn(&str) -> Value + Send + 'static) -> PathBuf {
        let sock = std::env::temp_dir().join(format!("fs-moon-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).unwrap();
        std::thread::spawn(move || {
            for c in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let q: Value = serde_json::from_str(&line).unwrap();
                writeln!(&c, "{}", reply(q["method"].as_str().unwrap())).unwrap();
            }
        });
        sock
    }

    fn view(&self, name: &str) -> PathBuf {
        self.daemon(&format!("{name}-v"), |m| if m == "save_frame" { json!({"code": 0, "result": {"exposure_ms": 1}}) } else { json!({"code": 0, "result": 0, "events": []}) })
    }

    fn stack(&self, name: &str) -> PathBuf {
        let sky = self.clone();
        self.daemon(&format!("{name}-s"), move |m| match m {
            "get_stack_state" => json!({"code": 0, "result": {"stacking": false}}),
            "find_disc" => json!({"code": 0, "result": sky.disc()}),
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
    let (view, stack, mount) = (sky.view(name), sky.stack(name), sky.mount());
    let answer = begin_with(&moon_button(), &view, &stack, mount, &hub, &|| site, now);
    let t = Instant::now();
    while hub.initialising.load(Ordering::SeqCst) && answer.is_some() {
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
fn the_moon_button_slews_to_the_computed_moon_then_centres_the_disc() {
    for (n, (off, roll, mirror)) in [((0.7, -0.4), 30.0, false), ((-0.5, 0.9), 200.0, true), ((0.0, 0.0), 0.0, false)].into_iter().enumerate() {
        let now = a_safe_time();
        let (run, answer) = press(&format!("centre{n}"), now, Sky::new(now, off, roll, mirror), None, Some(SITE));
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
    assert_eq!(run.sky.gotos.lock().unwrap().len(), 1 + 16 + 1, "the slew, two rings of eight, and the way home");
    assert_eq!(run.end()["state"], "complete");
}

#[test]
fn a_stop_during_the_centring_sends_no_further_slew() {
    let now = a_safe_time();
    let (run, _) = press("stopped", now, Sky::new(now, (0.7, -0.4), 30.0, false), Some(3), Some(SITE));
    assert_eq!(run.sky.gotos.lock().unwrap().len(), 3, "nothing after the stop");
    assert_eq!(run.end()["state"], "cancel");
    assert!(!run.hub.goto_running.load(Ordering::SeqCst) && !run.hub.initialising.load(Ordering::SeqCst));
}

#[test]
fn without_a_site_the_moon_button_is_not_ours() {
    let now = a_safe_time();
    let (run, answer) = press("nosite", now, Sky::new(now, (0.0, 0.0), 0.0, false), None, None);
    assert!(answer.is_none(), "left to the view daemon, as before");
    assert!(run.sky.gotos.lock().unwrap().is_empty());
}
