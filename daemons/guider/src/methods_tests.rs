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
    (Guider::new(Arc::new(mount), "Seestar S50"), log)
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
        (":GA#", "-12*30:01#"),
        (":GZ#", "000*00:00#"),
        (":GR#", "03:11:16#"),
        (":GD#:GFR2#:GFD2#", "-90*00:00#0#-3686400#"),
        (":GU#", "G05#"),
        (":Gm#", "?#"),
        (":GT#", "0#"),
    ]);
    let (hub, _c) = hub_with_listener();
    assert_eq!(g.call(&req("scope_get_state"), &hub).unwrap().result, "{\"alt\":-12.500278,\"az\":0.000000,\"ra\":3.187778,\"dec\":-90.000000}");
    assert_eq!(g.call(&req("scope_get_horiz_coord"), &hub).unwrap().result, "[-12.500278,0.000000]");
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
    let off = Guider::new(Arc::new(Mount::new(None)), "Seestar S50");
    assert_eq!(off.call(&req("scope_get_mode"), &hub).unwrap_err().0, 315);
}

fn call(g: &Guider, method: &str, params: serde_json::Value) -> Result<Success, Failure> {
    let (hub, _c) = hub_with_listener();
    g.call(&Request { method: method.into(), id: json!(1), params }, &hub)
}

#[test]
fn the_imagers_connect_checks_are_satisfied_lexically() {
    let (g, _l) = guider(&[(":GU#", "G01#")]);
    assert_eq!(call(&g, "get_connected", serde_json::Value::Null).unwrap().result, "{\"mount\":0,\"mount_name\":\"Seestar S50\"}");
    let r = protocol::reply_ok("scope_get_mode", &json!(273), &call(&g, "scope_get_mode", serde_json::Value::Null).unwrap().result);
    assert!(r.contains("\"result\":\"eq\""));
    let r = protocol::reply_ok("speed_move_ratio", &json!(1228), &call(&g, "speed_move_ratio", json!({"cam_id":0,"pix_scale":2.4,"sel_wide_cam":0})).unwrap().result);
    assert!(r.contains("\"result\":0"));
    let off = Guider::new(Arc::new(Mount::new(None)), "Seestar S50");
    assert_eq!(call(&off, "get_connected", serde_json::Value::Null).unwrap().result, "{}");
}

#[test]
fn constants_and_settings_match_the_observed_texts() {
    let (g, _l) = guider(&[]);
    assert_eq!(call(&g, "test_connection", serde_json::Value::Null).unwrap().result, "\"server connected!\"");
    assert_eq!(call(&g, "get_app_state", serde_json::Value::Null).unwrap().result, "\"Stopped\"");
    let s = call(&g, "get_setting", serde_json::Value::Null).unwrap().result;
    assert!(s.starts_with("{\"focallength\":0,\"cali_dur\":2000,") && s.ends_with("\"snap_mode\":false}") && s.contains("\"min_star_hfd\":1.000000"));
    assert_eq!(call(&g, "get_mount_list", serde_json::Value::Null).unwrap().result, "[\"Seestar S50\"]");
    assert_eq!(call(&g, "scan_am5", serde_json::Value::Null).unwrap_err().0, 210);
}

#[test]
fn set_setting_and_speed_move_ratio_validate_params() {
    let (g, _l) = guider(&[]);
    assert_eq!(call(&g, "set_setting", json!({"guest_mode":true})).unwrap().result, "0");
    assert_eq!(call(&g, "set_setting", json!({"guest_mode":"yes"})).unwrap_err().0, 106);
    assert_eq!(call(&g, "set_setting", json!([true])).unwrap_err().0, 107);
    assert_eq!(call(&g, "speed_move_ratio", json!({"cam_id":0,"pix_scale":"x","sel_wide_cam":0})).unwrap_err().0, 108);
    assert_eq!(call(&g, "speed_move_ratio", json!({"cam_id":2,"pix_scale":1.0,"sel_wide_cam":0})).unwrap_err().0, 109);
    assert_eq!(call(&g, "speed_move_ratio", json!({"cam_id":0,"pix_scale":1.0})).unwrap_err().0, 106);
    assert_eq!(call(&g, "speed_move_ratio", json!(null)).unwrap_err().0, 107);
}

#[test]
fn the_ratio_is_minus_one_unless_the_wide_camera_is_selected_and_both_scales_are_known() {
    let (g, _l) = guider(&[]);
    call(&g, "speed_move_ratio", json!({"cam_id":0,"pix_scale":2.0,"sel_wide_cam":0})).unwrap();
    assert_eq!(g.state.lock().unwrap().ratio, -1.0);
    assert_eq!(call(&g, "speed_move_ratio", json!({"cam_id":0,"pix_scale":2.0,"sel_wide_cam":1})).unwrap_err().0, 300);
    call(&g, "speed_move_ratio", json!({"cam_id":1,"pix_scale":4.0,"sel_wide_cam":true})).unwrap();
    assert_eq!(g.state.lock().unwrap().ratio, 0.5);
    assert_eq!(g.state.lock().unwrap().pix_scale, [Some(2.0), Some(4.0)]);
}

#[test]
fn flip_calibration_is_unregistered_like_the_32_bit_guider() {
    let (g, _l) = guider(&[]);
    assert_eq!(call(&g, "flip_calibration", serde_json::Value::Null).unwrap_err(), (103, "method not found".to_string()));
}
