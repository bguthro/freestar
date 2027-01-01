// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::methods::Guider;
use crate::mount::{Mount, StreamSerial};
use crate::protocol::Request;
use crate::server::{Failure, Handler, Hub, Success};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

type Log = Arc<Mutex<Vec<(Instant, String)>>>;

const DEC_2026: f64 = 1_797_000_000.0;
/// Wedge, tracking, idle. Pointing far from the Sun.
const WEDGE: &str = "NG018100281#";
/// Alt-az, tracking, idle.
const ALTAZ: &str = "NhZ018101221#";

fn guider_at(status: &str, ra: &str, dec: &str) -> (Guider, Log) {
    slow_guider(status, ra, dec, 0)
}

/// The same with a mount that takes `delay_ms` to report its status.
fn slow_guider(status: &str, ra: &str, dec: &str, delay_ms: u64) -> (Guider, Log) {
    let script: Vec<(String, String)> = [(":GR#", ra), (":GD#", dec), (":GFR2#", "0#"), (":GFD2#", "-921600#"), (":GU#", status), (":GA#", "+40*00:00#"), (":GZ#", "180*00:00#")]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let (a, mut b) = UnixStream::pair().unwrap();
    let log: Log = Arc::default();
    let l = log.clone();
    std::thread::spawn(move || {
        let (mut pending, mut buf) = (String::new(), [0u8; 256]);
        loop {
            let n = match b.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            pending.push_str(&String::from_utf8_lossy(&buf[..n]));
            while let Some(i) = pending.find('#') {
                let cmd: String = pending.drain(..=i).collect();
                l.lock().unwrap().push((Instant::now(), cmd.clone()));
                if cmd == ":GU#" {
                    wait(delay_ms);
                }
                if let Some((_, r)) = script.iter().find(|(k, _)| *k == cmd) {
                    let _ = b.write_all(r.as_bytes());
                }
            }
        }
    });
    let mount = Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_millis(150));
    (Guider::new(Arc::new(mount), "Seestar S50").with_time(DEC_2026), log)
}

fn guider(status: &str) -> (Guider, Log) {
    guider_at(status, "03:11:16#", "+45*00:00#")
}

fn call(g: &Guider, method: &str, params: Value) -> Result<Success, Failure> {
    g.call(&Request { method: method.into(), id: json!(1), params }, &Hub::new())
}

fn pulse(g: &Guider, direction: &str, ms: u64) -> Result<Success, Failure> {
    call(g, "scope_pulse_guide", json!({"direction": direction, "ms": ms, "rate": 0.5}))
}

fn flags(g: &Guider) -> String {
    call(g, "scope_get_pulse_guiding", Value::Null).unwrap().result
}

