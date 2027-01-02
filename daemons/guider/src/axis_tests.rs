// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::mount::StreamSerial;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

type Script = Arc<Mutex<HashMap<String, String>>>;
type Log = Arc<Mutex<Vec<String>>>;

/// Holds the write of a rate command (`:Rv..`) until opened, or fails it, so a test can look at the drive mid-send.
#[derive(Default)]
struct Gate {
    state: Mutex<(bool, bool, bool)>, // (open, a write is waiting, writes fail)
    changed: std::sync::Condvar,
}

impl Gate {
    fn waiting(&self) {
        let mut s = self.state.lock().unwrap();
        while !s.1 {
            s = self.changed.wait(s).unwrap();
        }
    }
    fn open(&self) {
        self.state.lock().unwrap().0 = true;
        self.changed.notify_all();
    }
}

struct Gated(StreamSerial, Arc<Gate>);

impl crate::mount::Serial for Gated {
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if bytes.starts_with(b":Rv") {
            let mut s = self.1.state.lock().unwrap();
            s.1 = true;
            self.1.changed.notify_all();
            while !s.0 {
                s = self.1.changed.wait(s).unwrap();
            }
            if s.2 {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
        }
        self.0.write_all(bytes)
    }
    fn read_some(&mut self, buf: &mut [u8], timeout: Duration) -> std::io::Result<usize> {
        self.0.read_some(buf, timeout)
    }
}

/// A scripted mount whose answers can change while a test runs (the pointing moves near the Sun, below the horizon).
fn fake(pairs: &[(&str, &str)]) -> (Arc<Mount>, Script, Log) {
    fake_gated(pairs, None)
}

fn fake_gated(pairs: &[(&str, &str)], gate: Option<Arc<Gate>>) -> (Arc<Mount>, Script, Log) {
    let (a, mut b) = UnixStream::pair().unwrap();
    let script: Script = Arc::new(Mutex::new(pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()));
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let (s, l) = (script.clone(), log.clone());
    std::thread::spawn(move || {
        let mut pending = String::new();
        let mut buf = [0u8; 256];
        loop {
            let n = match b.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            pending.push_str(&String::from_utf8_lossy(&buf[..n]));
            while let Some(i) = pending.find('#') {
                let cmd: String = pending.drain(..=i).collect();
                l.lock().unwrap().push(cmd.clone());
                if let Some(reply) = s.lock().unwrap().get(&cmd) {
                    let _ = b.write_all(reply.as_bytes());
                }
            }
        }
    });
    let link: Box<dyn crate::mount::Serial> = match gate {
        Some(g) => Box::new(Gated(StreamSerial(a), g)),
        None => Box::new(StreamSerial(a)),
    };
    (Arc::new(Mount::new(Some(link)).with_timeout(Duration::from_millis(150))), script, log)
}

/// Pointing far from the Sun (the test clock stands in December) and above the horizon.
const SKY: &[(&str, &str)] = &[
    (":GR#", "03:11:16#"),
    (":GD#", "+45*00:00#"),
    (":GFR2#", "0#"),
    (":GFD2#", "-921600#"),
    (":GA#", "+40*00:00#"),
    (":GZ#", "180*00:00#"),
    (":GU#", "nhG018001990#"),
];

const DEC_2026: f64 = 1_797_000_000.0;

fn drive(renew: Duration) -> (Arc<Drive>, Script, Log) {
    let (m, s, l) = fake(SKY);
    (Drive::with_timing(m, Box::new(|| DEC_2026), Duration::from_millis(40), renew), s, l)
}

fn count(log: &Log, cmd: &str) -> usize {
    log.lock().unwrap().iter().filter(|c| *c == cmd).count()
}

fn settle() {
    std::thread::sleep(Duration::from_millis(30)); // send-only commands: let the fake log them
}

const X300: f64 = 300.0 * SIDEREAL_DEG_S;

#[test]
fn a_rate_counts_as_running_while_its_commands_are_being_sent() {
    // a goto that starts in the gap between the "nothing else is moving" check and the end of the send would pass its own
    // check, and the re-sends would then fight it
    let gate = Arc::new(Gate::default());
    let (m, _, _) = fake_gated(SKY, Some(gate.clone()));
    let d = Drive::with_timing(m, Box::new(|| DEC_2026), Duration::from_millis(40), RENEW);
    let sender = d.clone();
    let t = std::thread::spawn(move || sender.set_rate(1, 0, X300));
    gate.waiting();
    assert!(d.active(), "mid-send the rate was not yet counted, so a goto would have been let through");
    gate.open();
    t.join().unwrap().unwrap();
    d.forget();
}

