// SPDX-License-Identifier: GPL-3.0-or-later
use freestar_alpaca::alpaca::Reply;
use freestar_alpaca::http::Request;
use freestar_alpaca::server::{Device, Service};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Nothing {
    stopped: AtomicUsize,
}

impl Device for Nothing {
    fn handle(&self, member: &str, _req: &Request) -> Result<Reply, u16> {
        match member {
            "connected" => Ok(Ok(json!(true))),
            _ => Err(400),
        }
    }
    fn stop_motion(&self) {
        self.stopped.fetch_add(1, Ordering::SeqCst);
    }
}

fn config(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("alpaca-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.join("alpaca.json")
}

fn service(path: &std::path::Path, device: Arc<Nothing>) -> Arc<Service> {
    Service::new(Arc::new(freestar_alpaca::config::Store::load(path)), "127.0.0.1:0".parse().unwrap(), "127.0.0.1:0".parse().unwrap(), vec![device])
}

/// Sends `raw` and returns the status and body.
fn http(port: u16, raw: &str) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let _ = s.write_all(raw.as_bytes());
    let mut r = BufReader::new(s);
    let mut line = String::new();
    if r.read_line(&mut line).unwrap_or(0) == 0 {
        return (0, String::new());
    }
    let status = line.split(' ').nth(1).unwrap().parse().unwrap();
    let mut len = 0;
    loop {
        let mut h = String::new();
        r.read_line(&mut h).unwrap();
        if h.trim().is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).unwrap();
    (status, String::from_utf8(body).unwrap())
}

fn get(port: u16, path: &str) -> (u16, Value) {
    let (status, body) = http(port, &format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n"));
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

#[test]
fn ports_are_closed_until_the_switch_is_on_and_after_off() {
    let device = Arc::new(Nothing::default());
    let s = service(&config("switch"), device.clone());
    assert!(!s.enabled() && s.ports().is_none());
    s.set_enabled(true).unwrap();
    let (port, _) = s.ports().unwrap();
    assert_eq!(get(port, "/management/apiversions").1["Value"], json!([1]));
    let held = TcpStream::connect(("127.0.0.1", port)).unwrap();
    held.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.set_enabled(false).unwrap();
    assert_eq!(device.stopped.load(Ordering::SeqCst), 1);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    assert_eq!((&held).read(&mut [0; 8]).unwrap_or(0), 0, "an open connection is closed too");
}

#[test]
fn the_switch_survives_a_restart() {
    let path = config("restart");
    service(&path, Arc::default()).set_enabled(true).unwrap();
    assert!(service(&path, Arc::default()).enabled());
}

#[test]
fn discovery_answers_only_its_own_message() {
    let s = service(&config("discovery"), Arc::default());
    s.set_enabled(true).unwrap();
    let (port, disco) = s.ports().unwrap();
    let u = UdpSocket::bind("127.0.0.1:0").unwrap();
    u.set_read_timeout(Some(Duration::from_millis(600))).unwrap();
    u.send_to(b"hello", ("127.0.0.1", disco)).unwrap();
    let mut buf = [0; 128];
    assert!(u.recv_from(&mut buf).is_err());
    u.send_to(b"alpacadiscovery1", ("127.0.0.1", disco)).unwrap();
    let n = u.recv_from(&mut buf).unwrap().0;
    assert_eq!(serde_json::from_slice::<Value>(&buf[..n]).unwrap(), json!({"AlpacaPort": port}));
}

#[test]
fn management_lists_one_telescope() {
    let s = service(&config("management"), Arc::default());
    s.set_enabled(true).unwrap();
    let port = s.ports().unwrap().0;
    let (status, v) = get(port, "/management/v1/configureddevices?ClientTransactionID=7");
    assert_eq!((status, v["ClientTransactionID"].as_u64(), v["ErrorNumber"].as_u64()), (200, Some(7), Some(0)));
    let d = v["Value"].as_array().unwrap();
    assert_eq!((d.len(), &d[0]["DeviceType"], &d[0]["DeviceNumber"]), (1, &json!("Telescope"), &json!(0)));
    assert!(d[0]["UniqueID"].as_str().unwrap().len() >= 16);
    assert!(get(port, "/management/v1/description").1["Value"]["ServerName"].is_string());
    assert_eq!(get(port, "/api/v1/telescope/0/connected").1["Value"], json!(true));
}

#[test]
fn junk_requests_get_400_and_others_are_still_served() {
    let s = service(&config("junk"), Arc::default());
    s.set_enabled(true).unwrap();
    let port = s.ports().unwrap().0;
    assert_eq!(get(port, "/nothing").0, 404);
    assert_eq!(get(port, "/api/v1/camera/0/connected").0, 400);
    assert_eq!(get(port, "/api/v1/telescope/1/connected").0, 400);
    assert_eq!(http(port, "PUT /api/v1/telescope/0/connected HTTP/1.1\r\nContent-Length: 999999\r\n\r\n").0, 400);
    assert_eq!(http(port, "PUT /api/v1/telescope/0/connected HTTP/1.1\r\n\r\n").0, 400);
    assert_eq!(http(port, &format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(20_000))).0, 400);
    // a sender that stops half way does not hold up anyone else, and is let go
    let mut slow = TcpStream::connect(("127.0.0.1", port)).unwrap();
    slow.write_all(b"GET /management/apiver").unwrap();
    assert_eq!(get(port, "/management/apiversions").0, 200);
    let t = Instant::now();
    slow.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let _ = slow.read_to_end(&mut Vec::new());
    assert!(t.elapsed() < Duration::from_secs(12));
}

#[test]
fn the_control_call_turns_it_on_and_reports_it() {
    let s = service(&config("control"), Arc::default());
    let call = |v| freestar_alpaca::control::call(&s, &v);
    assert_eq!(call(json!({"id": 1, "method": "get_setting"}))["result"], json!({"alpaca_enable": false, "exposing": false}));
    assert_eq!(call(json!({"id": 2, "method": "set_setting", "params": {"alpaca_enable": true}}))["code"], 0);
    assert!(s.ports().is_some());
    assert_eq!(call(json!({"id": 3, "method": "set_setting", "params": {"alpaca_enable": 1}}))["code"], 106);
}

/// A stand-in for the stock imager's loopback 4700: says whether its Alpaca is on and records what it is told.
fn stock(on: bool) -> (std::net::SocketAddr, Arc<std::sync::Mutex<Vec<String>>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let told: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let t = told.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut out = s.try_clone().unwrap();
            for line in BufReader::new(s).lines().map_while(Result::ok) {
                let v: Value = serde_json::from_str(&line).unwrap();
                if v["method"] == "set_setting" {
                    t.lock().unwrap().push(v["params"].to_string());
                }
                let _ = write!(out, "{}\r\n", json!({"code": 0, "result": {"alpaca_enable": on}, "id": v["id"]}));
            }
        }
    });
    (addr, told)
}

