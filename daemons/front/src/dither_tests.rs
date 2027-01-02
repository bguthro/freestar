// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use serde_json::json;
use std::cell::{Cell, RefCell};

#[test]
fn the_apps_setting_is_read_and_a_setting_that_asks_for_nothing_is_not() {
    let s = settings(&json!({"stack_dither": {"pix": 50, "interval": 3, "enable": true}})).expect("on");
    assert_eq!((s.pix, s.interval), (50.0, 3));
    assert!(settings(&json!({"stack_dither": {"pix": 50, "interval": 3, "enable": false}})).is_none(), "off");
    assert!(settings(&json!({"stack_dither": {"pix": 0, "interval": 3, "enable": true}})).is_none(), "no distance");
    assert!(settings(&json!({"stack_dither": {"pix": 50, "interval": 0, "enable": true}})).is_none(), "no interval");
    assert!(settings(&json!({"stack_dither": {"pix": "x", "interval": 3, "enable": true}})).is_none(), "not a number");
    assert!(settings(&json!({"stack_lenhance": true})).is_none(), "no member");
}

#[test]
fn the_pattern_stays_within_the_distance_and_does_not_repeat_soon() {
    let pts: Vec<(f64, f64)> = (0..24).map(|n| point(n, 50.0)).collect();
    assert_eq!(pts[0], (0.0, 0.0), "the pattern starts on the target");
    for p in &pts {
        assert!(p.0.hypot(p.1) <= 50.0 + 1e-9, "{p:?}");
    }
    for (i, a) in pts.iter().enumerate() {
        for b in &pts[i + 1..] {
            assert!((a.0 - b.0).hypot(a.1 - b.1) > 1.0, "{a:?} {b:?}");
        }
    }
}

struct Rig {
    stacked: RefCell<Vec<Option<u64>>>,
    moves: RefCell<Vec<(f64, f64)>>,
    move_works: bool,
    /// The most pixels per axis one step can go (the guider clamps a move).
    reach: f64,
    cancel_after: Cell<usize>,
    polls: Cell<usize>,
}

fn rig(stacked: Vec<Option<u64>>) -> Rig {
    Rig { stacked: RefCell::new(stacked), moves: RefCell::new(Vec::new()), move_works: true, reach: f64::INFINITY, cancel_after: Cell::new(usize::MAX), polls: Cell::new(0) }
}

fn go(r: &Rig, s: Settings) {
    let stacked = || {
        r.polls.set(r.polls.get() + 1);
        let mut v = r.stacked.borrow_mut();
        if v.is_empty() { None } else { v.remove(0) }
    };
    let step = |dx: f64, dy: f64| {
        let done = (dx.clamp(-r.reach, r.reach), dy.clamp(-r.reach, r.reach));
        r.moves.borrow_mut().push(done);
        r.move_works.then_some(done)
    };
    let canceled = || r.polls.get() > r.cancel_after.get();
    run(s, &stacked, &step, &canceled, Duration::ZERO);
}

#[test]
fn it_moves_after_every_interval_of_good_frames_and_not_between() {
    let r = rig([0, 1, 2, 3, 3, 4, 5, 6, 7].map(Some).to_vec());
    go(&r, Settings { pix: 50.0, interval: 3 });
    let moves = r.moves.borrow();
    assert_eq!(moves.len(), 2, "at frame 3 and at frame 6: {moves:?}");
    let (a, b) = (point(1, 50.0), point(2, 50.0));
    assert_eq!(moves[0], a);
    assert_eq!(moves[1], (b.0 - a.0, b.1 - a.1), "from point to point");
}

#[test]
fn it_ends_when_the_stack_has_ended_and_when_told_to_stop() {
    let r = rig(vec![Some(1), None, None, None, None, None, Some(9)]);
    go(&r, Settings { pix: 50.0, interval: 3 });
    assert!(r.moves.borrow().is_empty(), "the stack ended; the later frame is another run's");
    assert_eq!(r.polls.get(), 6);
    let r = rig((0..100).map(Some).collect());
    r.cancel_after.set(10);
    go(&r, Settings { pix: 50.0, interval: 3 });
    assert!((1..=3).contains(&r.moves.borrow().len()), "stopped after ten looks");
}

