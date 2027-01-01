// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_alpaca::alpaca::{Reply, INVALID_OPERATION, INVALID_VALUE};
use freestar_alpaca::camera::Camera;
use freestar_alpaca::http::Request;
use freestar_alpaca::server::Device;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Camerad {
    Works,
    /// The app streams: nothing is answered.
    Held,
    /// The exposure never ends.
    Long,
    /// `Long`, and after a capture is given up the sensor takes a while to stop.
    SlowStop,
    Refuses,
    /// Answers a ping, then another client is ahead: the capture is never taken up.
    Queued,
}

struct Fakes {
    /// Moves of the wheel still to refuse.
    busy: Arc<std::sync::atomic::AtomicUsize>,
    camerad: PathBuf,
    optics: PathBuf,
    stock: std::net::SocketAddr,
    log: Arc<Mutex<Vec<String>>>,
}

/// The sensor's value at (row, column), so that a pixel says where it came from.
fn sensor(row: usize, col: usize) -> u16 {
    ((row % 251) * 256 + col % 256) as u16
}

fn path(name: &str, what: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("al-{what}-{name}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

fn fakes(name: &str, camerad: Camerad) -> Fakes {
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let busy: Arc<std::sync::atomic::AtomicUsize> = Arc::default();
    let refuse = busy.clone();
    let f = Fakes { busy, camerad: path(name, "cam"), optics: path(name, "opt"), stock: "127.0.0.1:0".parse().unwrap(), log: log.clone() };

    let l = UnixListener::bind(&f.camerad).unwrap();
    let c = log.clone();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for s in l.incoming().flatten() {
            if camerad == Camerad::Held {
                held.push(s);
                continue;
            }
            let c = c.clone();
            std::thread::spawn(move || one(s, camerad, &c));
        }
    });

    let l = UnixListener::bind(&f.optics).unwrap();
    let c = log.clone();
    std::thread::spawn(move || {
        let mut wheel = 1;
        for s in l.incoming().flatten() {
            let mut line = String::new();
            let _ = BufReader::new(&s).read_line(&mut line);
            let v: Value = serde_json::from_str(&line).unwrap();
            let back = v["method"] == "set_wheel_position" && v["params"][0] != 0;
            if back && refuse.fetch_update(std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
                let _ = writeln!(&s, "{}", json!({"code": 203, "error": "busy"}));
                continue;
            }
            if v["method"] == "set_wheel_position" {
                wheel = v["params"][0].as_i64().unwrap();
                c.lock().unwrap().push(format!("wheel {wheel}"));
            }
            let result = if v["method"] == "get_wheel_position" { json!(wheel) } else { json!(0) };
            let _ = writeln!(&s, "{}", json!({"code": 0, "result": result}));
        }
    });

    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let stock = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut out = s.try_clone().unwrap();
            for line in BufReader::new(s).lines().map_while(Result::ok) {
                let v: Value = serde_json::from_str(&line).unwrap();
                // as stock adds it up: a negative count comes out 65536 counts high
                let _ = write!(out, "{}\r\n", json!({"method": v["method"], "code": 0, "result": {"temperature": 12.5 + 65536.0 / 333.87}, "id": v["id"]}));
            }
        }
    });
    Fakes { stock, ..f }
}

fn one(mut s: UnixStream, camerad: Camerad, log: &Mutex<Vec<String>>) {
    let mut line = String::new();
    if BufReader::new(&s).read_line(&mut line).is_err() {
        return;
    }
    let v: Value = serde_json::from_str(&line).unwrap();
    if v["cmd"] == "ping" {
        if camerad == Camerad::SlowStop && log.lock().unwrap().iter().any(|l| l == "given up") {
            std::thread::sleep(Duration::from_millis(1800));
        }
        let _ = writeln!(s, "{}", json!({"ok": true}));
        return;
    }
    log.lock().unwrap().push(format!("capture {} {}", v["exposure_us"], v["stock_gain"]));
    if camerad == Camerad::Queued {
        let _ = s.read(&mut [0u8; 1]);
        return;
    }
    assert_eq!(v["ack"], true);
    let _ = writeln!(s, "{}", json!({"begun": true}));
    match camerad {
        Camerad::Refuses => {
            let _ = writeln!(s, "{}", json!({"ok": false, "reason": "capture_failed"}));
        }
        Camerad::Long | Camerad::SlowStop => {
            // until the client hangs up
            let _ = s.read(&mut [0u8; 1]);
            log.lock().unwrap().push("given up".into());
        }
        _ => {
            let mut bytes = Vec::with_capacity(1920 * 1080 * 2);
            for row in 0..1080 {
                for col in 0..1920 {
                    bytes.extend_from_slice(&sensor(row, col).to_le_bytes());
                }
            }
            let _ = writeln!(s, "{}", json!({"ok": true, "count": 1}));
            let _ = s.write_all(&bytes);
        }
    }
}

