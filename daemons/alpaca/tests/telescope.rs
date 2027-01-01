// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_alpaca::alpaca::{Reply, INVALID_OPERATION, INVALID_VALUE, INVALID_WHILE_PARKED, NOT_CONNECTED};
use freestar_alpaca::config::Store;
use freestar_alpaca::http::Request;
use freestar_alpaca::server::Device;
use freestar_alpaca::telescope::Telescope;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Answers = Arc<Mutex<HashMap<String, Result<Value, (i64, String)>>>>;
type Calls = Arc<Mutex<Vec<(String, Value)>>>;

struct Fake {
    addr: SocketAddr,
    answers: Answers,
    calls: Calls,
}

impl Fake {
    fn set(&self, method: &str, result: Value) {
        self.answers.lock().unwrap().insert(method.into(), Ok(result));
    }
    fn refuse(&self, method: &str, code: i64, text: &str) {
        self.answers.lock().unwrap().insert(method.into(), Err((code, text.into())));
    }
    /// The status, idle and tracking in the wedge unless said otherwise.
    fn status(&self, gu: &str) {
        self.set("scope_get_status", json!({"status": gu, "alt": 40.5, "az": 100.25, "ra": 3.5, "dec": 45.25, "rates": [0, 0], "stopped": null}));
    }
    /// What was asked, without the reads.
    fn sent(&self) -> Vec<(String, Value)> {
        self.calls.lock().unwrap().iter().filter(|(m, _)| !m.starts_with("scope_get") && m != "scope_is_moving").cloned().collect()
    }
}

fn fake() -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let f = Fake { addr: l.local_addr().unwrap(), answers: Arc::default(), calls: Arc::default() };
    let (answers, calls) = (f.answers.clone(), f.calls.clone());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (answers, calls) = (answers.clone(), calls.clone());
            std::thread::spawn(move || {
                let mut out = s.try_clone().unwrap();
                for line in BufReader::new(s).lines().map_while(Result::ok) {
                    let v: Value = serde_json::from_str(&line).unwrap();
                    let method = v["method"].as_str().unwrap().to_string();
                    calls.lock().unwrap().push((method.clone(), v["params"].clone()));
                    let reply = match answers.lock().unwrap().get(&method) {
                        Some(Ok(r)) => json!({"jsonrpc": "2.0", "method": method, "result": r, "code": 0, "id": v["id"]}),
                        Some(Err((c, t))) => json!({"jsonrpc": "2.0", "error": t, "code": c, "id": v["id"]}),
                        None => json!({"jsonrpc": "2.0", "method": method, "result": 0, "code": 0, "id": v["id"]}),
                    };
                    // an event first, as the guider sends them
                    let _ = write!(out, "{{\"Event\":\"ScopeTrack\"}}\r\n{reply}\r\n");
                }
            });
        }
    });
    f.status("NG018100281");
    f.set("scope_is_moving", json!("none"));
    f.set("scope_get_pulse_guiding", json!({"ra": false, "dec": false}));
    f.set("scope_get_location", json!([45.0, 10.0]));
    f.set("scope_get_time", json!(["2026-12-31T5:4:3", "-5"]));
    f.set("scope_get_track_mode", json!({"name": "Sidereal", "index": 0}));
    f.set("scope_get_axis_rates", json!({"axes": [{"min": 0.004178, "max": 1.671229}, {"min": 0.004178, "max": 1.671229}], "renew_sec": 10}));
    f
}