#[test]
fn a_stack_that_starts_over_counts_from_its_new_start_and_a_move_that_fails_is_not_retried_at_once() {
    let r = rig([5, 6, 1, 2, 3, 4].map(Some).to_vec());
    go(&r, Settings { pix: 50.0, interval: 3 });
    assert_eq!(r.moves.borrow().len(), 1, "one, at frame 4: three good frames after the new stack's first");
    let mut r = rig([0, 3, 3, 3].map(Some).to_vec());
    r.move_works = false;
    go(&r, Settings { pix: 50.0, interval: 3 });
    assert_eq!(r.moves.borrow().len(), 1, "the next try waits for the next interval");
}

#[test]
fn a_step_the_mount_cannot_take_whole_is_made_up_in_the_next_ones_so_the_stack_does_not_walk_off() {
    let r = rig((0..400).map(Some).collect());
    let r = Rig { reach: 4.0, ..r };
    go(&r, Settings { pix: 50.0, interval: 1 });
    let (mut x, mut y) = (0.0, 0.0);
    for (dx, dy) in r.moves.borrow().iter() {
        x += dx;
        y += dy;
        assert!(x.abs() <= 50.0 + 1e-9 && y.abs() <= 50.0 + 1e-9, "walked off to {x}, {y}");
    }
    assert!(r.moves.borrow().len() > 300, "a step that is cut short is not a step that is dropped");
}

#[test]
fn a_step_that_comes_due_as_the_stop_arrives_is_not_taken() {
    let r = rig([0, 3].map(Some).to_vec());
    r.cancel_after.set(1);
    go(&r, Settings { pix: 50.0, interval: 3 });
    assert!(r.moves.borrow().is_empty(), "the stop came while the count was being read");
}

#[test]
fn a_stack_that_answers_again_after_a_few_missed_looks_is_still_the_same_run() {
    let r = rig([Some(1), None, None, None, None, Some(1), None, None, None, None, Some(4)].to_vec());
    go(&r, Settings { pix: 50.0, interval: 3 });
    assert_eq!(r.moves.borrow().len(), 1, "four missed looks twice over are not five in a row");
}

#[test]
fn an_interval_as_large_as_a_count_can_go_never_comes_due_and_does_not_overflow() {
    let r = rig([5, 6, 7].map(Some).to_vec());
    go(&r, Settings { pix: 50.0, interval: u64::MAX });
    assert!(r.moves.borrow().is_empty());
}

#[test]
fn a_step_can_go_as_far_as_the_guiders_clamp_allows_at_the_altitude() {
    // the guider scales x by 1/cos(altitude) (factor 10 from 85 degrees up) and then clamps both axes to 16 speed units
    let (x, y) = reach(0.1, 0.0);
    assert!((x - 150.0).abs() < 1e-9 && (y - 150.0).abs() < 1e-9, "{x} {y}");
    let (x, y) = reach(0.1, 60.0);
    assert!((x - 75.0).abs() < 1e-6 && (y - 150.0).abs() < 1e-9, "{x} {y}");
    let (x, _) = reach(0.1, -60.0);
    assert!((x - 75.0).abs() < 1e-6, "below the horizon the same: {x}");
    let (x, _) = reach(0.1, 89.0);
    assert!((x - 15.0).abs() < 1e-9, "the factor stops at 10: {x}");
}

#[test]
fn a_move_is_the_pixels_times_the_calibration_and_none_without_one() {
    assert_eq!(speed((10.0, -4.0), 0.5), Some([5.0, -2.0]));
    assert_eq!(speed((10.0, -4.0), 0.0), None, "not calibrated: the mount is not moved");
    assert_eq!(speed((10.0, -4.0), f64::NAN), None);
}

/// The moves `take_up` makes when the field moves by `shifts` (pixels from where it was) after each of them.
fn take(dy: f64, shifts: &[Option<f64>]) -> (bool, Vec<f64>) {
    let moves = RefCell::new(Vec::new());
    let moved = take_up(
        dy,
        f64::INFINITY,
        (10.0, 10.0),
        &|v| {
            moves.borrow_mut().push(v);
            true
        },
        &|| shifts.get(moves.borrow().len() - 1).copied().flatten().map(|d| (10.0, 10.0 + d)),
    );
    (moved, moves.into_inner())
}

#[test]
fn a_declination_step_that_moved_the_sky_is_not_pushed_again() {
    assert_eq!(take(40.0, &[Some(38.0)]), (true, vec![40.0]));
    assert_eq!(take(-40.0, &[Some(25.0)]), (true, vec![-40.0]), "part of it is moving");
}