fn camera(f: &Fakes) -> Camera {
    let c = Camera::new(f.camerad.clone(), f.optics.clone(), f.stock);
    assert_eq!(put(&c, "connected", &[("Connected", "True")]), Ok(Value::Null));
    c
}

fn request(method: &str, params: &[(&str, &str)], imagebytes: bool) -> Request {
    let params = params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    Request { method: method.into(), path: String::new(), params, imagebytes }
}

fn get(c: &Camera, member: &str) -> Value {
    c.handle(member, &request("GET", &[], false)).unwrap().unwrap_or_else(|e| panic!("{member}: {e:?}"))
}

fn put(c: &Camera, member: &str, params: &[(&str, &str)]) -> Reply {
    c.handle(member, &request("PUT", params, false)).unwrap()
}

fn expose(c: &Camera, seconds: &str, light: &str) -> Reply {
    put(c, "startexposure", &[("Duration", seconds), ("Light", light)])
}

fn until(what: &str, done: impl Fn() -> bool) {
    let t = Instant::now();
    while !done() {
        assert!(t.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn int(b: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

#[test]
fn it_says_what_the_sensor_is() {
    let f = fakes("is", Camerad::Works);
    let c = camera(&f);
    assert_eq!(c.kind(), ("camera", "Camera"));
    for (member, want) in [("cameraxsize", json!(1080)), ("cameraysize", json!(1920)), ("pixelsizex", json!(2.9)), ("sensortype", json!(2)), ("bayeroffsetx", json!(1)),
        ("bayeroffsety", json!(0)), ("maxadu", json!(65520)), ("maxbinx", json!(1)), ("gainmin", json!(0)), ("gainmax", json!(400)), ("exposuremax", json!(600.0)),
        ("hasshutter", json!(true)), ("canabortexposure", json!(true)), ("cansetccdtemperature", json!(false)), ("camerastate", json!(0)), ("imageready", json!(false)),
        ("numx", json!(1080)), ("numy", json!(1920)), ("interfaceversion", json!(3))] {
        assert_eq!(get(&c, member), want, "{member}");
    }
    assert!((get(&c, "ccdtemperature").as_f64().unwrap() - 12.5).abs() < 0.01);
    put(&c, "gain", &[("Gain", "200")]).unwrap();
    assert_eq!(get(&c, "gain"), json!(200));
    assert_eq!(put(&c, "gain", &[("Gain", "401")]).unwrap_err().0, INVALID_VALUE);
    assert_eq!(put(&c, "binx", &[("BinX", "2")]).unwrap_err().0, INVALID_VALUE);
}

#[test]
fn an_exposure_gives_the_frame_turned_as_the_saved_files_are() {
    let f = fakes("expose", Camerad::Works);
    let c = camera(&f);
    put(&c, "gain", &[("Gain", "120")]).unwrap();
    for (member, name, v) in [("startx", "StartX", "2"), ("starty", "StartY", "3"), ("numx", "NumX", "4"), ("numy", "NumY", "5")] {
        put(&c, member, &[(name, v)]).unwrap();
    }
    expose(&c, "0.5", "True").unwrap();
    until("ready", || get(&c, "imageready") == json!(true));
    assert_eq!(f.log.lock().unwrap().as_slice(), ["capture 500000 120"]);
    assert_eq!((get(&c, "camerastate"), get(&c, "lastexposureduration")), (json!(0), json!(0.5)));
    assert_eq!(get(&c, "lastexposurestarttime").as_str().unwrap().len(), 19);

    let (kind, b) = c.image(&request("GET", &[("ClientTransactionID", "9")], true)).unwrap();
    assert_eq!(kind, "application/imagebytes");
    // version, error, client transaction, data start, element Int32, sent as UInt16, rank 2, 4 x 5
    assert_eq!([int(&b, 0), int(&b, 4), int(&b, 8), int(&b, 16), int(&b, 20), int(&b, 24), int(&b, 28), int(&b, 32), int(&b, 36), int(&b, 40)], [1, 0, 9, 44, 2, 8, 2, 4, 5, 0]);
    assert_eq!(b.len(), 44 + 4 * 5 * 2);
    for x in 0..4 {
        for y in 0..5 {
            let at = 44 + (x * 5 + y) * 2;
            assert_eq!(u16::from_le_bytes([b[at], b[at + 1]]), sensor(1079 - (2 + x), 3 + y), "({x}, {y})");
        }
    }
    let (kind, body) = c.image(&request("GET", &[], false)).unwrap();
    assert!(kind.starts_with("application/json"));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!((v["ErrorNumber"].clone(), v["Type"].clone(), v["Rank"].clone()), (json!(0), json!(2), json!(2)));
    assert_eq!(v["Value"].as_array().unwrap().len(), 4);
    assert_eq!(v["Value"][0][0], json!(sensor(1077, 3)));
}

#[test]
fn a_dark_closes_the_wheel_and_opens_it_again() {
    let f = fakes("dark", Camerad::Works);
    let c = camera(&f);
    expose(&c, "1", "False").unwrap();
    until("ready", || get(&c, "imageready") == json!(true));
    until("wheel back", || f.log.lock().unwrap().len() == 3);
    assert_eq!(f.log.lock().unwrap().as_slice(), ["wheel 0", "capture 1000000 80", "wheel 1"]);
}

#[test]
fn the_app_has_the_camera_so_an_exposure_is_refused_at_once() {
    let f = fakes("held", Camerad::Held);
    let c = camera(&f);
    let t = Instant::now();
    let e = expose(&c, "1", "True").unwrap_err();
    assert_eq!(e.0, INVALID_OPERATION);
    assert!(e.1.contains("app"), "{}", e.1);
    assert!(t.elapsed() < Duration::from_secs(3));
    assert!(!c.exposing());
}

#[test]
fn abort_and_the_switch_off_give_the_camera_back() {
    let f = fakes("abort", Camerad::Long);
    let c = camera(&f);
    for stop in [0, 1] {
        c.allow_motion();
        expose(&c, "100", "False").unwrap();
        assert!(c.exposing());
        assert_eq!(expose(&c, "1", "True").unwrap_err().0, INVALID_OPERATION, "one at a time");
        until("capturing", || f.log.lock().unwrap().iter().filter(|l| l.starts_with("capture")).count() == stop + 1);
        assert_eq!(get(&c, "camerastate"), json!(2));
        if stop == 0 {
            put(&c, "abortexposure", &[]).unwrap();
        } else {
            c.stop_motion();
        }
        until("given up", || f.log.lock().unwrap().iter().filter(|l| *l == "given up").count() == stop + 1);
        until("wheel back", || f.log.lock().unwrap().iter().filter(|l| *l == "wheel 1").count() == stop + 1);
        assert_eq!((get(&c, "camerastate"), get(&c, "imageready"), c.exposing()), (json!(0), json!(false), false));
    }
}

#[test]
fn a_failed_capture_is_an_error_state_not_an_old_image() {
    let f = fakes("refuses", Camerad::Refuses);
    let c = camera(&f);
    expose(&c, "1", "True").unwrap();
    until("failed", || get(&c, "camerastate") == json!(5));
    // a client that only polls ImageReady must hear of it
    assert_eq!(c.handle("imageready", &request("GET", &[], false)).unwrap().unwrap_err().0, INVALID_OPERATION);
    let (_, body) = c.image(&request("GET", &[], false)).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["ErrorNumber"], json!(INVALID_OPERATION));
    assert!(!c.exposing());
}

#[test]
fn a_frame_outside_the_sensor_or_a_time_out_of_range_is_invalid() {
    let f = fakes("range", Camerad::Works);
    let c = camera(&f);
    assert_eq!(expose(&c, "601", "True").unwrap_err().0, INVALID_VALUE);
    assert_eq!(expose(&c, "-1", "True").unwrap_err().0, INVALID_VALUE);
    put(&c, "startx", &[("StartX", "1000")]).unwrap();
    assert_eq!(expose(&c, "1", "True").unwrap_err().0, INVALID_VALUE);
    assert!(f.log.lock().unwrap().is_empty());
}

#[test]
fn a_capture_the_app_got_ahead_of_is_given_up_in_seconds() {
    let f = fakes("queued", Camerad::Queued);
    let c = camera(&f);
    let t = Instant::now();
    expose(&c, "600", "True").unwrap();
    until("given up", || get(&c, "camerastate") == json!(5));
    assert!(t.elapsed() < Duration::from_secs(5));
    assert!(!c.exposing());
}

#[test]
fn a_wheel_that_is_busy_is_asked_again_to_open() {
    let f = fakes("busywheel", Camerad::Works);
    let c = camera(&f);
    f.busy.store(2, std::sync::atomic::Ordering::SeqCst);
    expose(&c, "1", "False").unwrap();
    until("ready", || get(&c, "imageready") == json!(true));
    until("wheel back", || f.log.lock().unwrap().last().unwrap() == "wheel 1");
}

#[test]
fn the_client_that_started_an_exposure_takes_it_down_by_disconnecting() {
    let f = fakes("owner", Camerad::Long);
    let c = camera(&f);
    assert_eq!(put(&c, "connected", &[("Connected", "True"), ("ClientID", "7")]), Ok(Value::Null));
    put(&c, "startexposure", &[("Duration", "100"), ("Light", "True"), ("ClientID", "7")]).unwrap();
    // another client, still connected, must not keep it running
    put(&c, "connected", &[("Connected", "False"), ("ClientID", "7")]).unwrap();
    until("given up", || !c.exposing());
}

#[test]
fn a_refused_exposure_keeps_the_last_image() {
    let f = fakes("keeps", Camerad::Works);
    let c = camera(&f);
    expose(&c, "1", "True").unwrap();
    until("ready", || get(&c, "imageready") == json!(true));
    // the camera daemon goes: the next start is refused and the picture stays
    std::fs::remove_file(&f.camerad).unwrap();
    assert_eq!(expose(&c, "1", "True").unwrap_err().0, freestar_alpaca::alpaca::NOT_CONNECTED);
    assert_eq!(get(&c, "imageready"), json!(true));
    assert!(!c.exposing());
}

#[test]
fn an_exposure_right_after_an_abort_waits_for_the_sensor_to_stop() {
    let f = fakes("slowstop", Camerad::SlowStop);
    let c = camera(&f);
    expose(&c, "100", "True").unwrap();
    until("capturing", || f.log.lock().unwrap().iter().any(|l| l.starts_with("capture")));
    put(&c, "abortexposure", &[]).unwrap();
    until("given up", || f.log.lock().unwrap().iter().any(|l| l == "given up"));
    assert_eq!(expose(&c, "100", "True"), Ok(Value::Null));
    c.stop_motion();
}

#[test]
fn an_exposure_waits_while_the_front_holds_the_camera_for_the_app() {
    let f = fakes("hold", Camerad::Works);
    let c = camera(&f);
    c.hold(Duration::from_millis(300));
    assert_eq!(expose(&c, "0.1", "True").unwrap_err().0, freestar_alpaca::alpaca::INVALID_OPERATION);
    std::thread::sleep(Duration::from_millis(350));
    assert_eq!(expose(&c, "0.1", "True"), Ok(Value::Null), "a hold that is not renewed ends");
}

#[test]
fn an_imager_that_does_not_answer_is_not_called_the_guider() {
    let gone = freestar_alpaca::guider::Guider::imager("127.0.0.1:1".parse().unwrap());
    assert!(gone.call("get_sensor_temperature", Value::Null).unwrap_err().1.contains("the imager does not answer"));
}

#[test]
fn a_frame_too_big_is_taken_when_set_and_refused_when_exposed() {
    let f = fakes("toobig", Camerad::Works);
    let c = camera(&f);
    put(&c, "numy", &[("NumY", "5000")]).unwrap();
    assert_eq!(expose(&c, "1", "True").unwrap_err().0, INVALID_VALUE);
    assert_eq!(put(&c, "numy", &[("NumY", "-1")]).unwrap_err().0, INVALID_VALUE);
}

#[test]
fn a_client_that_connects_finds_no_picture_of_the_last_one() {
    let f = fakes("stale", Camerad::Works);
    let c = camera(&f); // connected already
    expose(&c, "0.5", "True").unwrap();
    until("ready", || get(&c, "imageready") == json!(true));
    put(&c, "connected", &[("Connected", "False")]).unwrap();
    put(&c, "connected", &[("Connected", "True")]).unwrap();
    assert_eq!(get(&c, "imageready"), json!(false));
}