fn wait(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// The motion commands written, without the reads.
fn moves(log: &Log) -> Vec<String> {
    log.lock().unwrap().iter().map(|(_, c)| c.clone()).filter(|c| !c.starts_with(":G")).collect()
}

fn at(log: &Log, cmd: &str) -> Instant {
    log.lock().unwrap().iter().find(|(_, c)| c == cmd).unwrap_or_else(|| panic!("{cmd} not sent")).0
}

fn between(log: &Log, a: &str, b: &str) -> u128 {
    at(log, b).duration_since(at(log, a)).as_millis()
}

#[test]
fn a_short_pulse_is_a_rate_a_move_and_a_stop() {
    let (g, log) = guider(WEDGE);
    assert_eq!(pulse(&g, "east", 200).unwrap().result, "0");
    wait(400);
    assert_eq!(moves(&log), [":Rvr0.50#", ":MTe02#", ":Qe#"]);
    let held = between(&log, ":MTe02#", ":Qe#");
    assert!((180..300).contains(&held), "{held} ms");
}

#[test]
fn west_runs_the_same_way_faster() {
    let (g, log) = guider(WEDGE);
    pulse(&g, "west", 200).unwrap();
    wait(400);
    assert_eq!(moves(&log), [":Rvr2.50#", ":MTe02#", ":Qe#"]);
    assert!((180..300).contains(&between(&log, ":MTe02#", ":Qe#")));
}

#[test]
fn north_and_south_in_the_wedge_move_the_arm() {
    let (g, log) = guider(WEDGE);
    pulse(&g, "south", 100).unwrap();
    wait(300);
    assert_eq!(moves(&log), [":Rvd0.50#", ":MTs02#", ":Qn#"]);
}

#[test]
fn a_20ms_pulse_still_moves() {
    let (g, log) = guider(WEDGE);
    pulse(&g, "north", 20).unwrap();
    wait(200);
    assert_eq!(moves(&log), [":Rvd0.50#", ":MTn02#", ":Qn#"]);
}

#[test]
fn ra_and_dec_pulses_run_together() {
    let (g, log) = guider(WEDGE);
    pulse(&g, "east", 500).unwrap();
    pulse(&g, "north", 200).unwrap();
    assert_eq!(flags(&g), "{\"ra\":true,\"dec\":true}");
    wait(350);
    assert_eq!(flags(&g), "{\"ra\":true,\"dec\":false}");
    wait(400);
    assert_eq!(flags(&g), "{\"ra\":false,\"dec\":false}");
    assert!(at(&log, ":Qn#") < at(&log, ":Qe#"));
}

#[test]
fn a_second_pulse_the_same_way_extends_it() {
    let (g, log) = guider(WEDGE);
    pulse(&g, "east", 300).unwrap();
    wait(50);
    pulse(&g, "east", 300).unwrap();
    wait(900);
    assert_eq!(moves(&log), [":Rvr0.50#", ":MTe02#", ":MTe02#", ":Qe#"]);
    let held = between(&log, ":MTe02#", ":Qe#");
    assert!((560..720).contains(&held), "{held} ms");
}

#[test]
fn an_opposite_ra_pulse_replaces_the_pending_one_after_a_stop() {
    let (g, log) = guider(WEDGE);
    pulse(&g, "east", 1000).unwrap();
    pulse(&g, "west", 100).unwrap();
    wait(700);
    assert_eq!(moves(&log), [":Rvr0.50#", ":MTe02#", ":Qe#", ":Rvr2.50#", ":MTe02#", ":Qe#"]);
}

#[test]
fn alt_az_splits_north_into_both_motors() {
    // made-up site
    let (g, log) = guider(ALTAZ);
    let g = g.with_site(Some((45.0, 0.0)));
    pulse(&g, "north", 2000).unwrap();
    let dec_amount = 0.5 * crate::axis::SIDEREAL_DEG_S * 2.0;
    let (ra, dec) = (3.0 + 11.0 / 60.0 + 16.0 / 3600.0, 45.0);
    let (alt0, az0) = freestar_sun::horizontal(DEC_2026, 45.0, 0.0, ra, dec);
    let (alt1, az1) = freestar_sun::horizontal(DEC_2026, 45.0, 0.0, ra, dec + dec_amount);
    let want = |d: f64| (d.abs() / (2.0 * crate::axis::SIDEREAL_DEG_S) * 1000.0) as u128;
    wait(want(alt1 - alt0).max(want(az1 - az0)) as u64 + 200);
    let m = moves(&log);
    assert!(m.contains(&":Rvr2.00#".into()) && m.contains(&":Rvd2.00#".into()), "{m:?}");
    for (delta, letters, stop) in [(az1 - az0, ('e', 'w'), ":Qe#"), (alt1 - alt0, ('n', 's'), ":Qn#")] {
        let mv = format!(":MT{}02#", if delta > 0.0 { letters.0 } else { letters.1 });
        let (held, want) = (between(&log, &mv, stop), want(delta));
        assert!(held + 30 >= want && held <= want + want / 20 + 40, "{mv}: {held} ms, want {want}");
    }
}

#[test]
fn refused_when_the_azimuth_motor_would_need_10_times_the_pulse() {
    // made-up site: at latitude 45, declination 45 on the meridian is the zenith
    let lst = freestar_sun::sidereal_hours(DEC_2026, 0.0) + 0.001;
    let ra: &'static str = Box::leak(format!("{:02}:{:02}:{:02}#", lst as u32, (lst * 60.0) as u32 % 60, (lst * 3600.0) as u32 % 60).into_boxed_str());
    let (g, log) = guider_at(ALTAZ, ra, "+45*00:00#");
    let g = g.with_site(Some((45.0, 0.0)));
    // just east of the zenith, a step north goes round it
    assert_eq!(pulse(&g, "north", 500).unwrap_err().0, 207);
    assert!(moves(&log).is_empty());
}

#[test]
fn refused_when_not_tracking() {
    let (g, log) = guider("nNG018100281#");
    assert_eq!(pulse(&g, "east", 500).unwrap_err().0, 207);
    assert!(moves(&log).is_empty());
}

#[test]
fn refused_near_the_sun_and_with_the_clock_unset() {
    // the Sun in December is near RA 18 h, Dec -23
    let (g, log) = guider_at(WEDGE, "17:00:00#", "-23*00:00#");
    let (s_ra, s_dec) = freestar_sun::position(DEC_2026);
    let near = freestar_sun::near_sun(s_ra, s_dec, DEC_2026);
    let ra: &'static str = Box::leak(format!("{:02}:{:02}:00#", s_ra as u32, (s_ra * 60.0) as u32 % 60).into_boxed_str());
    let dec: &'static str = Box::leak(format!("{:+03}*00:00#", s_dec as i32).into_boxed_str());
    let (g2, log2) = guider_at(WEDGE, ra, dec);
    assert!(near);
    assert_eq!(pulse(&g2, "east", 500).unwrap_err().0, 207);
    assert!(moves(&log2).is_empty());
    assert_eq!(pulse(&g.with_time(0.0), "east", 500).unwrap_err().0, 207);
    assert!(moves(&log).is_empty());
}

#[test]
fn refused_with_bad_values() {
    let (g, log) = guider(WEDGE);
    for p in [json!({"direction": "up", "ms": 10, "rate": 0.5}), json!({"direction": "east", "ms": 0, "rate": 0.5}), json!({"direction": "east", "ms": 10001, "rate": 0.5}), json!({"direction": "east", "ms": 10, "rate": 1.5})] {
        assert!(call(&g, "scope_pulse_guide", p.clone()).is_err(), "{p}");
    }
    assert!(moves(&log).is_empty());
}

#[test]
fn abort_and_a_goto_stop_a_pulse_first() {
    let (g, log) = guider(WEDGE);
    pulse(&g, "east", 2000).unwrap();
    call(&g, "scope_abort_slew", Value::Null).unwrap();
    assert_eq!(flags(&g), "{\"ra\":false,\"dec\":false}");
    assert!(moves(&log).contains(&":Qe#".into()));

    let (g, log) = guider(WEDGE);
    pulse(&g, "east", 2000).unwrap();
    let _ = call(&g, "scope_goto", json!([3.0, 45.0]));
    let m = moves(&log);
    let (stop, target) = (m.iter().position(|c| c == ":Qe#"), m.iter().position(|c| c.starts_with(":Sr")));
    assert!(stop.is_some() && target.is_some() && stop < target, "{m:?}");
}

#[test]
fn refused_while_axis_rates_run() {
    let (g, _log) = guider(WEDGE);
    call(&g, "scope_axis_rate", json!({"axis": 1, "rate": 10.0 * crate::axis::SIDEREAL_DEG_S})).unwrap();
    assert_eq!(pulse(&g, "east", 500).unwrap_err().0, 207);
}

#[test]
fn a_renewal_keeps_a_rate_going_and_never_starts_one() {
    let (g, log) = guider(WEDGE);
    let rate = 10.0 * crate::axis::SIDEREAL_DEG_S;
    let renew = || call(&g, "scope_axis_rate", json!({"axis": 1, "rate": rate, "renew": true}));
    assert_eq!(renew().unwrap_err().0, 207, "nothing is running");
    call(&g, "scope_axis_rate", json!({"axis": 1, "rate": rate})).unwrap();
    renew().unwrap();
    assert_eq!(call(&g, "scope_axis_rate", json!({"axis": 1, "rate": 2.0 * rate, "renew": true})).unwrap_err().0, 207);
    // the app's stop: the client's next renewal must not undo it
    call(&g, "scope_abort_slew", Value::Null).unwrap();
    wait(50);
    let before = moves(&log).len();
    assert_eq!(renew().unwrap_err().0, 207);
    assert_eq!(moves(&log).len(), before);
}

#[test]
fn a_goto_that_arrives_while_a_pulse_is_being_checked_still_stops_it() {
    let (g, log) = slow_guider(WEDGE, "03:11:16#", "+45*00:00#", 100);
    let g = Arc::new(g);
    let other = g.clone();
    let t = std::thread::spawn(move || {
        let _ = pulse(&other, "east", 2000); // refused or stopped: either will do
    });
    wait(30);
    let _ = call(&g, "scope_goto", json!([3.0, 45.0]));
    t.join().unwrap();
    let m = moves(&log);
    let target = m.iter().position(|c| c.starts_with(":Sr")).expect("goto sent");
    let started = m.iter().position(|c| c.starts_with(":MT"));
    assert!(started.is_none_or(|s| s < target && m[s..target].contains(&":Qe#".into())), "{m:?}");
}

#[test]
fn a_reversal_after_a_pulse_has_ended_waits_for_the_motor_to_stop() {
    let (g, log) = guider(WEDGE);
    pulse(&g, "east", 50).unwrap();
    wait(100);
    pulse(&g, "west", 50).unwrap();
    wait(200);
    let gap = between(&log, ":Qe#", ":Rvr2.50#");
    assert!(gap >= 190, "{gap} ms after the stop");
}

#[test]
fn a_full_guide_rate_is_refused_for_wedge_ra_only() {
    let (g, log) = guider(WEDGE);
    let at = |d: &str| call(&g, "scope_pulse_guide", json!({"direction": d, "ms": 50, "rate": 1.0}));
    assert_eq!(at("east").unwrap_err().0, 204);
    assert_eq!(at("west").unwrap_err().0, 204);
    assert!(moves(&log).is_empty(), "{:?}", moves(&log));
    at("north").unwrap();
}

// seen on the unit: with tracking off, a rate ended by `:Qn#` leaves the mount reporting a move until `:Q#`
#[test]
fn the_last_rate_to_stop_with_tracking_off_ends_with_a_full_stop() {
    let rate = 10.0 * crate::axis::SIDEREAL_DEG_S;
    for (status, full) in [("nNG018000270#", true), ("NG018100271#", false)] {
        let (g, log) = guider(status);
        let set = |axis: i64, r: f64| call(&g, "scope_axis_rate", json!({"axis": axis, "rate": r})).unwrap();
        set(0, rate);
        set(1, rate);
        set(0, 0.0);
        wait(50);
        assert!(!moves(&log).contains(&":Q#".to_string()), "the other axis still runs");
        set(1, 0.0);
        wait(50);
        let m = moves(&log);
        assert_eq!(m.last() == Some(&":Q#".to_string()), full, "{status}: {m:?}");
    }
}

/// D106: on a wedge the RA motor does not add a `:MT` to tracking, so a fine move's x is run the way a pulse is.
#[test]
fn a_wedge_fine_move_on_ra_runs_at_the_rates_a_pulse_does() {
    for (x, rate) in [(2.0, ":Rvr4.00#"), (-0.5, ":Rvr0.50#"), (-1.8, ":Rvr0.10#")] {
        let (g, log) = guider(WEDGE);
        let t0 = Instant::now();
        assert_eq!(call(&g, "scope_fine_move", json!({"speed": [x, 0.0], "dur_sec": 1})).unwrap().result, "0");
        // west takes dur; east runs at most 0.9 x sidereal, so -1.8 takes 2 s; the reply comes after the move
        let (want, timed) = if x == -1.8 { (2000, ":MTe03#") } else { (1000, ":MTe02#") };
        let held = between(&log, timed, ":Qe#");
        assert!((want - 50..want + 400).contains(&held), "{x}: {held} ms");
        assert!(t0.elapsed() >= Duration::from_millis(want as u64), "{x}: replied early");
        assert_eq!(moves(&log).iter().filter(|c| *c != ":Qn#").cloned().collect::<Vec<_>>(), [rate, timed, ":Qe#"], "{x}");
    }
}

/// The mount ignores a timed move longer than 10 s, so a longer run is sent in pieces while it moves.
#[test]
fn a_run_longer_than_a_timed_move_is_sent_in_pieces() {
    let (g, log) = guider(WEDGE);
    // 10.8 arcsec-seconds of x east at the capped 0.9x: a 12 s run
    call(&g, "scope_fine_move", json!({"speed": [-10.8, 0.0], "dur_sec": 1})).unwrap();
    let ra: Vec<String> = moves(&log).into_iter().filter(|c| c != ":Qn#").collect();
    assert_eq!(ra, [":Rvr0.10#", ":MTe10#", ":MTe04#", ":Qe#"]);
    let (first, second, stop) = (at(&log, ":MTe10#"), at(&log, ":MTe04#"), at(&log, ":Qe#"));
    assert!((8_800..9_600).contains(&second.duration_since(first).as_millis()), "re-sent a second before the first runs out");
    assert!((11_900..12_600).contains(&stop.duration_since(first).as_millis()));
}

#[test]
fn a_fine_move_without_wedge_tracking_is_sent_as_asked() {
    for status in [ALTAZ, "nNG018000270#"] {
        let (g, log) = guider(status);
        call(&g, "scope_fine_move", json!({"speed": [-2.0, 0.0], "dur_sec": 1})).unwrap();
        assert_eq!(moves(&log), [":Rvr2.00#", ":MTw01#", ":Qn#"], "{status}");
    }
}

/// A serial link that takes `writes` writes and then fails.
struct Failing(usize);

impl crate::mount::Serial for Failing {
    fn write_all(&mut self, _: &[u8]) -> std::io::Result<()> {
        self.0 = self.0.checked_sub(1).ok_or(std::io::ErrorKind::BrokenPipe)?;
        Ok(())
    }
    fn read_some(&mut self, _: &mut [u8], _: Duration) -> std::io::Result<usize> {
        Ok(0)
    }
}

#[test]
fn pulses_that_pile_up_do_not_run_past_what_one_timed_move_can_be_stopped_for() {
    let p = Pulser::new(Arc::new(Mount::new(Some(Box::new(Failing(100))))));
    let m = Movement { motors: [0.0, 1.0], sky: [false, true] };
    p.start(m, 0.5, true, p.epoch()).unwrap();
    assert!(p.lock().motors[1].as_ref().unwrap().end <= Instant::now() + Duration::from_secs(99));
    p.stop();
}

#[test]
fn a_write_error_on_the_second_motor_leaves_neither_marked_as_moving() {
    // the first motor takes its rate and its move, the second motor's rate fails
    let p = Pulser::new(Arc::new(Mount::new(Some(Box::new(Failing(2))))));
    assert!(p.start(Movement { motors: [0.01, 0.01], sky: [true, true] }, 0.5, false, p.epoch()).is_err());
    assert!(!p.active());
}