#[test]
fn a_declination_step_lost_in_the_play_is_pushed_the_same_way_until_the_sky_moves() {
    assert_eq!(take(-40.0, &[Some(1.0), Some(2.0), Some(50.0)]), (true, vec![-40.0, -PUSH_PX, -PUSH_PX]));
}

#[test]
fn the_pushes_end_after_a_few_and_when_the_field_cannot_be_seen() {
    let (moved, moves) = take(40.0, &[Some(0.0); 20]);
    assert!(moved && moves.len() == 1 + PUSHES, "{moves:?}");
    assert_eq!(take(40.0, &[None, Some(0.0)]), (true, vec![40.0]), "no new frame: nothing is known, so nothing is pushed");
}

#[test]
fn a_push_is_cut_to_the_mounts_reach_and_a_move_that_fails_ends_it() {
    let moves = RefCell::new(Vec::new());
    let moved = take_up(20.0, 30.0, (0.0, 0.0), &|v| {
        moves.borrow_mut().push(v);
        moves.borrow().len() < 2
    }, &|| Some((0.0, 0.0)));
    assert!(!moved);
    assert_eq!(moves.into_inner(), vec![20.0, 30.0]);
}

// the whole watch against fakes of stock, the stack daemon and the guider
mod watch {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{SocketAddr, TcpListener};
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    fn tcp(answer: impl Fn(&Value) -> Value + Send + 'static) -> SocketAddr {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let q: Value = serde_json::from_str(&line).unwrap();
                let mut w = &c;
                let _ = writeln!(w, "{}", json!({"id": q["id"], "code": 0, "result": answer(&q)}));
            }
        });
        addr
    }

    struct Fakes {
        stock: SocketAddr,
        stack: std::path::PathBuf,
        guider: Mount,
        moves: Arc<Mutex<Vec<Value>>>,
        /// What the mount and the stack daemon were told, in order.
        log: Arc<Mutex<Vec<String>>>,
        /// How many looks find the mount still moving; the first look after them is logged as "still".
        busy: Arc<AtomicU64>,
    }

    fn fakes(name: &str, setting: Value) -> Fakes {
        fakes_at(name, setting, json!([40.0, 120.0]))
    }

    /// The guider's `scope_get_horiz_coord` answers `horiz`: altitude then azimuth, or whatever a broken one says.
    fn fakes_at(name: &str, setting: Value, horiz: Value) -> Fakes {
        fakes_with(name, setting, horiz, Value::Null)
    }

    /// The stack daemon's `offset` member is `offset`: the same in every frame, as when the sky does not move.
    fn fakes_with(name: &str, setting: Value, horiz: Value, offset: Value) -> Fakes {
        let stock = tcp(move |_| setting.clone());
        let moves = Arc::new(Mutex::new(Vec::new()));
        let m = moves.clone();
        let log = Arc::new(Mutex::new(Vec::new()));
        let (l1, l2, l3) = (log.clone(), log.clone(), log.clone());
        let busy = Arc::new(AtomicU64::new(0));
        let b = busy.clone();
        let was_busy = AtomicBool::new(false);
        let guider = tcp(move |q| match q["method"].as_str().unwrap() {
            "scope_fine_move" => {
                m.lock().unwrap().push(q["params"].clone());
                l1.lock().unwrap().push("move".to_string());
                json!(0)
            }
            "scope_is_moving" => {
                if b.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
                    was_busy.store(true, Ordering::SeqCst);
                    return json!("ScopeGoto");
                }
                if was_busy.swap(false, Ordering::SeqCst) {
                    l3.lock().unwrap().push("still".to_string());
                }
                json!("none")
            }
            "scope_get_horiz_coord" => horiz.clone(),
            _ => json!("[1.0,20.0,3.0]"),
        });
        let sock = std::env::temp_dir().join(format!("fs-dither-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let l = UnixListener::bind(&sock).unwrap();
        let n = AtomicU64::new(0);
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let mut w = &c;
                let q: Value = serde_json::from_str(&line).unwrap();
                if q["method"] == "mount_moving" {
                    l2.lock().unwrap().push(format!("moving {}", q["params"]["moving"]));
                    let _ = writeln!(w, "{}", json!({"code": 0, "result": 0}));
                    continue;
                }
                let _ = writeln!(w, "{}", json!({"code": 0, "result": {"stacking": true, "stacked_frame": n.fetch_add(1, Ordering::SeqCst), "offset": offset}}));
            }
        });
        Fakes { stock, stack: sock, guider: Mount(guider, Duration::from_secs(5)), moves, log, busy }
    }

    fn wait_for(moves: &Arc<Mutex<Vec<Value>>>, n: usize) {
        let end = std::time::Instant::now() + Duration::from_secs(8);
        while moves.lock().unwrap().len() < n && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn with_the_setting_on_and_a_calibration_the_mount_is_stepped_as_the_frames_come() {
        let f = fakes("on", json!({"stack_dither": {"pix": 50, "interval": 1, "enable": true}}));
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        Dither { mount: f.guider, speed_per_pixel: 0.1, wobble_period: 0.0 }.watch(f.stack.clone(), f.stock, move || s.load(Ordering::SeqCst));
        wait_for(&f.moves, 2);
        stop.store(true, Ordering::SeqCst);
        let moves = f.moves.lock().unwrap();
        assert!(moves.len() >= 2, "{moves:?}");
        let (dx, dy) = point(1, 50.0);
        assert_eq!(moves[0], json!({"speed": [dx * 0.1, dy * 0.1], "dur_sec": 1}));
        // the stack is told around each step, so the frame the step trails is not stacked
        assert_eq!(f.log.lock().unwrap()[..3], ["moving true", "move", "moving false"]);
    }

    #[test]
    fn with_the_field_seen_declination_goes_first_and_is_pushed_while_the_sky_stays() {
        let f = fakes_with("stuck", json!({"stack_dither": {"pix": 50, "interval": 1, "enable": true}}), json!([40.0, 120.0]), json!([0.0, 0.0]));
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        Dither { mount: f.guider, speed_per_pixel: 0.1, wobble_period: 0.0 }.watch(f.stack.clone(), f.stock, move || s.load(Ordering::SeqCst));
        let n = 2 + PUSHES;
        let end = std::time::Instant::now() + Duration::from_secs(40);
        while f.moves.lock().unwrap().len() < n && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        stop.store(true, Ordering::SeqCst);
        let moves = f.moves.lock().unwrap();
        assert!(moves.len() >= n, "{moves:?}");
        let (dx, dy) = point(1, 50.0);
        assert_eq!(moves[0], json!({"speed": [0.0, dy * 0.1], "dur_sec": 1}));
        for m in &moves[1..n - 1] {
            assert_eq!(*m, json!({"speed": [0.0, PUSH_PX.copysign(dy) * 0.1], "dur_sec": 1}));
        }
        assert_eq!(moves[n - 1], json!({"speed": [dx * 0.1, 0.0], "dur_sec": 1}));
    }

    #[test]
    fn near_the_zenith_a_step_is_cut_to_what_the_guider_will_not_clamp_and_the_rest_comes_later() {
        let f = fakes_at("high", json!({"stack_dither": {"pix": 50, "interval": 1, "enable": true}}), json!([80.0, 10.0]));
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        Dither { mount: f.guider, speed_per_pixel: 0.15, wobble_period: 0.0 }.watch(f.stack.clone(), f.stock, move || s.load(Ordering::SeqCst));
        wait_for(&f.moves, 3);
        stop.store(true, Ordering::SeqCst);
        let moves = f.moves.lock().unwrap();
        assert!(moves.len() >= 3, "{moves:?}");
        for m in moves.iter() {
            // x is scaled by 1/cos(80 degrees) = 5.76 in the guider, then clamped to 16
            assert!(m["speed"][0].as_f64().unwrap().abs() * 5.76 <= 16.0 + 1e-6 && m["speed"][1].as_f64().unwrap().abs() <= 16.0, "{m}");
        }
    }

    #[test]
    fn a_mount_whose_altitude_cannot_be_read_is_not_stepped() {
        let f = fakes_at("noalt", json!({"stack_dither": {"pix": 50, "interval": 1, "enable": true}}), json!("not a list"));
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        Dither { mount: f.guider, speed_per_pixel: 0.15, wobble_period: 0.0 }.watch(f.stack.clone(), f.stock, move || s.load(Ordering::SeqCst));
        std::thread::sleep(Duration::from_millis(2500));
        stop.store(true, Ordering::SeqCst);
        assert!(f.moves.lock().unwrap().is_empty());
    }

    #[test]
    fn the_mount_is_not_moved_when_the_app_has_dither_off_or_there_is_no_calibration() {
        let off = fakes("off", json!({"stack_dither": {"pix": 50, "interval": 1, "enable": false}}));
        Dither { mount: off.guider, speed_per_pixel: 0.1, wobble_period: 0.0 }.watch(off.stack.clone(), off.stock, || false);
        let on = fakes("uncalibrated", json!({"stack_dither": {"pix": 50, "interval": 1, "enable": true}}));
        Dither { mount: on.guider, speed_per_pixel: 0.0, wobble_period: 0.0 }.watch(on.stack.clone(), on.stock, || false);
        std::thread::sleep(Duration::from_millis(2500));
        assert!(off.moves.lock().unwrap().is_empty() && on.moves.lock().unwrap().is_empty());
    }

    #[test]
    fn a_watch_stopped_during_a_step_says_still_only_when_the_mount_is() {
        // review D84: the stack took the next frame while the mount was still moving
        let f = fakes("stopped-mid-step", json!({"stack_dither": {"pix": 40, "interval": 1, "enable": true}}));
        f.busy.store(3, Ordering::SeqCst);
        let moves = f.moves.clone();
        Dither { speed_per_pixel: 0.15, mount: f.guider, wobble_period: 0.0 }.watch(f.stack.clone(), f.stock, move || !moves.lock().unwrap().is_empty());
        let end = std::time::Instant::now() + Duration::from_secs(8);
        while !f.log.lock().unwrap().iter().any(|l| l == "moving false") && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(*f.log.lock().unwrap(), ["moving true", "move", "still", "moving false"]);
    }
}