fn store(name: &str) -> Arc<Store> {
    let d = std::env::temp_dir().join(format!("alpaca-t-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Arc::new(Store::load(&d.join("alpaca.json")))
}

fn scope(f: &Fake, name: &str) -> Arc<Telescope> {
    let t = Telescope::with_timing(f.addr, store(name), Duration::from_millis(100), Duration::from_millis(400));
    put(&t, "connected", &[("Connected", "True")]).unwrap();
    t
}

fn ask(t: &Arc<Telescope>, method: &str, member: &str, params: &[(&str, &str)]) -> Result<Reply, u16> {
    let params = params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    t.handle(member, &Request { method: method.into(), path: String::new(), params, imagebytes: false })
}

fn get(t: &Arc<Telescope>, member: &str) -> Reply {
    ask(t, "GET", member, &[]).unwrap()
}

fn put(t: &Arc<Telescope>, member: &str, params: &[(&str, &str)]) -> Reply {
    ask(t, "PUT", member, params).unwrap()
}

fn value(t: &Arc<Telescope>, member: &str) -> Value {
    get(t, member).unwrap_or_else(|e| panic!("{member}: {e:?}"))
}

fn code(r: Reply) -> u32 {
    r.unwrap_err().0
}

#[test]
fn reads_come_from_the_guider() {
    let f = fake();
    let t = scope(&f, "reads");
    for (member, want) in [("rightascension", json!(3.5)), ("declination", json!(45.25)), ("altitude", json!(40.5)), ("azimuth", json!(100.25)),
        ("slewing", json!(false)), ("tracking", json!(true)), ("atpark", json!(false)), ("alignmentmode", json!(1)), ("sitelatitude", json!(45.0)),
        ("sitelongitude", json!(10.0)), ("utcdate", json!("2026-12-31T05:04:03Z")), ("equatorialsystem", json!(1)), ("interfaceversion", json!(3)), ("trackingrate", json!(0))] {
        assert_eq!(value(&t, member), want, "{member}");
    }
    assert!((0.0..24.0).contains(&value(&t, "siderealtime").as_f64().unwrap()));
    f.status("nNHG010404000");
    assert_eq!((value(&t, "tracking"), value(&t, "atpark"), value(&t, "athome")), (json!(false), json!(true), json!(true)));
    f.status("NhZ018101221");
    assert_eq!(value(&t, "alignmentmode"), json!(0));
    f.set("scope_is_moving", json!("ScopeGoto"));
    assert_eq!(value(&t, "slewing"), json!(true));
}

#[test]
fn slew_async_sends_scope_goto_and_returns_at_once() {
    let f = fake();
    let t = scope(&f, "slew");
    assert_eq!(code(get(&t, "targetrightascension")), 0x402);
    assert_eq!(put(&t, "slewtocoordinatesasync", &[("RightAscension", "5.5"), ("Declination", "-12.25")]), Ok(Value::Null));
    assert_eq!(f.sent(), [("scope_goto".to_string(), json!([5.5, -12.25]))]);
    assert_eq!(value(&t, "targetrightascension"), json!(5.5));
    put(&t, "synctotarget", &[]).unwrap();
    assert_eq!(f.sent()[1], ("scope_sync".to_string(), json!([5.5, -12.25])));
}

#[test]
fn a_guider_refusal_is_an_alpaca_error_with_its_text() {
    let f = fake();
    let t = scope(&f, "refusal");
    f.refuse("scope_goto", 207, "too close to the sun");
    let e = put(&t, "slewtocoordinatesasync", &[("RightAscension", "5"), ("Declination", "0")]).unwrap_err();
    assert_eq!(e.0, INVALID_OPERATION);
    assert!(e.1.contains("too close to the sun"), "{}", e.1);
}

#[test]
fn parked_refuses_slew_sync_moveaxis_and_pulse() {
    let f = fake();
    let t = scope(&f, "parked");
    f.status("nNHG010404000");
    let at = [("RightAscension", "5"), ("Declination", "0")];
    for (member, params) in [("slewtocoordinatesasync", &at[..]), ("synctocoordinates", &at[..]), ("moveaxis", &[("Axis", "0"), ("Rate", "0.5")][..]), ("pulseguide", &[("Direction", "0"), ("Duration", "100")][..]), ("abortslew", &[][..])] {
        assert_eq!(code(put(&t, member, params)), INVALID_WHILE_PARKED, "{member}");
    }
    assert!(f.sent().is_empty(), "{:?}", f.sent());
}

#[test]
fn pulse_guide_passes_direction_ms_and_the_axis_rate() {
    let f = fake();
    let t = scope(&f, "pulse");
    let sidereal = 15.041_067 / 3600.0;
    put(&t, "guideraterightascension", &[("GuideRateRightAscension", &format!("{}", 0.75 * sidereal))]).unwrap();
    for (d, name, rate) in [("0", "north", 0.5), ("1", "south", 0.5), ("2", "east", 0.75), ("3", "west", 0.75)] {
        put(&t, "pulseguide", &[("Direction", d), ("Duration", "250")]).unwrap();
        let (method, p) = f.sent().pop().unwrap();
        assert_eq!((method.as_str(), p["direction"].as_str(), p["ms"].as_u64()), ("scope_pulse_guide", Some(name), Some(250)));
        assert!((p["rate"].as_f64().unwrap() - rate).abs() < 1e-9, "{p}");
    }
    assert_eq!(code(put(&t, "guideratedeclination", &[("GuideRateDeclination", "1.0")])), INVALID_VALUE);
}

#[test]
fn is_pulse_guiding_follows_the_guider_and_tracking_stays_true_meanwhile() {
    let f = fake();
    let t = scope(&f, "guiding");
    assert_eq!(value(&t, "ispulseguiding"), json!(false));
    f.set("scope_get_pulse_guiding", json!({"ra": true, "dec": false}));
    // during a move the mount says it is not tracking
    f.status("nNG018100281");
    f.set("scope_is_moving", json!("move"));
    assert_eq!((value(&t, "ispulseguiding"), value(&t, "tracking"), value(&t, "slewing")), (json!(true), json!(true), json!(false)));
}

#[test]
fn move_axis_is_renewed_and_stops_after_the_client_goes_quiet() {
    let f = fake();
    let t = scope(&f, "moveaxis");
    put(&t, "moveaxis", &[("Axis", "0"), ("Rate", "0.5")]).unwrap();
    let rate = |r: f64| ("scope_axis_rate".to_string(), json!({"axis": 0, "rate": r}));
    let off = ("scope_set_track_state".to_string(), json!(false));
    assert_eq!(f.sent(), [off, rate(-0.5)]);
    assert_eq!((value(&t, "slewing"), value(&t, "tracking")), (json!(true), json!(true)));
    std::thread::sleep(Duration::from_millis(1000));
    let sent = f.sent();
    assert!(sent.iter().filter(|c| c.1 == json!({"axis": 0, "rate": -0.5, "renew": true})).count() >= 2, "not renewed: {sent:?}");
    assert_eq!(&sent[sent.len() - 2..], [rate(0.0), ("scope_set_track_state".to_string(), json!(true))]);
    assert_eq!(value(&t, "slewing"), json!(false));
}

#[test]
fn switch_off_stops_rates_and_pulses() {
    let f = fake();
    let t = scope(&f, "off");
    put(&t, "moveaxis", &[("Axis", "1"), ("Rate", "-0.5")]).unwrap();
    t.stop_motion();
    let sent = f.sent();
    assert!(sent.contains(&("scope_axis_rate".to_string(), json!({"axis": 1, "rate": 0.0}))), "{sent:?}");
    assert!(sent.iter().any(|(m, _)| m == "scope_abort_slew"), "{sent:?}");
}

#[test]
fn a_guider_that_is_down_is_not_connected_within_5s() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap(); // accepts, never answers
    let t = Telescope::with_timing(addr, store("down"), Duration::from_millis(100), Duration::from_millis(400));
    let started = Instant::now();
    assert_eq!(code(put(&t, "connected", &[("Connected", "True")])), NOT_CONNECTED);
    assert!(started.elapsed() < Duration::from_secs(7));
    assert_eq!(code(get(&t, "rightascension")), NOT_CONNECTED);
}

#[test]
fn values_out_of_range_are_invalid_and_unreadable_ones_are_400() {
    let f = fake();
    let t = scope(&f, "range");
    for (member, params) in [("slewtocoordinatesasync", &[("RightAscension", "24"), ("Declination", "0")][..]), ("slewtocoordinatesasync", &[("RightAscension", "1"), ("Declination", "91")][..]),
        ("moveaxis", &[("Axis", "0"), ("Rate", "5")][..]), ("moveaxis", &[("Axis", "2"), ("Rate", "0")][..]), ("pulseguide", &[("Direction", "4"), ("Duration", "1")][..]), ("trackingrate", &[("TrackingRate", "3")][..])] {
        assert_eq!(code(put(&t, member, params)), INVALID_VALUE, "{member} {params:?}");
    }
    assert_eq!(ask(&t, "PUT", "slewtocoordinatesasync", &[("RightAscension", "x"), ("Declination", "0")]), Err(400));
    assert_eq!(ask(&t, "GET", "nosuchthing", &[]), Err(400));
    assert!(f.sent().is_empty(), "{:?}", f.sent());
}

#[test]
fn park_and_unpark_wait_for_the_arm() {
    let f = fake();
    let t = scope(&f, "park");
    put(&t, "unpark", &[]).unwrap();
    assert!(f.sent().is_empty(), "not parked: nothing to do");
    let answers = f.answers.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        answers.lock().unwrap().insert("scope_get_status".into(), Ok(json!({"status": "nNHG010404000", "alt": 0, "az": 0, "ra": 0, "dec": 0})));
    });
    put(&t, "park", &[]).unwrap();
    assert_eq!(value(&t, "atpark"), json!(true));
    assert_eq!(f.sent()[0].0, "scope_park");
}