#[test]
fn an_abort_waits_for_a_rate_that_is_being_sent_so_its_stop_is_the_last_command() {
    // review R07: the abort's `:Q#` could come between the two commands of a send (or while the keepalive was asking the mount where it
    // pointed), and the rest of the send then restarted the axis for its 2 s timed move. The writes are ordered now: a stop waits.
    let gate = Arc::new(Gate::default());
    let (m, _, _) = fake_gated(SKY, Some(gate.clone()));
    let d = Drive::with_timing(m, Box::new(|| DEC_2026), Duration::from_millis(40), RENEW);
    let sender = d.clone();
    let t = std::thread::spawn(move || sender.set_rate(1, 0, X300));
    gate.waiting(); // the rate is published and its first write is held
    let (abort, done) = (d.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let flag = done.clone();
    let a = std::thread::spawn(move || {
        abort.forget();
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    std::thread::sleep(Duration::from_millis(150));
    assert!(!done.load(std::sync::atomic::Ordering::SeqCst), "the stop did not wait for the send in progress");
    gate.open();
    let _ = t.join().unwrap();
    a.join().unwrap();
    assert!(!d.active());
}

#[test]
fn a_rate_whose_send_fails_is_not_left_running() {
    let gate = Arc::new(Gate::default());
    gate.state.lock().unwrap().2 = true;
    let (m, _, _) = fake_gated(SKY, Some(gate.clone()));
    let d = Drive::with_timing(m, Box::new(|| DEC_2026), Duration::from_millis(40), RENEW);
    let sender = d.clone();
    let t = std::thread::spawn(move || sender.set_rate(1, 0, X300));
    gate.waiting();
    gate.open();
    assert!(t.join().unwrap().is_err());
    assert!(!d.active(), "a rate the mount never took is not running");
    std::thread::sleep(Duration::from_millis(100));
    assert!(!d.active());
}

#[test]
fn the_rate_range_is_1x_to_400x_sidereal_on_both_axes() {
    let (d, _, _) = drive(RENEW);
    let j: serde_json::Value = serde_json::from_str(&d.axis_rates_json()).unwrap();
    for a in 0..2 {
        assert!((j["axes"][a]["min"].as_f64().unwrap() - SIDEREAL_DEG_S).abs() < 1e-8);
        assert!((j["axes"][a]["max"].as_f64().unwrap() - 400.0 * SIDEREAL_DEG_S).abs() < 1e-6);
    }
    assert_eq!(j["renew_sec"], 10.0);
    assert_eq!(d.set_rate(1, 0, 401.0 * SIDEREAL_DEG_S).unwrap_err().0, 204);
    assert_eq!(d.set_rate(1, 0, 0.5 * SIDEREAL_DEG_S).unwrap_err().0, 204);
    assert_eq!(d.set_rate(1, 2, X300).unwrap_err().0, 209);
    assert_eq!(d.set_rate(1, 0, f64::NAN).unwrap_err().0, 108);
}

#[test]
fn a_rate_is_resent_as_two_second_timed_moves_and_the_other_axis_is_left_alone() {
    let (d, _, log) = drive(RENEW);
    d.set_rate(7, 1, X300).unwrap();
    std::thread::sleep(Duration::from_millis(250));
    settle();
    assert!(count(&log, ":Rvd300.00#") >= 3, "{:?}", log.lock().unwrap());
    assert!(count(&log, ":MTn02#") >= 3);
    assert!(!log.lock().unwrap().iter().any(|c| c.starts_with(":Rvr") || c == ":Qe#"), "the base is not touched");
    d.set_rate(7, 0, -10.0 * SIDEREAL_DEG_S).unwrap();
    d.set_rate(7, 0, 10.0 * SIDEREAL_DEG_S).unwrap();
    settle();
    assert!(count(&log, ":MTw02#") >= 1 && count(&log, ":MTe02#") >= 1, "the base follows scope_fine_move: + is e, - is w");
    d.set_rate(7, 1, 0.0).unwrap();
    settle();
    assert_eq!(count(&log, ":Qn#"), 1, "only the arm is stopped");
    assert_eq!(count(&log, ":Qe#"), 1, "stopped once, for the turn round");
    d.set_rate(7, 0, 0.0).unwrap();
    settle();
    assert_eq!(count(&log, ":Qe#"), 2);
    std::thread::sleep(Duration::from_millis(120));
    let n = log.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(log.lock().unwrap().len(), n, "nothing is sent once both axes are at rest");
    assert!(!d.active());
}

#[test]
fn a_changed_rate_stops_the_axis_first_because_the_mount_ignores_it_during_a_timed_move() {
    let (d, _, log) = drive(RENEW);
    d.set_rate(7, 0, X300).unwrap();
    d.set_rate(7, 0, X300).unwrap();
    settle();
    assert_eq!(count(&log, ":Qe#"), 0, "the same rate is only sent again");
    let t = std::time::Instant::now();
    d.set_rate(7, 0, 10.0 * SIDEREAL_DEG_S).unwrap();
    assert!(t.elapsed() >= crate::pulse::SETTLE, "a rate sent right after the stop is lost (seen on the unit)");
    settle();
    // motor commands only: the keepalive's status queries may fall anywhere
    let sent: Vec<String> = log.lock().unwrap().iter().filter(|c| !c.starts_with(":G")).cloned().collect();
    let rate = sent.iter().position(|c| c == ":Rvr10.00#").unwrap();
    assert_eq!(sent[rate - 1], ":Qe#", "{sent:?}");
    assert_eq!(count(&log, ":Qe#"), 1, "the re-sends of the new rate do not stop it");
    d.set_rate(7, 0, 0.0).unwrap();
}

#[test]
fn a_rate_lapses_unless_renewed() {
    let (d, _, log) = drive(Duration::from_millis(150));
    d.set_rate(1, 0, X300).unwrap();
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(80));
        d.set_rate(1, 0, X300).unwrap(); // renew
    }
    assert!(d.active(), "renewed in time");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!d.active());
    assert_eq!(d.commanded().1, Some("lapsed"));
    settle();
    assert_eq!(count(&log, ":Qe#"), 1);
}