#[test]
fn a_step_that_lands_far_from_what_was_asked_is_seen_as_the_mount_straying() {
    // seen on the unit (2026-12-26): the first step of a stack moved RA 4.4 degrees
    assert!(strayed((5.0, 41.0), (5.0 + 15_930.0 / 54_000.0, 41.0375)));
    assert!(strayed((5.0, 41.0), (5.0, 42.5)));
    assert!(!strayed((5.0, 41.0), (5.0 + 240.0 / 54_000.0, 41.07)), "an ordinary step");
    assert!(!strayed((23.9999, 41.0), (0.0001, 41.0)), "across 0 h of RA");
}

/// A 100 px step east on a wedge is a move of about 17 s (D106): the guider replies after it.
#[test]
fn a_fine_move_may_take_longer_than_other_calls() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mount = Mount(l.local_addr().unwrap(), Duration::from_millis(10));
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(s.try_clone().unwrap()), &mut line).unwrap();
        let id = serde_json::from_str::<Value>(line.trim()).unwrap()["id"].clone();
        std::thread::sleep(Duration::from_secs(11));
        let _ = std::io::Write::write_all(&mut s, format!("{}\r\n", serde_json::json!({"id": id, "code": 0, "result": "0"})).as_bytes());
    });
    assert_eq!(mount.fine_move([-15.0, 0.0]), Ok(()));
}

#[test]
fn the_dither_is_set_on_stock_once_stock_answers() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        // stock is still starting: the first two connections are closed unanswered
        for (n, s) in l.incoming().flatten().enumerate() {
            let mut line = String::new();
            std::io::BufRead::read_line(&mut std::io::BufReader::new(s.try_clone().unwrap()), &mut line).unwrap();
            if n < 2 {
                continue;
            }
            let v: Value = serde_json::from_str(line.trim()).unwrap();
            log.lock().unwrap().push((v["method"].clone(), v["params"].clone()));
            let mut s = s;
            let _ = std::io::Write::write_all(&mut s, format!("{}\r\n", serde_json::json!({"id": v["id"], "code": 0, "result": 0})).as_bytes());
        }
    });
    let want = serde_json::json!({"pix": 50, "interval": 10, "enable": true});
    seed_stock(addr, &want, Duration::from_millis(10), 20);
    let sent = seen.lock().unwrap().clone();
    assert_eq!(sent.last().unwrap(), &(Value::from("set_setting"), serde_json::json!({ "stack_dither": want })));
    assert_eq!(sent.len(), 2, "one get_setting that answered, one set_setting: {sent:?}");
}