const AXIS: (&str, &str) = ("Axis", "0");

fn rates(f: &Fake) -> Vec<Value> {
    f.sent().into_iter().filter(|(m, _)| m == "scope_axis_rate").map(|(_, p)| p).collect()
}

fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[test]
fn a_renewal_says_it_is_one_and_a_refused_one_ends_the_rate() {
    let f = fake();
    let t = scope(&f, "renew");
    put(&t, "moveaxis", &[AXIS, ("Rate", "0.5")]).unwrap();
    pause(250);
    assert_eq!(rates(&f)[1], json!({"axis": 0, "rate": -0.5, "renew": true}));
    // someone else (the app) stopped it: the guider refuses the renewal, and the rate is not asked again
    f.refuse("scope_axis_rate", 207, "that rate is not running");
    pause(250);
    let n = rates(&f).len();
    for _ in 0..3 {
        pause(100);
        assert_eq!(value(&t, "slewing"), json!(false));
    }
    assert_eq!(rates(&f).len(), n);
}

#[test]
fn only_the_client_that_moves_keeps_its_rate_alive_and_another_cannot_move() {
    let f = fake();
    let t = scope(&f, "owner");
    let (a, b) = (("ClientID", "11"), ("ClientID", "22"));
    for c in [a, b] {
        put(&t, "connected", &[c, ("Connected", "True")]).unwrap();
    }
    put(&t, "moveaxis", &[a, AXIS, ("Rate", "0.5")]).unwrap();
    assert_eq!(code(put(&t, "moveaxis", &[b, ("Axis", "1"), ("Rate", "0.5")])), INVALID_OPERATION);
    // another client disconnecting stops nothing and disconnects nobody else
    put(&t, "connected", &[("ClientID", "0"), ("Connected", "False")]).unwrap();
    put(&t, "connected", &[b, ("Connected", "False")]).unwrap();
    assert!(ask(&t, "GET", "rightascension", &[a]).unwrap().is_ok());
    assert!(!rates(&f).iter().any(|p| p["rate"] == 0.0));
    put(&t, "connected", &[b, ("Connected", "True")]).unwrap();
    // b keeps reading; a has gone silent
    for _ in 0..8 {
        pause(100);
        ask(&t, "GET", "rightascension", &[b]).unwrap().unwrap();
    }
    assert!(rates(&f).iter().any(|p| p["rate"] == 0.0), "{:?}", rates(&f));
}

