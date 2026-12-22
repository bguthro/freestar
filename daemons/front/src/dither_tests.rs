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
    // a move is the step from one point to the next, so the mount comes back to where it began after all of them: it never walks off
    let (mut x, mut y) = (0.0, 0.0);
    for n in 1..24 {
        let (dx, dy) = delta(n, 50.0);
        x += dx;
        y += dy;
    }
    assert!((x - pts[23].0).abs() < 1e-9 && (y - pts[23].1).abs() < 1e-9);
}

struct Rig {
    stacked: RefCell<Vec<Option<u64>>>,
    moves: RefCell<Vec<(f64, f64)>>,
    move_works: bool,
    cancel_after: Cell<usize>,
    polls: Cell<usize>,
}

fn rig(stacked: Vec<Option<u64>>) -> Rig {
    Rig { stacked: RefCell::new(stacked), moves: RefCell::new(Vec::new()), move_works: true, cancel_after: Cell::new(usize::MAX), polls: Cell::new(0) }
}

fn go(r: &Rig, s: Settings) {
    let stacked = || {
        r.polls.set(r.polls.get() + 1);
        let mut v = r.stacked.borrow_mut();
        if v.is_empty() { None } else { v.remove(0) }
    };
    let step = |dx: f64, dy: f64| {
        r.moves.borrow_mut().push((dx, dy));
        r.move_works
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
    assert_eq!(moves[0], delta(1, 50.0));
    assert_eq!(moves[1], delta(2, 50.0));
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
    assert!(r.moves.borrow().len() <= 3, "stopped after ten looks");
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
fn a_move_is_the_pixels_times_the_calibration_and_none_without_one() {
    assert_eq!(speed((10.0, -4.0), 0.5), Some([5.0, -2.0]));
    assert_eq!(speed((10.0, -4.0), 0.0), None, "not calibrated: the mount is not moved");
    assert_eq!(speed((10.0, -4.0), f64::NAN), None);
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
    }

    fn fakes(name: &str, setting: Value) -> Fakes {
        let stock = tcp(move |_| setting.clone());
        let moves = Arc::new(Mutex::new(Vec::new()));
        let m = moves.clone();
        let guider = tcp(move |q| match q["method"].as_str().unwrap() {
            "scope_fine_move" => {
                m.lock().unwrap().push(q["params"].clone());
                json!(0)
            }
            "scope_is_moving" => json!("none"),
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
                let _ = writeln!(w, "{}", json!({"code": 0, "result": {"stacking": true, "stacked_frame": n.fetch_add(1, Ordering::SeqCst)}}));
            }
        });
        Fakes { stock, stack: sock, guider: Mount(guider, Duration::from_secs(5)), moves }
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
        Dither { mount: f.guider, speed_per_pixel: 0.1 }.watch(f.stack.clone(), f.stock, move || s.load(Ordering::SeqCst));
        wait_for(&f.moves, 2);
        stop.store(true, Ordering::SeqCst);
        let moves = f.moves.lock().unwrap();
        assert!(moves.len() >= 2, "{moves:?}");
        let (dx, dy) = delta(1, 50.0);
        assert_eq!(moves[0], json!({"speed": [dx * 0.1, dy * 0.1], "dur_sec": 1}));
    }

    #[test]
    fn the_mount_is_not_moved_when_the_app_has_dither_off_or_there_is_no_calibration() {
        let off = fakes("off", json!({"stack_dither": {"pix": 50, "interval": 1, "enable": false}}));
        Dither { mount: off.guider, speed_per_pixel: 0.1 }.watch(off.stack.clone(), off.stock, || false);
        let on = fakes("uncalibrated", json!({"stack_dither": {"pix": 50, "interval": 1, "enable": true}}));
        Dither { mount: on.guider, speed_per_pixel: 0.0 }.watch(on.stack.clone(), on.stock, || false);
        std::thread::sleep(Duration::from_millis(2500));
        assert!(off.moves.lock().unwrap().is_empty() && on.moves.lock().unwrap().is_empty());
    }
}