#[test]
fn a_rate_never_starts_or_continues_near_the_sun() {
    let (d, script, log) = drive(RENEW);
    d.set_rate(1, 0, X300).unwrap();
    // the pointing comes within 30 degrees of the December Sun
    script.lock().unwrap().insert(":GR#".into(), "17:20:00#".into());
    script.lock().unwrap().insert(":GD#".into(), "-23*00:00#".into());
    std::thread::sleep(Duration::from_millis(150));
    assert!(!d.active());
    assert_eq!(d.commanded().1, Some("too close to the sun"));
    settle();
    assert_eq!(count(&log, ":Qe#"), 1);
    let before = count(&log, ":Rvr300.00#");
    let e = d.set_rate(1, 0, X300).unwrap_err();
    assert_eq!(e, (207, "too close to the sun".to_string()));
    settle();
    assert_eq!(count(&log, ":Rvr300.00#"), before, "nothing sent");
}

#[test]
fn the_arm_does_not_go_down_below_the_horizon() {
    let (d, script, log) = drive(RENEW);
    script.lock().unwrap().insert(":GU#".into(), "nhZ018001990#".into()); // alt-az: only the arm changes the altitude
    d.set_rate(1, 1, -X300).unwrap();
    script.lock().unwrap().insert(":GA#".into(), "-00*30:00#".into());
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(d.commanded().1, Some("below horizon"));
    settle();
    assert_eq!(count(&log, ":Qn#"), 1);
    assert_eq!(d.set_rate(1, 1, -X300).unwrap_err().0, 270);
    d.set_rate(1, 1, X300).unwrap(); // up is allowed
    d.forget();
}

/// D106: a tracking wedge replaces the RA motor's tracking with a `:MT`, so the rate sent is not the rate asked
/// (`docs/validation/pulse-guide-on-unit.md`). The third column is what moves the sky as asked.
#[test]
fn on_a_tracking_wedge_the_base_is_sent_the_rate_that_moves_the_sky_as_asked() {
    for (status, asked, command, way) in [
        ("nhG018001990#", 10.0, ":Rvr10.00#", ":MTe02#"), // not tracking: as asked
        ("hG018001990#", 10.0, ":Rvr12.00#", ":MTe02#"),
        ("hG018001990#", -10.0, ":Rvr8.00#", ":MTw02#"),
        ("hG018001990#", -1.5, ":Rvr0.50#", ":MTw02#"),
        ("hG018001990#", -1.0, ":Rvr1.00#", ":MTe02#"), // the motor standing still
        ("hG018001990#", 400.0, ":Rvr400.00#", ":MTe02#"),
        ("hZ018001990#", 10.0, ":Rvr10.00#", ":MTe02#"), // alt-az adds it to tracking
    ] {
        let (d, script, log) = drive(RENEW);
        script.lock().unwrap().insert(":GU#".into(), status.into());
        d.set_rate(1, 0, asked * SIDEREAL_DEG_S).unwrap();
        settle();
        let sent = log.lock().unwrap().clone();
        assert!(sent.windows(2).any(|w| w[0] == command && w[1] == way), "{status} {asked}: {sent:?}");
        d.forget();
    }
}