#[test]
fn after_the_switch_is_off_nothing_starts_until_it_is_on_again() {
    let f = fake();
    let t = scope(&f, "switched");
    t.stop_motion();
    let at = [("RightAscension", "5"), ("Declination", "0")];
    for (member, params) in [("moveaxis", &[AXIS, ("Rate", "0.5")][..]), ("slewtocoordinatesasync", &at[..]), ("pulseguide", &[("Direction", "0"), ("Duration", "100")][..]), ("park", &[][..])] {
        assert_eq!(code(put(&t, member, params)), NOT_CONNECTED, "{member}");
    }
    assert!(f.sent().is_empty(), "nothing of ours was moving, so nothing is aborted either: {:?}", f.sent());
    t.allow_motion();
    put(&t, "moveaxis", &[AXIS, ("Rate", "0.5")]).unwrap();
}

#[test]
fn the_switch_off_aborts_our_slew_but_not_one_that_has_ended() {
    let f = fake();
    let t = scope(&f, "ours");
    put(&t, "slewtocoordinatesasync", &[("RightAscension", "5"), ("Declination", "0")]).unwrap();
    f.set("scope_is_moving", json!("ScopeGoto"));
    t.stop_motion();
    assert_eq!(f.sent().last().unwrap().0, "scope_abort_slew");
    t.allow_motion();
    put(&t, "slewtocoordinatesasync", &[("RightAscension", "5"), ("Declination", "0")]).unwrap();
    f.set("scope_is_moving", json!("none"));
    assert_eq!(value(&t, "slewing"), json!(false));
    // what moves now is the app's
    f.set("scope_is_moving", json!("ScopeGoto"));
    let n = f.sent().len();
    t.stop_motion();
    assert_eq!(f.sent().len(), n);
}