#[test]
fn a_stock_server_left_on_is_switched_off_and_ours_takes_its_place() {
    let (addr, told) = stock(true);
    let s = service(&config("takeover"), Arc::default());
    assert!(s.take_over(&freestar_alpaca::guider::Guider::new(addr)));
    assert_eq!(*told.lock().unwrap(), [r#"{"alpaca_enable":false}"#]);
    assert!(s.enabled() && s.ports().is_some());
}

#[test]
fn a_stock_server_that_is_off_leaves_the_switch_as_it_was() {
    let (addr, told) = stock(false);
    let s = service(&config("takeover-off"), Arc::default());
    assert!(s.take_over(&freestar_alpaca::guider::Guider::new(addr)));
    assert!(told.lock().unwrap().is_empty() && !s.enabled());
    // and while stock does not answer, it is asked again later
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    assert!(!s.take_over(&freestar_alpaca::guider::Guider::new(gone)));
}

#[test]
fn a_switch_the_user_turned_off_meanwhile_stays_off_when_stocks_is_taken_over() {
    let (addr, told) = stock(true);
    let s = service(&config("takeover-asked"), Arc::default());
    freestar_alpaca::control::call(&s, &json!({"id": 1, "method": "set_setting", "params": {"alpaca_enable": false}}));
    assert!(s.take_over(&freestar_alpaca::guider::Guider::new(addr)));
    assert_eq!(*told.lock().unwrap(), [r#"{"alpaca_enable":false}"#]);
    assert!(!s.enabled() && s.ports().is_none());
}

struct Imaging;

impl Device for Imaging {
    fn kind(&self) -> (&'static str, &'static str) {
        ("camera", "Camera")
    }
    fn handle(&self, _: &str, _: &Request) -> Result<Reply, u16> {
        Ok(Ok(json!("camera")))
    }
    fn stop_motion(&self) {}
    fn exposing(&self) -> bool {
        true
    }
    fn image(&self, req: &Request) -> Option<(&'static str, Vec<u8>)> {
        Some(if req.imagebytes { ("application/imagebytes", vec![0, 1, 2, 255]) } else { ("application/json", b"{}".to_vec()) })
    }
}

#[test]
fn each_device_is_listed_and_answered_on_its_own_path_and_an_image_is_bytes() {
    let store = Arc::new(freestar_alpaca::config::Store::load(&config("two")));
    let local = "127.0.0.1:0".parse().unwrap();
    let s = Service::new(store, local, local, vec![Arc::new(Nothing::default()), Arc::new(Imaging)]);
    s.set_enabled(true).unwrap();
    let port = s.ports().unwrap().0;
    let ask = |path: &str, accept: &str| {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(c, "GET {path} HTTP/1.1\r\nAccept: {accept}\r\nConnection: close\r\n\r\n").unwrap();
        c.shutdown(std::net::Shutdown::Write).unwrap();
        let mut all = Vec::new();
        c.read_to_end(&mut all).unwrap();
        let at = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (String::from_utf8_lossy(&all[..at]).into_owned(), all[at + 4..].to_vec())
    };
    let devices: Value = serde_json::from_slice(&ask("/management/v1/configureddevices", "*/*").1).unwrap();
    let devices = devices["Value"].as_array().unwrap();
    assert_eq!(devices.iter().map(|d| d["DeviceType"].as_str().unwrap()).collect::<Vec<_>>(), ["Telescope", "Camera"]);
    assert_ne!(devices[0]["UniqueID"], devices[1]["UniqueID"]);
    let body: Value = serde_json::from_slice(&ask("/api/v1/camera/0/name", "*/*").1).unwrap();
    assert_eq!(body["Value"], json!("camera"));
    let (head, body) = ask("/api/v1/camera/0/imagearray", "application/imagebytes, application/json");
    assert!(head.contains("Content-Type: application/imagebytes"), "{head}");
    assert_eq!(body, [0, 1, 2, 255]);
    assert!(s.exposing());
}

#[test]
fn idle_connections_do_not_lock_out_a_new_client() {
    let s = service(&config("idle"), Arc::default());
    s.set_enabled(true).unwrap();
    let port = s.ports().unwrap().0;
    let _idle: Vec<_> = (0..16).map(|_| TcpStream::connect(("127.0.0.1", port)).unwrap()).collect();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(get(port, "/management/apiversions").0, 200);
}