#[test]
fn on_a_wedge_either_axis_and_either_way_stops_below_the_horizon() {
    // SKY's status is equatorial (`G`): neither axis is the altitude, so any rate can take the tube down
    for (axis, rate) in [(0, X300), (1, X300)] {
        let (d, script, _log) = drive(RENEW);
        d.set_rate(1, axis, rate).unwrap();
        script.lock().unwrap().insert(":GA#".into(), "-00*30:00#".into());
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(d.commanded().1, Some("below horizon"), "axis {axis}");
        assert_eq!(d.set_rate(1, axis, rate).unwrap_err().0, 270, "axis {axis}");
        d.forget();
    }
}

#[test]
fn only_the_owner_may_change_moving_rates_and_its_close_stops_the_mount() {
    let (d, _, log) = drive(RENEW);
    d.set_rate(1, 0, X300).unwrap();
    assert_eq!(d.set_rate(2, 0, 0.0).unwrap_err().0, 207);
    d.released(2);
    settle();
    assert_eq!(count(&log, ":Qe#"), 0);
    d.released(1);
    settle();
    assert_eq!(count(&log, ":Qe#"), 1);
    assert_eq!(d.commanded(), ([0.0, 0.0], Some("client closed")));
}

#[test]
fn status_is_one_snapshot() {
    let (d, _, _) = drive(RENEW);
    let j: serde_json::Value = serde_json::from_str(&d.status_json().unwrap()).unwrap();
    assert!((j["alt"].as_f64().unwrap() - 40.0).abs() < 1e-9);
    assert!((j["dec"].as_f64().unwrap() - 45.0).abs() < 1e-9);
    assert_eq!(j["rates"][0], 0.0);
    assert!(j["stopped"].is_null());
}

mod guider {
    use super::*;
    use crate::methods::Guider;
    use crate::protocol::Request;
    use crate::server::{ConnInfo, Handler, Hub};

    fn req(method: &str, params: serde_json::Value) -> Request {
        Request { method: method.into(), id: serde_json::json!(1), params }
    }

    fn guider() -> (Guider, Script, Log) {
        let (m, s, l) = fake(&[SKY, &[(":Q#", "")]].concat());
        let g = Guider::new(m.clone(), "Seestar S50").with_drive(Drive::with_timing(m, Box::new(|| DEC_2026), Duration::from_millis(40), RENEW));
        (g, s, l)
    }

    #[test]
    fn rates_and_other_motion_exclude_each_other() {
        let (g, script, _) = guider();
        let hub = Hub::default();
        let conn = ConnInfo { id: 9, peer: "127.0.0.1".parse().unwrap() };
        let rate = |r: f64| req("scope_axis_rate", serde_json::json!({"axis": 0, "rate": r}));
        g.call_conn(&rate(X300), &hub, &conn).unwrap();
        for (m, p) in [
            ("scope_goto", serde_json::json!([3.0, 45.0])),
            ("scope_park", serde_json::Value::Null),
            ("scope_move", serde_json::json!(["north", 2])),
            ("scope_fine_move", serde_json::json!({"speed": [1.0, 0.0], "dur_sec": 1})),
            ("scope_speed_move", serde_json::json!({"percent": 50.0, "level": 1, "angle": 0, "dur_sec": 3})),
        ] {
            assert_eq!(g.call_conn(&req(m, p), &hub, &conn).unwrap_err().0, 207, "{m} is refused while a rate runs");
        }
        // a stop form passes and ends the rates
        g.call_conn(&req("scope_move", serde_json::json!(["none"])), &hub, &conn).unwrap();
        assert!(!g.drive.active());
        // and a rate does not start while another motion runs (status: goto)
        script.lock().unwrap().insert(":GU#".into(), "nhG018001992#".into());
        let e = g.call_conn(&rate(X300), &hub, &conn).unwrap_err();
        assert_eq!(e, (207, "mount is busy: ScopeGoto".to_string()));
    }

    #[test]
    fn a_close_stops_and_abort_forgets() {
        let (g, _, log) = guider();
        let hub = Hub::default();
        let conn = ConnInfo { id: 9, peer: "127.0.0.1".parse().unwrap() };
        let rate = req("scope_axis_rate", serde_json::json!({"axis": 0, "rate": X300}));
        g.call_conn(&rate, &hub, &conn).unwrap();
        g.closed(&conn);
        settle();
        assert_eq!(count(&log, ":Qe#"), 1, "closing the owner connection stops the base");
        g.call_conn(&rate, &hub, &conn).unwrap();
        g.call(&req("scope_abort_slew", serde_json::Value::Null), &hub).unwrap();
        assert!(!g.drive.active(), ":Q# stops every axis, so the rates are forgotten");
        assert!(g.call_conn(&req("scope_get_axis_rates", serde_json::Value::Null), &hub, &conn).unwrap().result.contains("renew_sec"));
    }
}