#[test]
fn a_site_or_clock_that_differs_is_refused_and_neither_is_ever_written() {
    let f = fake();
    let t = scope(&f, "site");
    put(&t, "sitelatitude", &[("SiteLatitude", "45.01")]).unwrap();
    put(&t, "sitelongitude", &[("SiteLongitude", "10.0")]).unwrap();
    assert_eq!(code(put(&t, "sitelongitude", &[("SiteLongitude", "-10.0")])), INVALID_VALUE);
    assert_eq!(code(put(&t, "sitelatitude", &[("SiteLatitude", "46")])), INVALID_VALUE);
    let at = |ahead: u64| {
        let s = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() + ahead;
        // civil date from days since 1970 (Hinnant), for the test only
        let z = (s / 86_400) as i64 + 719_468;
        let doe = z % 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
        format!("{}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", yoe + z / 146_097 * 400 + i64::from(m <= 2), s / 3600 % 24, s / 60 % 60, s % 60)
    };
    put(&t, "utcdate", &[("UTCDate", &at(0))]).unwrap();
    assert_eq!(code(put(&t, "utcdate", &[("UTCDate", &at(7200))])), INVALID_VALUE);
    assert!(f.sent().is_empty(), "{:?}", f.sent());
}

#[test]
fn park_asks_again_while_the_mount_is_still_stopping() {
    let f = fake();
    let t = scope(&f, "park-busy");
    f.refuse("scope_park", 203, "equipment is moving");
    let answers = f.answers.clone();
    std::thread::spawn(move || {
        pause(600);
        let mut a = answers.lock().unwrap();
        a.remove("scope_park");
        a.insert("scope_get_status".into(), Ok(json!({"status": "nNHG010404000"})));
    });
    put(&t, "park", &[]).unwrap();
    assert!(f.sent().iter().filter(|c| c.0 == "scope_park").count() >= 2);
}

#[test]
fn ra_guides_below_sidereal_and_the_pier_side_of_a_destination_is_not_implemented() {
    let f = fake();
    let t = scope(&f, "conform");
    let sidereal = 15.041_067 / 3600.0;
    assert_eq!(code(put(&t, "guideraterightascension", &[("GuideRateRightAscension", &format!("{sidereal}"))])), INVALID_VALUE);
    put(&t, "guideratedeclination", &[("GuideRateDeclination", &format!("{sidereal}"))]).unwrap();
    assert_eq!(code(get(&t, "destinationsideofpier")), 0x400);
}

#[test]
fn tracking_is_asked_for_again_while_the_mount_is_still_stopping_after_an_axis_rate() {
    let f = fake();
    let t = scope(&f, "trackback");
    put(&t, "moveaxis", &[("Axis", "0"), ("Rate", "1.5")]).unwrap();
    // as seen on the unit: for a moment after the stop the guider refuses
    f.refuse("scope_set_track_state", 207, "fail to operate");
    let answers = f.answers.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        answers.lock().unwrap().remove("scope_set_track_state");
    });
    put(&t, "moveaxis", &[("Axis", "0"), ("Rate", "0")]).unwrap();
    let on = f.sent().into_iter().filter(|c| *c == ("scope_set_track_state".to_string(), json!(true))).count();
    assert!(on >= 2, "tracking was asked for {on} time(s)");
    assert!(!f.answers.lock().unwrap().contains_key("scope_set_track_state"), "it gave up while the guider still refused");
}

