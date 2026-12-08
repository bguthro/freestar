// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::mount::StreamSerial;
use serde_json::json;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Answers each whole write by exact text; logs writes.
fn guider(script: &'static [(&'static str, &'static str)]) -> (Guider, Arc<Mutex<Vec<String>>>) {
    let (a, mut b) = UnixStream::pair().unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let l = log.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 128];
        loop {
            let n = match b.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            let s = String::from_utf8_lossy(&buf[..n]).into_owned();
            l.lock().unwrap().push(s.clone());
            if let Some((_, r)) = script.iter().find(|(k, _)| *k == s) {
                let _ = b.write_all(r.as_bytes());
            }
        }
    });
    let mount = Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_millis(150));
    (Guider::new(mount, "Seestar S50"), log)
}

fn req(method: &str) -> Request {
    Request { method: method.into(), id: json!(1), params: serde_json::Value::Null }
}

fn hub_with_listener() -> (Arc<Hub>, std::net::TcpStream) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
    let (s, _) = l.accept().unwrap();
    c.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    // register the server side of the pair as a client of the hub through the public spawn path is overkill:
    // the hub is exercised in server tests; here we only need to see what the handler broadcasts.
    let hub = Hub::new();
    hub.add_for_test(s);
    (hub, c)
}

const EQU: &[(&str, &str)] = &[
    (":GR#", "03:11:16#"),
    (":GD#:GFR2#:GFD2#", "-90*00:00#0#-3686400#"),
    (":GU#", "n01#"),
    (":GAT#", "e5#"),
];

#[test]
fn equ_coord_reply_has_six_decimals_and_the_serial_order_observed() {
    let (g, log) = guider(EQU);
    let (hub, _c) = hub_with_listener();
    let ok = g.call(&req("scope_get_equ_coord"), &hub).unwrap();
    assert_eq!(ok.result, "{\"ra\":3.187778,\"dec\":-90.000000}");
    assert_eq!(*log.lock().unwrap(), vec![":GR#", ":GD#:GFR2#:GFD2#", ":GU#", ":GAT#"]);
}

#[test]
fn equ_coord_emits_scopetrack_before_the_reply_when_the_mount_reports_below_horizon() {
    use std::io::BufRead;
    let (g, _log) = guider(EQU);
    let (hub, c) = hub_with_listener();
    g.call(&req("scope_get_equ_coord"), &hub).unwrap();
    let mut line = String::new();
    std::io::BufReader::new(c).read_line(&mut line).unwrap();
    assert!(line.starts_with("{\"Event\":\"ScopeTrack\",\"Timestamp\":\""));
    assert!(line.contains("\"state\":\"off\",\"tracking\":false,\"manual\":false,\"error\":\"below horizon\",\"code\":270,\"route\":[]}"));
    assert!(!line.contains("jsonrpc"));
}

#[test]
fn track_state_false_carries_the_reason_members() {
    let (g, _l) = guider(&[(":GU#", "n01#"), (":GAT#", "e5#")]);
    let (hub, _c) = hub_with_listener();
    let ok = g.call(&req("scope_get_track_state"), &hub).unwrap();
    assert_eq!(ok.result, "false");
    assert_eq!(ok.extra, vec![("track_error".to_string(), "\"below horizon\"".to_string()), ("track_code".to_string(), "270".to_string())]);
    let (g, _l) = guider(&[(":GU#", "G01#")]);
    assert_eq!(g.call(&req("scope_get_track_state"), &hub).unwrap().result, "true");
}

#[test]
fn state_horiz_moving_mode_pierside_trackmode_slew() {
    let (g, _l) = guider(&[
        (":GA#", "-42*30:01#"),
        (":GZ#", "000*00:00#"),
        (":GR#", "03:11:16#"),
        (":GD#:GFR2#:GFD2#", "-90*00:00#0#-3686400#"),
        (":GU#", "G05#"),
        (":Gm#", "?#"),
        (":GT#", "0#"),
    ]);
    let (hub, _c) = hub_with_listener();
    assert_eq!(g.call(&req("scope_get_state"), &hub).unwrap().result, "{\"alt\":-42.500278,\"az\":0.000000,\"ra\":3.187778,\"dec\":-90.000000}");
    assert_eq!(g.call(&req("scope_get_horiz_coord"), &hub).unwrap().result, "[-42.500278,0.000000]");
    assert_eq!(g.call(&req("scope_is_moving"), &hub).unwrap().result, "\"move\"");
    assert_eq!(g.call(&req("scope_get_mode"), &hub).unwrap().result, "\"eq\"");
    assert_eq!(g.call(&req("scope_get_pierside"), &hub).unwrap().result, "\"unknown\"");
    assert_eq!(g.call(&req("scope_get_track_mode"), &hub).unwrap().result, "{\"name\":\"Sidereal\",\"list\":[\"Sidereal\",\"Solar\",\"Lunar\"],\"index\":0}");
    assert_eq!(
        g.call(&req("scope_get_slew_rate"), &hub).unwrap().result,
        "{\"list\":[\"1X\",\"2X\",\"4X\",\"8X\",\"20X\",\"60X\",\"MAX/2\",\"MAX\"],\"index\":7}"
    );
}

#[test]
fn is_moving_maps_the_last_status_digit() {
    for (status, name) in [("n00", "none"), ("n01", "none"), ("n02", "ScopeGoto"), ("n03", "move"), ("n04", "ScopeHome"), ("n06", "clear_backlash")] {
        assert_eq!(Guider::move_name(status), name);
    }
}

#[test]
fn abort_writes_q_and_does_not_wait_for_a_reply() {
    let (g, log) = guider(&[]);
    let (hub, _c) = hub_with_listener();
    assert_eq!(g.call(&req("scope_abort_slew"), &hub).unwrap().result, "0");
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(*log.lock().unwrap(), vec![":Q#"]);
}

#[test]
fn a_dead_mount_is_a_clean_error_and_unknown_methods_are_103() {
    let (g, _l) = guider(&[]);
    let (hub, _c) = hub_with_listener();
    assert_eq!(g.call(&req("scope_is_moving"), &hub).unwrap_err().0, 519);
    assert_eq!(g.call(&req("get_device_state"), &hub).unwrap_err(), (103, "method not found".to_string()));
    let off = Guider::new(Mount::new(None), "Seestar S50");
    assert_eq!(off.call(&req("scope_get_mode"), &hub).unwrap_err().0, 315);
}