/// D111: N.I.N.A.'s East button sends a positive rate; the guider's positive base rate is `e`, which on a wedge goes west.
#[test]
fn a_positive_primary_rate_goes_east_on_a_wedge() {
    for (status, sent) in [("NG018100281", -0.5), ("NZ018100281", 0.5)] {
        let f = fake();
        f.status(status);
        let t = scope(&f, "east");
        put(&t, "moveaxis", &[AXIS, ("Rate", "0.5")]).unwrap();
        put(&t, "moveaxis", &[("Axis", "1"), ("Rate", "0.5")]).unwrap();
        assert_eq!(rates(&f)[..2], [json!({"axis": 0, "rate": sent}), json!({"axis": 1, "rate": 0.5})], "{status}");
        put(&t, "moveaxis", &[AXIS, ("Rate", "0")]).unwrap();
        put(&t, "moveaxis", &[("Axis", "1"), ("Rate", "0")]).unwrap();
    }
}

#[test]
fn a_synchronous_slew_that_ends_short_of_the_target_is_an_error() {
    let f = fake();
    let t = scope(&f, "short");
    // the fake mount stays at 3.5 h, 45.25 deg
    put(&t, "slewtocoordinates", &[("RightAscension", "3.5"), ("Declination", "45.25")]).unwrap();
    assert_eq!(code(put(&t, "slewtocoordinates", &[("RightAscension", "5.0"), ("Declination", "10")])), INVALID_OPERATION);
}

#[test]
fn unpark_asks_again_while_the_mount_is_still_stopping_after_a_park() {
    let f = fake();
    let t = scope(&f, "unpark-busy");
    f.status("nNHG010404000");
    f.refuse("scope_move_to_horizon", 203, "equipment is moving");
    let answers = f.answers.clone();
    std::thread::spawn(move || {
        pause(600);
        let mut a = answers.lock().unwrap();
        a.remove("scope_move_to_horizon");
        a.insert("scope_get_status".into(), Ok(json!({"status": "NG018100281"})));
    });
    put(&t, "unpark", &[]).unwrap();
    assert!(f.sent().iter().filter(|c| c.0 == "scope_move_to_horizon").count() >= 2);
}

#[test]
fn tracking_reads_true_during_a_goto_though_the_mount_says_it_is_not() {
    let f = fake();
    let t = scope(&f, "goto-track");
    f.status("nG018100282");
    f.set("scope_is_moving", json!("ScopeGoto"));
    assert_eq!(value(&t, "tracking"), json!(true));
}

#[test]
fn a_read_after_a_guider_restart_is_asked_again_and_a_command_is_not() {
    // answers one request per connection, then hangs up, as a restarted guider does to a kept connection
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let seen: Calls = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut out = s.try_clone().unwrap();
            let mut line = String::new();
            BufReader::new(s).read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            log.lock().unwrap().push((v["method"].as_str().unwrap().into(), Value::Null));
            let _ = write!(out, "{}\r\n", json!({"result": 1, "code": 0, "id": v["id"]}));
        }
    });
    let g = freestar_alpaca::guider::Guider::new(addr);
    g.call("scope_get_status", Value::Null).unwrap();
    g.call("scope_get_status", Value::Null).unwrap();
    assert_eq!(code(g.call("scope_goto", json!([1, 2]))), NOT_CONNECTED);
}

#[test]
fn a_client_that_connects_finds_no_target_of_the_last_one() {
    let f = fake();
    let t = scope(&f, "target"); // connected already
    put(&t, "targetrightascension", &[("TargetRightAscension", "5")]).unwrap();
    put(&t, "connected", &[("Connected", "False")]).unwrap();
    put(&t, "connected", &[("Connected", "True")]).unwrap();
    assert!(ask(&t, "GET", "targetrightascension", &[]).unwrap().is_err());
}
