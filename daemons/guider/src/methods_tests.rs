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
    // the mount numbers them sidereal, lunar, solar (seen on the unit); the reply keeps stock's list
    assert_eq!((track_mode_index(0), track_mode_index(1), track_mode_index(2), track_mode_index(9)), (0, 2, 1, 2));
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

// ---- setters observed in capture B (docs/validation/guider-reference.md, "Setters (capture B)") ----

/// A mount that splits input on `#`, logs each command, and answers from per-command queues (the last answer
/// repeats). An answer with no `#` is a one-byte acknowledgment.
fn scripted(script: &[(&str, &[&str])]) -> (Arc<Mount>, Arc<Mutex<Vec<String>>>) {
    let (a, mut b) = UnixStream::pair().unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let l = log.clone();
    let mut script: std::collections::HashMap<String, Vec<String>> =
        script.iter().map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect())).collect();
    std::thread::spawn(move || {
        let mut pending = String::new();
        let mut buf = [0u8; 128];
        loop {
            let n = match b.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            pending.push_str(&String::from_utf8_lossy(&buf[..n]));
            while let Some(i) = pending.find('#') {
                let cmd: String = pending.drain(..=i).collect();
                l.lock().unwrap().push(cmd.clone());
                if let Some(q) = script.get_mut(&cmd) {
                    let r = if q.len() > 1 { q.remove(0) } else { q[0].clone() };
                    let _ = b.write_all(r.as_bytes());
                }
            }
        }
    });
    (Arc::new(Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_millis(300))), log)
}

fn settle() {
    std::thread::sleep(Duration::from_millis(80));
}

fn event_lines(c: std::net::TcpStream, n: usize) -> Vec<String> {
    use std::io::BufRead;
    c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut r = std::io::BufReader::new(c);
    (0..n)
        .map(|_| {
            let mut s = String::new();
            r.read_line(&mut s).unwrap();
            s
        })
        .collect()
}

#[test]
fn speed_move_writes_the_observed_commands_and_the_stop_writes_four_aborts() {
    let (m, log) = scripted(&[(":GU#", &["nNHG010404000#"])]);
    let g = Guider::new(m, "Seestar S50");
    assert_eq!(call(&g, "scope_speed_move", json!({"percent":10,"angle":0,"level":1,"dur_sec":1})).unwrap().result, "0");
    settle();
    assert_eq!(*log.lock().unwrap(), vec![":Rvr144.00#", ":MTe01#", ":Qn#", ":GU#"]);
    log.lock().unwrap().clear();
    assert_eq!(call(&g, "scope_speed_move", json!({"percent":0,"angle":0,"level":1,"dur_sec":1})).unwrap().result, "0");
    settle();
    assert_eq!(*log.lock().unwrap(), vec![":Qe#", ":Qn#", ":Qe#", ":Qn#"]);
}

/// Joystick requests with the commands the stock guider wrote for them (strace of the serial line on a stock boot,
/// 2026-12-14, the owner driving the app's joystick; docs/validation/guider-reference.md, "Joystick and open arm").
/// Each axis is its own rate command and timed move, or a quick stop when the stick has no part on that axis.
#[test]
fn joystick_requests_become_the_commands_the_stock_guider_wrote() {
    for (percent, angle, level, want) in [
        (1.0, 18, 0, &[":Rvr0.61#", ":MTe03#", ":Rvd0.20#", ":MTn03#"][..]),
        (46.0, 13, 0, &[":Rvr28.69#", ":MTe03#", ":Rvd6.62#", ":MTn03#"]),
        (100.0, 90, 0, &[":Qe#", ":Rvd64.00#", ":MTn03#"]),
        (100.0, 181, 0, &[":Rvr63.99#", ":MTw03#", ":Rvd1.12#", ":MTs03#"]),
        (1.0, 180, 0, &[":Rvr0.64#", ":MTw03#", ":Qn#"]),
        (100.0, 270, 1, &[":Qe#", ":Rvd1440.00#", ":MTs03#"]),
        (100.0, 136, 1, &[":Rvr1035.85#", ":MTw03#", ":Rvd1000.31#", ":MTn03#"]),
        (100.0, 308, 1, &[":Rvr886.55#", ":MTe03#", ":Rvd1134.74#", ":MTs03#"]),
        (11.0, 269, 1, &[":Rvr2.76#", ":MTw03#", ":Rvd158.38#", ":MTs03#"]),
        (2.0, 0, 1, &[":Rvr28.80#", ":MTe03#", ":Qn#"]),
        (10.0, 0, 1, &[":Rvr144.00#", ":MTe01#", ":Qn#"]),
        (150.0, 90, 0, &[":Qe#", ":Rvd64.00#", ":MTn03#"]),
        (150.0, 90, 1, &[":Qe#", ":Rvd1440.00#", ":MTn03#"]),
    ] {
        let dur = if want[1] == ":MTe01#" { 1 } else { 3 };
        assert_eq!(super::joystick_commands(percent, angle as f64, level, dur).unwrap(), want, "{percent} {angle} {level}");
    }
    assert_eq!(super::joystick_commands(100.0, 0.0, 2, 3), None, "a level nobody has seen");
}

#[test]
fn speed_move_drives_both_axes_and_refuses_what_was_never_observed() {
    let (m, log) = scripted(&[(":GU#", &["nNHG010404000#"])]);
    let g = Guider::new(m, "Seestar S50");
    assert_eq!(call(&g, "scope_speed_move", json!({"percent":100,"angle":90,"level":0,"dur_sec":3})).unwrap().result, "0");
    settle();
    assert_eq!(*log.lock().unwrap(), vec![":Qe#", ":Rvd64.00#", ":MTn03#", ":GU#"]);
    for p in [json!({"percent":10,"angle":0,"level":3,"dur_sec":1}), json!({"percent":-10,"angle":0,"level":1,"dur_sec":1}), json!({"percent":10,"angle":0,"level":1,"dur_sec":0}), json!({"percent":10,"angle":0,"level":1,"dur_sec":100})] {
        assert_eq!(call(&g, "scope_speed_move", p).unwrap_err().0, 210);
    }
    assert_eq!(call(&g, "scope_speed_move", json!({"percent":10,"angle":0,"level":"x","dur_sec":1})).unwrap_err().0, 104);
    assert_eq!(call(&g, "scope_speed_move", json!([1])).unwrap_err().0, 107);
    settle();
    assert_eq!(log.lock().unwrap().len(), 4, "nothing more is written to the mount for a refused move");
}

/// Open arm, as the stock guider did it (same strace): `:R9#`, `:Mn#`, then `:GDd#` (the altitude) and `:GU#` about every
/// 550 ms, and `:Q#` on the poll that first read an altitude of 0 or more; complete once the status shows the mount idle.
#[test]
fn move_to_horizon_climbs_at_rate_9_stops_at_zero_altitude_and_reports_the_events() {
    let (m, log) = scripted(&[
        (":GDd#", &["-90.0000#", "-9.1406#", "-2.6641#", "0.5863#", "1.7707#"]),
        (":GU#", &["nhZ018401093#", "nhZ018401093#", "nhZ018401093#", "nhZ018413093#", "nNZ018400090#"]),
    ]);
    let (hub, c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
    assert_eq!(g.call(&req("scope_move_to_horizon"), &hub).unwrap().result, "0");
    assert_eq!(g.call(&req("scope_is_moving"), &hub).unwrap().result, "\"ScopeMoveToHorizon\"");
    assert_eq!(g.call(&req("scope_move_to_horizon"), &hub).unwrap_err().0, 203, "not while it is moving");
    let ev = event_lines(c, 2);
    assert!(ev[0].contains("{\"Event\":\"ScopeMoveToHorizon\"") && ev[0].contains("\"state\":\"working\",\"lapse_ms\":0,\"close\":true}"), "{}", ev[0]);
    assert!(ev[1].contains("\"state\":\"complete\"") && ev[1].contains("\"close\":false}"), "{}", ev[1]);
    settle();
    assert_eq!(g.call(&req("scope_is_moving"), &hub).unwrap().result, "\"none\"");
    let l = log.lock().unwrap();
    assert_eq!(&l[..3], &[":GDd#", ":R9#", ":Mn#"], "the altitude is read before anything moves");
    assert_eq!(l.iter().filter(|c| *c == ":Q#").count(), 1);
    let q = l.iter().position(|c| c == ":Q#").unwrap();
    assert_eq!(l[..q].iter().filter(|c| *c == ":GDd#").count(), 4, "stopped on the poll that read 0.5863, not before");
    // D92: the mount keeps `:R9#`'s top rate, and a timed move whose own rate command is lost would run at it (4 degrees in 1 s)
    let idle = l.iter().rposition(|c| c == ":GU#").unwrap();
    let slow: Vec<_> = l.iter().enumerate().filter(|(_, c)| c.starts_with(":Rv")).collect();
    assert_eq!(slow.iter().map(|(_, c)| c.as_str()).collect::<Vec<_>>(), [":Rvr1.00#", ":Rvd1.00#"]);
    assert!(slow.iter().all(|(i, _)| *i > q) && idle > q, "sent once the arm has stopped, not while it moves: {l:?}");
}

#[test]
fn an_abort_during_the_climb_keeps_the_watcher_from_sending_its_own_stop_when_the_altitude_reaches_zero() {
    // review R10: the watcher goes on after an abort, and its `:Q#` at altitude 0 would stop whatever movement came after the abort
    let (m, log) = scripted(&[
        (":GDd#", &["-90.0000#", "-9.1406#", "-2.6641#", "-2.6641#", "0.5863#", "1.7707#"]),
        (":GU#", &["nhZ018401093#"]),
    ]);
    let (hub, _c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(40));
    assert_eq!(g.call(&req("scope_move_to_horizon"), &hub).unwrap().result, "0");
    g.call(&req("scope_abort_slew"), &hub).unwrap();
    std::thread::sleep(Duration::from_millis(400)); // long enough for the altitude to read 0.5863
    let l = log.lock().unwrap();
    assert!(l.iter().filter(|c| *c == ":GDd#").count() >= 5, "the watcher must have read past zero: {l:?}");
    assert_eq!(l.iter().filter(|c| *c == ":Q#").count(), 1, "only the abort's own stop: {l:?}");
}

#[test]
fn move_to_horizon_with_the_arm_already_open_moves_nothing_and_still_completes() {
    let (m, log) = scripted(&[(":GDd#", &["10.3953#"]), (":GU#", &["nNZ018400090#"])]);
    let (hub, c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
    assert_eq!(g.call(&req("scope_move_to_horizon"), &hub).unwrap().result, "0");
    let ev = event_lines(c, 2);
    assert!(ev[1].contains("\"state\":\"complete\""), "{}", ev[1]);
    let l = log.lock().unwrap();
    assert!(!l.iter().any(|c| c == ":R9#" || c == ":Mn#" || c == ":Q#"), "{l:?}");
}

#[test]
fn move_uses_r9_then_a_timed_move_and_none_is_a_general_stop() {
    let (m, log) = scripted(&[]);
    let g = Guider::new(m, "Seestar S50");
    assert_eq!(call(&g, "scope_move", json!({"direction":"north","duration_sec":1})).unwrap().result, "0");
    assert_eq!(call(&g, "scope_move", json!(["west", 9])).unwrap().result, "0");
    assert_eq!(call(&g, "scope_move", json!(["none"])).unwrap().result, "0");
    settle();
    assert_eq!(*log.lock().unwrap(), vec![":R9#", ":MTn01#", ":R9#", ":MTw09#", ":Q#"]);
    assert_eq!(call(&g, "scope_move", json!(["up"])).unwrap_err().0, 209);
    assert_eq!(call(&g, "scope_move", json!([5])).unwrap_err().0, 105);
    assert_eq!(call(&g, "scope_move", json!(["north", 10])).unwrap_err().0, 204);
    assert_eq!(call(&g, "scope_move", json!(["north", 0])).unwrap_err().0, 204);
}

#[test]
fn track_off_sends_td_and_a_manual_scopetrack_event_before_the_reply() {
    let (m, log) = scripted(&[(":Td#", &["1"])]);
    let g = Guider::new(m, "Seestar S50");
    let (hub, c) = hub_with_listener();
    assert_eq!(g.call(&req_p("scope_set_track_state", json!([false])), &hub).unwrap().result, "0");
    let ev = event_lines(c, 1).remove(0);
    assert!(ev.contains("\"state\":\"off\",\"tracking\":false,\"manual\":true,\"route\":[]}"), "{ev}");
    assert_eq!(*log.lock().unwrap(), vec![":Td#"]);
}

#[test]
fn track_state_also_takes_the_apps_object_form() {
    // Seen on the unit (release 407): the app sends {"tracking": true}; the guider answered 106 and the app gave up.
    let (m, log) = scripted(&[(":Td#", &["1"])]);
    let g = Guider::new(m, "Seestar S50");
    let (hub, _c) = hub_with_listener();
    assert_eq!(g.call(&req_p("scope_set_track_state", json!({"tracking": false})), &hub).unwrap().result, "0");
    assert_eq!(*log.lock().unwrap(), vec![":Td#"]);
    assert_eq!(call(&g, "scope_set_track_state", json!({"tracking": "yes"})).unwrap_err().0, 106);
    assert_eq!(call(&g, "scope_set_track_state", json!({"other": true})).unwrap_err().0, 106);
}

fn req_p(method: &str, params: serde_json::Value) -> Request {
    Request { method: method.into(), id: json!(1), params }
}

#[test]
fn track_on_below_the_horizon_answers_270_with_the_observed_serial_order_and_event() {
    let (m, log) = scripted(&[(":Te#", &["0"]), (":GAT#", &["e5#"]), (":GU#", &["nNG018000890#"])]);
    let g = Guider::new(m, "Seestar S50");
    let (hub, c) = hub_with_listener();
    let e = g.call(&req_p("scope_set_track_state", json!([true])), &hub).unwrap_err();
    assert_eq!(e, (270, "below horizon".to_string()));
    let ev = event_lines(c, 1).remove(0);
    assert!(ev.contains("\"manual\":true,\"error\":\"below horizon\",\"code\":270,\"route\":[]}"), "{ev}");
    assert_eq!(*log.lock().unwrap(), vec![":Te#", ":GAT#", ":GU#", ":GAT#"]);
    assert_eq!(call(&g, "scope_set_track_state", json!("yes")).unwrap_err().0, 106);
}

#[test]
fn park_sends_hc_watches_the_status_and_reports_working_then_complete() {
    let (m, log) = scripted(&[(":GDd#", &["-86.9098#", "-90.0000#"]), (":GU#", &["nhG010101994#", "nhG018301994#", "nNHG010404990#"])]);
    let (hub, c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
    assert_eq!(g.call(&req_p("scope_park", json!({"equ_mode":true})), &hub).unwrap().result, "0");
    assert_eq!(g.call(&req("scope_is_moving"), &hub).unwrap().result, "\"ScopeHome\"");
    let ev = event_lines(c, 2);
    assert!(ev[0].contains("{\"Event\":\"ScopeHome\"") && ev[0].contains("\"state\":\"working\",\"lapse_ms\":0,\"close\":true}"), "{}", ev[0]);
    assert!(ev[1].contains("\"state\":\"complete\"") && ev[1].contains("\"close\":true,\"equ_mode\":true}"), "{}", ev[1]);
    settle();
    assert_eq!(g.call(&req("scope_is_moving"), &hub).unwrap().result, "\"none\"");
    let l = log.lock().unwrap();
    assert_eq!(&l[..3], &[":hC#", ":GDd#", ":GU#"]);
    assert!(l.iter().filter(|c| *c == ":GU#").count() >= 3 && l.iter().filter(|c| *c == ":GDd#").count() == 3);
}

#[test]
fn park_with_the_other_mode_changes_the_mount_mode_once_home() {
    for (asked, home, command) in [(true, "nNHZ010404990#", ":AP#"), (false, "nNHG010404990#", ":AA#")] {
        let status: &'static [&'static str] = Box::leak(Box::new([home]));
        let (m, log) = scripted(Box::leak(Box::new([(":GDd#", &["-90.0000#"][..]), (":GU#", status)])));
        let (hub, c) = hub_with_listener();
        let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
        g.call(&req_p("scope_park", json!({"equ_mode": asked})), &hub).unwrap();
        let ev = event_lines(c, 3);
        assert!(ev[1].contains("\"Event\":\"MountMode\"") && ev[1].contains(&format!("\"equ_mode\":{asked}")), "{}", ev[1]);
        assert!(ev[2].contains("\"Event\":\"ScopeHome\"") && ev[2].contains("\"state\":\"complete\""), "{}", ev[2]);
        // sent without a reply to wait for, so the fake mount may not have read it yet
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !log.lock().unwrap().iter().any(|l| l == command) {
            assert!(std::time::Instant::now() < until, "{command} never reached the mount");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn a_dead_mount_makes_park_and_moves_fail_cleanly() {
    let off = Guider::new(Arc::new(Mount::new(None)), "Seestar S50");
    for (m, p) in [("scope_park", json!({"equ_mode":true})), ("scope_move", json!(["north", 1])), ("scope_set_track_state", json!([false]))] {
        assert_eq!(call(&off, m, p).unwrap_err().0, 315, "{m}");
    }
}

// ---- goto, eq mode and location observed in capture G (guider-reference.md, "Goto, eq mode and location") ----
// Coordinates here are invented; the capture's own were redacted.

#[test]
fn set_location_writes_st_then_sg_with_the_longitude_west_positive() {
    let (m, log) = scripted(&[(":St+10*30'00#", &["1"]), (":Sg+020*15'00#", &["1"])]);
    let g = Guider::new(m, "Seestar S50");
    assert_eq!(call(&g, "scope_set_location", json!([10.5, -20.25])).unwrap().result, "0");
    assert_eq!(*log.lock().unwrap(), vec![":St+10*30'00#", ":Sg+020*15'00#"]);
    assert_eq!(call(&g, "scope_set_location", json!([91.0, 0.0])).unwrap_err().0, 108);
    assert_eq!(call(&g, "scope_set_location", json!(["a"])).unwrap_err().0, 108);
}

#[test]
fn get_location_reads_gt_gg_and_returns_east_positive_longitude() {
    let (m, _) = scripted(&[(":Gt#", &["+10*30:00#"]), (":Gg#", &["+020*15:00#"])]);
    let g = Guider::new(m, "Seestar S50");
    assert_eq!(call(&g, "scope_get_location", json!([])).unwrap().result, "[10.500000,-20.250000]");
}

#[test]
fn eq_mode_needs_home_sends_aa_reapplies_the_location_and_emits_mountmode() {
    let (m, log) = scripted(&[(":GU#", &["nNHG010404000#"]), (":St+10*30'00#", &["1"]), (":Sg+020*15'00#", &["1"])]);
    let g = Guider::new(m, "Seestar S50");
    call(&g, "scope_set_location", json!([10.5, -20.25])).unwrap();
    log.lock().unwrap().clear();
    let (hub, c) = hub_with_listener();
    assert_eq!(g.call(&req_p("scope_set_eq_mode", json!({"equ_mode":false})), &hub).unwrap().result, "0");
    assert_eq!(*log.lock().unwrap(), vec![":GU#", ":AA#", ":St+10*30'00#", ":Sg+020*15'00#"]);
    let ev = event_lines(c, 1).remove(0);
    assert!(ev.contains("\"Event\":\"MountMode\"") && ev.contains("\"equ_mode\":false"), "{ev}");
    assert_eq!(call(&g, "scope_set_eq_mode", json!({})).unwrap_err().0, 106);
}

#[test]
fn eq_mode_refuses_when_the_mount_is_not_at_home() {
    let (m, log) = scripted(&[(":GU#", &["NhZ018101221#"])]);
    let g = Guider::new(m, "Seestar S50");
    assert_eq!(call(&g, "scope_set_eq_mode", json!({"equ_mode":true})).unwrap_err().0, 254);
    assert_eq!(*log.lock().unwrap(), vec![":GU#"], "nothing is sent when not at home");
}

#[test]
fn start_up_announces_the_mount_mode_for_a_client_whose_own_query_came_too_early() {
    for (status, eq) in [("nNG000000#", "true"), ("nNZ000000#", "false")] {
        let (m, _) = scripted(&[(":GU#", &[status])]);
        let (hub, c) = hub_with_listener();
        Guider::new(m, "Seestar S50").with_hub(hub).announce_mode();
        let ev = event_lines(c, 1).remove(0);
        assert!(ev.contains("\"Event\":\"MountMode\"") && ev.contains(&format!("\"equ_mode\":{eq}")), "{ev}");
    }
}

#[test]
fn the_az_mode_is_named_alt_az() {
    let (m, _) = scripted(&[(":GU#", &["nNHZ010404990#"])]);
    assert_eq!(call(&Guider::new(m, "Seestar S50"), "scope_get_mode", json!([])).unwrap().result, "\"alt_az\"");
}

#[test]
fn a_goto_near_the_sun_is_refused_before_anything_is_sent_to_the_mount() {
    // March equinox 2026: the Sun is at RA 0h, Dec 0
    let (m, log) = scripted(&[]);
    let g = Guider::new(m, "Seestar S50").with_time(1_774_017_960.0);
    let near = call(&g, "scope_goto", json!({"ra": 0.5, "dec": 2.0})).unwrap_err();
    assert_eq!(near, (207, "too close to the sun".to_string()));
    assert_eq!(call(&g, "scope_goto", json!([23.9, -10.0])).unwrap_err().0, 207, "the other side of 0h is just as near");
    assert!(log.lock().unwrap().is_empty(), "the mount was written to: {:?}", log.lock().unwrap());
    // far from it the goto goes on to the mount (which here has nothing scripted, so it fails there, not at the Sun)
    assert_ne!(call(&g, "scope_goto", json!({"ra": 12.0, "dec": 0.0})).unwrap_err(), near);
    assert!(!log.lock().unwrap().is_empty());
}

/// A goto whose status reads go through `statuses`, with the tracking request answered `te` and the reason `gat`.
fn goto_arriving(statuses: &[&str], te: &str, gat: &str) -> (Guider, Arc<Hub>, std::net::TcpStream, Arc<Mutex<Vec<String>>>) {
    let (m, log) = scripted(&[(":CD#", &["1"]), (":Sr01:30:00#", &["1"]), (":Sd+20*15'00#", &["1"]), (":MS#", &["0"]), (":GDd#", &["12.5#"]), (":GU#", statuses), (":Te#", &[te]), (":GAT#", &[gat])]);
    let (hub, c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
    g.call(&req_p("scope_goto", json!({"ra":1.5,"dec":20.25})), &hub).unwrap();
    (g, hub, c, log)
}

#[test]
fn a_goto_that_arrives_without_tracking_turns_it_on_as_stock_does() {
    let (_g, _hub, c, log) = goto_arriving(&["nhG018009992#", "nNhG018101221#", "nNhG018101221#", "NhG018101221#"], "1", "1#");
    let ev = event_lines(c, 3);
    assert!(ev[1].contains("\"state\":\"on\",\"tracking\":true"), "{}", ev[1]);
    assert!(log.lock().unwrap().contains(&":Te#".to_string()), "tracking was never requested: {:?}", log.lock().unwrap());
}

#[test]
fn a_goto_is_not_over_while_the_mount_clears_backlash_and_tracks_by_itself_after() {
    // seen on the unit: the slew ends (last digit 6, backlash) with `n`, and the mount starts tracking a few seconds later; asking
    // for tracking in that phase is refused, and the goto must not be called complete in it (a park sent then is ignored)
    let (_g, _hub, c, log) = goto_arriving(&["nhZW018009992#", "nhZ010000006#", "nhZ010000006#", "NhZ018101221#"], "0", "e5#");
    let ev = event_lines(c, 3);
    assert!(ev[1].contains("\"state\":\"on\",\"tracking\":true"), "{}", ev[1]);
    assert!(ev[2].contains("\"state\":\"complete\""), "{}", ev[2]);
    assert!(!log.lock().unwrap().contains(&":Te#".to_string()), "tracking was requested while the mount was still clearing backlash");
}

#[test]
fn a_goto_whose_tracking_the_mount_refuses_says_so_instead_of_claiming_it() {
    let (_g, _hub, c, _log) = goto_arriving(&["nhG018009992#", "nNhG018101221#"], "0", "e5#");
    let ev = event_lines(c, 3);
    assert!(ev[1].contains("\"state\":\"off\",\"tracking\":false") && ev[1].contains("\"code\":270"), "{}", ev[1]);
}

#[test]
fn an_aborted_goto_does_not_turn_tracking_on() {
    // moving for a while, then stopped by the abort and not tracking
    let mut statuses = vec!["nhG018009992#"; 10];
    statuses.push("nNhG018101221#");
    let (g, hub, c, log) = goto_arriving(&statuses, "1", "1#");
    g.call(&req("scope_abort_slew"), &hub).unwrap();
    let ev = event_lines(c, 3);
    assert!(ev[1].contains("\"tracking\":false"), "{}", ev[1]);
    assert!(!log.lock().unwrap().contains(&":Te#".to_string()), "the user's stop was overridden");
}

#[test]
fn goto_writes_the_observed_sequence_then_reports_working_track_on_and_complete() {
    let (m, log) = scripted(&[(":CD#", &["1"]), (":Sr01:30:00#", &["1"]), (":Sd+20*15'00#", &["1"]), (":MS#", &["0"]), (":GDd#", &["12.5#"]), (":GU#", &["nhZW018009992#", "NhZ018101221#"])]);
    let (hub, c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
    assert_eq!(g.call(&req_p("scope_goto", json!({"ra":1.5,"dec":20.25})), &hub).unwrap().result, "0");
    assert_eq!(g.call(&req("scope_is_moving"), &hub).unwrap().result, "\"ScopeGoto\"");
    let ev = event_lines(c, 3);
    assert!(ev[0].contains("\"Event\":\"ScopeGoto\"") && ev[0].contains("\"state\":\"working\",\"lapse_ms\":0,\"close\":true}"), "{}", ev[0]);
    assert!(ev[1].contains("\"Event\":\"ScopeTrack\"") && ev[1].contains("\"state\":\"on\",\"tracking\":true,\"manual\":false,\"route\":[]}"), "{}", ev[1]);
    assert!(ev[2].contains("\"state\":\"complete\"") && ev[2].contains("\"close\":false}"), "{}", ev[2]);
    settle();
    assert_eq!(&log.lock().unwrap()[..6], &[":CD#", ":Sr01:30:00#", ":Sd+20*15'00#", ":MS#", ":GDd#", ":GU#"]);
    assert!(!log.lock().unwrap().contains(&":Te#".to_string()), "already tracking: nothing to request");
    assert_eq!(g.call(&req("scope_is_moving"), &hub).unwrap().result, "\"none\"");
}

#[test]
fn goto_is_refused_while_moving_and_when_the_mount_rejects_it_and_for_bad_params() {
    let (m, log) = scripted(&[(":CD#", &["1"]), (":Sr01:30:00#", &["1"]), (":Sd+20*15'00#", &["1"]), (":MS#", &["1"])]);
    let g = Guider::new(m, "Seestar S50");
    assert_eq!(call(&g, "scope_goto", json!({"ra":1.5,"dec":20.25})).unwrap_err().0, 207, "MS answered non-zero");
    assert_eq!(call(&g, "scope_goto", json!([25.0, 0.0])).unwrap_err().0, 108);
    assert_eq!(call(&g, "scope_goto", json!({"ra":1.0})).unwrap_err().0, 108);
    assert!(!log.lock().unwrap().iter().any(|c| c.starts_with(":Sr25") || c == ":GU#"));
}

// ---- time, sync, track mode, slew rate, beep and guide rate observed in capture H (guider-reference.md, "Remaining setters") ----

#[test]
fn get_time_reports_utc_from_local_time_and_the_west_positive_offset() {
    let (m, log) = scripted(&[(":GL#", &["11:50:02#"]), (":GC#", &["12/08/26#"]), (":GG#", &["+05:00#"])]);
    let g = Guider::new(m, "Seestar S50");
    // local 11:50:02 with a +05:00 (west-positive) offset is 16:50:02 UTC; the offset is east-positive and unpadded in the reply
    assert_eq!(call(&g, "scope_get_time", json!([])).unwrap().result, "[\"2026-12-8T16:50:2\",\"-5\"]");
    assert_eq!(*log.lock().unwrap(), vec![":GL#", ":GC#", ":GG#"]);
}

#[test]
fn get_time_rolls_the_date_over_midnight_utc() {
    let (m, _) = scripted(&[(":GL#", &["22:30:00#"]), (":GC#", &["12/31/26#"]), (":GG#", &["+05:00#"])]);
    assert_eq!(call(&Guider::new(m, "x"), "scope_get_time", json!([])).unwrap().result, "[\"2027-1-1T3:30:0\",\"-5\"]");
}

#[test]
fn set_time_writes_sg_sc_sl_in_local_time_with_a_west_positive_offset() {
    let (m, log) = scripted(&[(":SG+05:00#", &["1"]), (":SC12/08/26#", &["1"]), (":SL11:49:53#", &["1"])]);
    let g = Guider::new(m, "Seestar S50");
    assert_eq!(call(&g, "scope_set_time", json!({"utc":"2026-12-08T16:49:53Z","offset":"-5"})).unwrap().result, "0");
    assert_eq!(*log.lock().unwrap(), vec![":SG+05:00#", ":SC12/08/26#", ":SL11:49:53#"]);
}

#[test]
fn set_time_refuses_a_year_up_to_2021_and_bad_params_without_writing() {
    let (m, log) = scripted(&[]);
    let g = Guider::new(m, "Seestar S50");
    assert_eq!(call(&g, "scope_set_time", json!({"utc":"2021-12-08T16:49:53Z","offset":"-5"})).unwrap_err().0, 207);
    assert_eq!(call(&g, "scope_set_time", json!({"utc":"garbage","offset":"-5"})).unwrap_err().0, 207);
    assert_eq!(call(&g, "scope_set_time", json!({"utc":"2026-12-08T16:49:53Z"})).unwrap_err().0, 108);
    settle();
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn sync_below_the_horizon_is_refused_with_270_after_sr_sd_cm() {
    let (m, log) = scripted(&[(":Sr01:30:00#", &["1"]), (":Sd+20*15'00#", &["0"]), (":GAT#", &["e5#"])]);
    let g = Guider::new(m, "Seestar S50");
    assert_eq!(call(&g, "scope_sync", json!([1.5, 20.25])).unwrap_err(), (270, "below horizon".to_string()));
    assert_eq!(&log.lock().unwrap()[..2], &[":Sr01:30:00#", ":Sd+20*15'00#"]);
    assert_eq!(call(&g, "scope_sync", json!([30.0, 0.0])).unwrap_err().0, 108);
}

#[test]
fn sync_succeeds_when_the_mount_acknowledges_each_step() {
    let (m, log) = scripted(&[(":Sr01:30:00#", &["1"]), (":Sd+20*15'00#", &["1"]), (":CM#", &["N/A#"])]);
    // observed on the unit under a clear sky, 2026-12-08: a successful :CM# answers N/A# (not a one-byte 1)
    assert_eq!(call(&Guider::new(m, "x"), "scope_sync", json!({"ra":1.5,"dec":20.25})).unwrap().result, "0");
    assert_eq!(*log.lock().unwrap(), vec![":Sr01:30:00#", ":Sd+20*15'00#", ":CM#"]);
}

#[test]
fn track_mode_writes_tq_ts_tl_and_refuses_other_names() {
    let (m, log) = scripted(&[]);
    let g = Guider::new(m, "Seestar S50");
    for (n, _) in [("solar", ":TS#"), ("Sidereal", ":TQ#"), ("lunar", ":TL#")] {
        assert_eq!(call(&g, "scope_set_track_mode", json!(n)).unwrap().result, "0");
    }
    settle();
    assert_eq!(*log.lock().unwrap(), vec![":TS#", ":TQ#", ":TL#"]);
    assert_eq!(call(&g, "scope_set_track_mode", json!("king")).unwrap_err().0, 209);
    assert_eq!(call(&g, "scope_set_track_mode", json!(3)).unwrap_err().0, 105);
}

#[test]
fn the_slew_rate_is_stored_and_sent_with_the_next_move_as_r_index_plus_two() {
    let (m, log) = scripted(&[]);
    let g = Guider::new(m, "Seestar S50");
    assert_eq!(call(&g, "scope_set_slew_rate", json!(1)).unwrap().result, "0");
    assert!(call(&g, "scope_get_slew_rate", json!([])).unwrap().result.ends_with("\"index\":1}"));
    assert!(log.lock().unwrap().is_empty(), "no serial traffic when the rate is set");
    call(&g, "scope_move", json!(["north", 1])).unwrap();
    settle();
    assert_eq!(*log.lock().unwrap(), vec![":R3#", ":MTn01#"]);
    assert_eq!(call(&g, "scope_set_slew_rate", json!(8)).unwrap_err().0, 209);
    assert_eq!(call(&g, "scope_set_slew_rate", json!("x")).unwrap_err().0, 104);
}

#[test]
fn beep_volume_is_207_and_the_guide_rate_is_210_as_observed() {
    let (m, _) = scripted(&[(":GU#", &["nNHZ010404990#"])]);
    let g = Guider::new(m, "Seestar S50");
    assert_eq!(call(&g, "scope_get_beep_volume", json!([])).unwrap_err().0, 207);
    assert_eq!(call(&g, "scope_set_beep_volume", json!(1)).unwrap_err().0, 207);
    assert_eq!(call(&g, "scope_set_guide_rate", json!(0.5)).unwrap_err().0, 210);
    assert_eq!(call(&Guider::new(Arc::new(Mount::new(None)), "x"), "scope_set_guide_rate", json!(0.5)).unwrap_err().0, 315);
}

#[test]
fn a_site_given_at_start_up_is_reapplied_by_eq_mode_like_one_set_by_the_imager() {
    let (m, log) = scripted(&[(":GU#", &["nNHG010404000#"]), (":St+10*30'00#", &["1"]), (":Sg+020*15'00#", &["1"])]);
    let g = Guider::new(m, "Seestar S50");
    g.remember_site(10.5, -20.25);
    let (hub, _c) = hub_with_listener();
    g.call(&req_p("scope_set_eq_mode", json!({"equ_mode":false})), &hub).unwrap();
    assert_eq!(*log.lock().unwrap(), vec![":GU#", ":AA#", ":St+10*30'00#", ":Sg+020*15'00#"]);
}

#[test]
fn speed_move_clamps_the_rate_at_1440() {
    // review: spec R17 clamps :Rvr to 1440; 1e6 percent used to be sent as :Rvr14400000.00#
    let (m, log) = scripted(&[(":GU#", &["nNHG010404000#"])]);
    let g = Guider::new(m, "Seestar S50");
    call(&g, "scope_speed_move", json!({"percent":1000000,"angle":0,"level":1,"dur_sec":1})).unwrap();
    settle();
    assert_eq!(log.lock().unwrap()[0], ":Rvr1440.00#");
}

#[test]
fn a_park_during_a_goto_is_refused_and_the_goto_keeps_its_watcher() {
    let (m, _log) = scripted(&[(":CD#", &["1"]), (":Sr01:30:00#", &["1"]), (":Sd+20*15'00#", &["1"]), (":MS#", &["0"]), (":GDd#", &["12.5#"]), (":GU#", &["nhZW018009992#"])]);
    let (hub, _c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
    assert_eq!(g.call(&req_p("scope_goto", json!({"ra":1.5,"dec":20.25})), &hub).unwrap().result, "0");
    assert_eq!(g.call(&req_p("scope_park", json!({"equ_mode":false})), &hub).unwrap_err().0, 203);
    assert_eq!(g.call(&req("scope_is_moving"), &hub).unwrap().result, "\"ScopeGoto\"");
}

#[test]
fn an_abort_clears_the_movement_so_the_next_one_is_not_refused_and_the_old_watcher_stays_out_of_the_way() {
    // review R10: after `scope_abort_slew` the watcher kept `moving` set (every goto or park answered 203) up to 120 s, and then
    // cleared or sent `:Q#` into whatever movement had started since
    let (m, log) = scripted(&[(":GDd#", &["12.5#"]), (":GU#", &["nhZW018009992#"])]);
    let (hub, _c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
    assert_eq!(g.call(&req_p("scope_park", json!({"equ_mode":false})), &hub).unwrap().result, "0");
    g.call(&req("scope_abort_slew"), &hub).unwrap();
    assert!(g.moving.lock().unwrap().is_none(), "the abort left the movement flag set");
    *g.moving.lock().unwrap() = Some("ScopeGoto"); // a new movement starts
    settle(); // the abort's own `:Q#` reaches the log
    let before = log.lock().unwrap().iter().filter(|c| *c == ":Q#").count();
    std::thread::sleep(Duration::from_millis(150));
    let l = log.lock().unwrap().clone();
    assert_eq!(l.iter().filter(|c| *c == ":Q#").count(), before, "the old watcher sent :Q# into the new movement: {l:?}");
    assert_eq!(*g.moving.lock().unwrap(), Some("ScopeGoto"), "the old watcher cleared the new movement");
}

type HoldState = Arc<(Mutex<u8>, std::sync::Condvar)>; // 0 armed, 1 a write is waiting, 2 released

/// A serial that holds the first write of `hold` until released, so a test can start a second request while the first is inside it.
struct Holds {
    inner: StreamSerial,
    hold: &'static [u8],
    state: HoldState,
}

impl crate::mount::Serial for Holds {
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if bytes.starts_with(self.hold) {
            let (m, c) = &*self.state;
            let mut st = m.lock().unwrap();
            if *st == 0 {
                *st = 1;
                c.notify_all();
                while *st != 2 {
                    st = c.wait(st).unwrap();
                }
            }
        }
        self.inner.write_all(bytes)
    }
    fn read_some(&mut self, buf: &mut [u8], timeout: Duration) -> std::io::Result<usize> {
        self.inner.read_some(buf, timeout)
    }
}

/// `scripted`, with the first write of `hold` held; returns the mount, its log, and the hold's state.
fn scripted_held(script: &[(&str, &[&str])], hold: &'static [u8]) -> (Arc<Mount>, Arc<Mutex<Vec<String>>>, HoldState) {
    let (inner, log) = scripted(script);
    drop(inner);
    let (a, mut b) = UnixStream::pair().unwrap();
    let l = log.clone();
    l.lock().unwrap().clear();
    let mut answers: std::collections::HashMap<String, Vec<String>> =
        script.iter().map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect())).collect();
    std::thread::spawn(move || {
        let (mut pending, mut buf) = (String::new(), [0u8; 128]);
        loop {
            let n = match b.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            pending.push_str(&String::from_utf8_lossy(&buf[..n]));
            while let Some(i) = pending.find('#') {
                let cmd: String = pending.drain(..=i).collect();
                l.lock().unwrap().push(cmd.clone());
                if let Some(q) = answers.get_mut(&cmd) {
                    let r = if q.len() > 1 { q.remove(0) } else { q[0].clone() };
                    let _ = b.write_all(r.as_bytes());
                }
            }
        }
    });
    let state: HoldState = Arc::new((Mutex::new(0u8), std::sync::Condvar::new()));
    let serial = Holds { inner: StreamSerial(a), hold, state: state.clone() };
    (Arc::new(Mount::new(Some(Box::new(serial))).with_timeout(Duration::from_millis(600))), log, state)
}

fn wait_held(state: &HoldState) {
    let (m, c) = &**state;
    let mut st = m.lock().unwrap();
    while *st != 1 {
        st = c.wait(st).unwrap();
    }
}

fn release(state: &HoldState) {
    *state.0.lock().unwrap() = 2;
    state.1.notify_all();
}

#[test]
fn a_goto_and_an_axis_rate_that_start_together_do_not_both_run() {
    // review R08: the rate was checked against the goto, then asked the mount where it pointed (several exchanges) before it counted as
    // running; a goto that began in that gap saw nothing moving, and both then drove the mount
    let (m, log, held) = scripted_held(
        &[(":GR#", &["03:11:16#"]), (":GD#", &["+45*00:00#"]), (":GFR2#", &["0#"]), (":GFD2#", &["-921600#"]), (":GA#", &["+40*00:00#"]), (":GZ#", &["180*00:00#"]), (":GU#", &["nhG018001990#"]),
          (":CD#", &["1"]), (":Sr01:30:00#", &["1"]), (":Sd+20*15'00#", &["1"]), (":MS#", &["0"]), (":GDd#", &["12.5#"])],
        b":GR#",
    );
    let g = Arc::new(Guider::new(m, "Seestar S50").with_poll(Duration::from_millis(20)));
    let rate = {
        let g = g.clone();
        std::thread::spawn(move || call(&g, "scope_axis_rate", json!({"axis":0,"rate":0.01})))
    };
    wait_held(&held); // the rate is inside its guard: not yet counted as running
    let goto = {
        let g = g.clone();
        std::thread::spawn(move || call(&g, "scope_goto", json!({"ra":1.5,"dec":20.25})))
    };
    std::thread::sleep(Duration::from_millis(150));
    release(&held);
    let (rate, goto) = (rate.join().unwrap(), goto.join().unwrap());
    let l = log.lock().unwrap().clone();
    assert!(rate.is_err() || goto.is_err(), "both started: rate {rate:?}, goto {goto:?}, mount saw {l:?}");
    g.drive.stop_all(None);
}

#[test]
fn a_second_park_while_parking_is_refused_so_watchers_do_not_pile_up() {
    let (m, _log) = scripted(&[(":GDd#", &["-86.9098#"]), (":GU#", &["nhG010101994#"])]);
    let (hub, _c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
    assert_eq!(g.call(&req_p("scope_park", json!({"equ_mode":false})), &hub).unwrap().result, "0");
    assert_eq!(g.call(&req_p("scope_park", json!({"equ_mode":false})), &hub).unwrap_err().0, 203);
}

#[test]
fn a_sync_the_mount_refuses_with_an_error_reply_maps_it_per_the_spec() {
    for (reply, code) in [("e5#", 270), ("e11#", 209), ("e3#", 207)] {
        let (m, _log) = scripted(&[(":Sr01:30:00#", &["1"]), (":Sd+20*15'00#", &["1"]), (":CM#", &[reply])]);
        assert_eq!(call(&Guider::new(m, "x"), "scope_sync", json!([1.5, 20.25])).unwrap_err().0, code, "{reply}");
    }
}

#[test]
fn local_sidereal_time_matches_gmst_at_j2000_and_shifts_with_longitude() {
    // 2000-01-01 12:00:00 UTC is unix 946728000; GMST there is 18.697374558 h (the standard constant)
    assert!((lst_hours(946_728_000, 0.0) - 18.697374558).abs() < 1e-6);
    assert!((lst_hours(946_728_000, 15.0) - 19.697374558).abs() < 1e-6, "15 degrees east is one hour later");
    assert!(lst_hours(946_728_000, -300.0 + 15.0) >= 0.0 && lst_hours(946_728_000, 200.0) < 24.0);
}

#[test]
fn get_ra_dec_answers_a_three_number_array_and_axle_coord_two_from_gdd_and_gdr() {
    let (m, log) = scripted(&[
        (":GR#", &["01:30:00#"]),
        (":GD#", &["+20*15:00#"]),
        (":GFR2#", &["0#"]),
        (":GFD2#", &["5#"]),
        (":Gg#", &["+020*15:00#"]),
        (":GU#", &["nNHG010404000#"]),
        (":GAT#", &["e5#"]),
        (":GDd#", &["12.5#"]),
        (":GDr#", &["-3.25#"]),
    ]);
    let g = Guider::new(m, "Seestar S50");
    let r = call(&g, "scope_get_ra_dec", json!([])).unwrap().result;
    let nums: Vec<f64> = r.trim_matches(|c| c == '[' || c == ']').split(',').map(|x| x.parse().unwrap()).collect();
    assert_eq!(nums.len(), 3, "{r}");
    assert!((nums[0] - 1.5).abs() < 1e-5 && (nums[1] - 20.25).abs() < 1e-5 && (0.0..24.0).contains(&nums[2]), "{r}");
    assert_eq!(call(&g, "scope_get_axle_coord", json!([])).unwrap().result, "[12.500000,-3.250000]");
    assert!(log.lock().unwrap().contains(&":GDr#".to_string()));
}

#[test]
fn a_goto_the_mount_refuses_maps_its_error_reply_per_the_spec() {
    // spec R18: e13 -> 527, e3 -> 203, e5 and e6 -> 270, any other e.. -> 207
    for (reply, code) in [("e13#", 527), ("e3#", 203), ("e5#", 270), ("e6#", 270), ("e9#", 207)] {
        let (m, _log) = scripted(&[(":CD#", &["1"]), (":Sr01:30:00#", &["1"]), (":Sd+20*15'00#", &["1"]), (":MS#", &[reply])]);
        let g = Guider::new(m, "Seestar S50");
        assert_eq!(call(&g, "scope_goto", json!({"ra":1.5,"dec":20.25})).unwrap_err().0, code, "{reply}");
    }
}

#[test]
fn a_goto_and_a_rate_are_refused_while_the_clock_is_not_set_since_the_sun_cannot_be_placed() {
    // review R18: with no time (a unit that booted without a clock) the Sun was computed for the wrong date and the check passed
    let (m, log) = scripted(&[(":GR#", &["03:11:16#"]), (":GD#", &["+45*00:00#"]), (":GU#", &["nhG018001990#"]), (":GA#", &["+40*00:00#"])]);
    let mut g = Guider::new(m, "Seestar S50");
    g.now = Box::new(|| 0.0);
    assert_eq!(call(&g, "scope_goto", json!({"ra":1.5,"dec":20.25})).unwrap_err().0, 207);
    assert!(log.lock().unwrap().is_empty(), "the mount was written to: {:?}", log.lock().unwrap());
}

#[test]
fn a_failed_cd_only_logs_and_the_goto_goes_on() {
    // spec R18 step 4: `:CE#`/`:CD#` failure only logs
    let (m, log) = scripted(&[(":CD#", &["0"]), (":Sr01:30:00#", &["1"]), (":Sd+20*15'00#", &["1"]), (":MS#", &["0"]), (":GDd#", &["12.5#"]), (":GU#", &["NhZ018101221#"])]);
    let (hub, _c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
    assert_eq!(g.call(&req_p("scope_goto", json!({"ra":1.5,"dec":20.25})), &hub).unwrap().result, "0");
    assert!(log.lock().unwrap().contains(&":MS#".to_string()));
}

#[test]
fn get_flip_calibration_is_a_cached_boolean_that_starts_false() {
    // spec card: a boolean copied from a stored byte of the mount object; no hardware access
    let (m, log) = scripted(&[]);
    assert_eq!(call(&Guider::new(m, "Seestar S50"), "get_flip_calibration", json!([])).unwrap().result, "false");
    assert!(log.lock().unwrap().is_empty());
}

// ---- move_left_by_angle, observed on the stock guider (firmware 10.03) with a 5 degree request ----

#[test]
fn move_left_by_angle_repeats_the_timed_move_until_the_angle_is_reached_then_stops() {
    // stock: :GDr# for the start angle, then :Rvr1440.00# :MTe02# :GDr# until moved >= the request, then :Q#
    let (m, log) = scripted(&[(":GDr#", &["0.0000#", "0.0008#", "0.7156#", "2.7406#", "5.9219#"])]);
    let (hub, c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
    assert_eq!(g.call(&req_p("scope_move_left_by_angle", json!({"degree":5})), &hub).unwrap().result, "0");
    let ev = event_lines(c, 4);
    assert!(ev[0].contains("\"Event\":\"MoveByAngle\"") && ev[0].contains("\"state\":\"start\""), "{}", ev[0]);
    assert!(ev[1].contains("\"state\":\"moving\",\"value\":2.7406}"), "{}", ev[1]); // 0.7156 moved < 1 degree since the last report: not reported
    assert!(ev[2].contains("\"state\":\"moving\",\"value\":5.9219}"), "{}", ev[2]);
    assert!(ev[3].contains("\"state\":\"complete\""), "{}", ev[3]);
    settle();
    let l = log.lock().unwrap().clone();
    assert_eq!(&l[..4], &[":GDr#", ":Rvr1440.00#", ":MTe02#", ":GDr#"]);
    assert_eq!(l.iter().filter(|c| *c == ":MTe02#").count(), 4);
    assert_eq!(l.last().unwrap(), ":Q#");
}

#[test]
fn an_abort_ends_a_move_by_angle_and_no_timed_move_follows_it() {
    // review R01: the loop never looked at the clients' stops, so the next poll started the axis again after `:Q#`
    let (m, log) = scripted(&[(":GDr#", &["0.0000#", "0.5000#"])]);
    let g = Guider::new(m, "Seestar S50").with_poll(Duration::from_millis(20));
    assert_eq!(call(&g, "scope_move_left_by_angle", json!([90])).unwrap().result, "0");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(call(&g, "scope_abort_slew", json!([])).unwrap().result, "0");
    std::thread::sleep(Duration::from_millis(200));
    let l = log.lock().unwrap().clone();
    let abort = l.iter().position(|c| c == ":Q#").expect("the abort sent :Q#");
    assert!(l[abort + 1..].iter().all(|c| c == ":Q#" || c == ":GDr#"), "the axis was started again after the abort: {:?}", &l[abort..]);
    assert_eq!(call(&g, "scope_move_left_by_angle", json!([5])).map(|r| r.result).unwrap_or_default(), "0", "the movement flag was cleared by the abort");
}

#[test]
fn move_left_by_angle_needs_an_integer_degree_and_is_refused_while_moving() {
    let (m, log) = scripted(&[(":GDr#", &["0.0000#"])]);
    let g = Guider::new(m, "Seestar S50").with_poll(Duration::from_millis(20));
    assert_eq!(call(&g, "scope_move_left_by_angle", json!({"degree":2.5})).unwrap_err().0, 104);
    assert_eq!(call(&g, "scope_move_left_by_angle", json!({})).unwrap_err().0, 104);
    assert!(log.lock().unwrap().is_empty());
    assert_eq!(call(&g, "scope_move_left_by_angle", json!([90])).unwrap().result, "0"); // the array form is accepted too
    assert_eq!(call(&g, "scope_move_left_by_angle", json!({"degree":5})).unwrap_err().0, 203);
}

#[test]
fn a_negative_angle_moves_the_other_way_with_the_same_speed() {
    // stock, `[-15]` from the parked pose: :Rvr1440.00# as for a positive angle, but the timed move is :MTw02# (west)
    let (m, log) = scripted(&[(":GDr#", &["0.0000#", "359.2000#", "353.0000#", "344.0000#"])]);
    let g = Guider::new(m, "Seestar S50").with_poll(Duration::from_millis(20));
    assert_eq!(call(&g, "scope_move_left_by_angle", json!([-15])).unwrap().result, "0");
    for _ in 0..50 {
        settle();
        if log.lock().unwrap().last().map(|c| c == ":Q#").unwrap_or(false) {
            break;
        }
    }
    let l = log.lock().unwrap().clone();
    assert_eq!(&l[..3], &[":GDr#", ":Rvr1440.00#", ":MTw02#"]);
    assert!(!l.iter().any(|c| c == ":MTe02#") && l.last().unwrap() == ":Q#", "{l:?}");
}

#[test]
fn scope_fine_move_sends_a_rate_and_a_timed_move_per_axis_with_the_altitude_compensation() {
    // stock, speed [3,2] dur_sec 1 at the parked pose (altitude -89.8): the altitude is capped at 85, so x is multiplied by
    // 10 (cos 85 < 0.1), clamped to 16, and sent as :Rvr16.00# :MTe01#; y is :Rvd2.00# :MTn01#
    let (m, log) = scripted(&[(":GDd#", &["-89.8000#"]), (":GU#", &["NZ010004900#"])]);
    let g = Guider::new(m, "Seestar S50").with_poll(Duration::from_millis(20));
    assert_eq!(call(&g, "scope_fine_move", json!({"speed":[3,2],"dur_sec":1})).unwrap().result, "0");
    // (`:GU#` is ours: it says whether the RA motor needs the wedge's rates, D106)
    assert_eq!(&log.lock().unwrap()[..6], &[":GDd#", ":GU#", ":Rvr16.00#", ":MTe01#", ":Rvd2.00#", ":MTn01#"]);
    // negative values go west and south, and the clamp can be turned off (30 stays 30)
    let (m, log) = scripted(&[(":GDd#", &["-89.8000#"]), (":GU#", &["NZ010004900#"])]);
    let g = Guider::new(m, "Seestar S50").with_poll(Duration::from_millis(20));
    assert_eq!(call(&g, "scope_fine_move", json!({"speed":[-3,-2],"dur_sec":2,"limit":false})).unwrap().result, "0");
    assert_eq!(&log.lock().unwrap()[..6], &[":GDd#", ":GU#", ":Rvr15.00#", ":MTw02#", ":Rvd1.00#", ":MTs02#"]);
}

#[test]
fn scope_fine_move_is_over_when_a_tracking_mount_says_so_not_when_it_gives_up() {
    // the statuses of a move on the unit (2026-12-26, tracking on a wedge): no `N` while it moves, and a `1` at the end, not a `0`
    let (m, _log) = scripted(&[(":GDd#", &["45.0000#"]), (":GU#", &["nhG018101663#", "NhG018100261#"])]);
    let g = Guider::new(m, "Seestar S50").with_poll(Duration::from_millis(20));
    let t = std::time::Instant::now();
    assert_eq!(call(&g, "scope_fine_move", json!({"speed":[3,2],"dur_sec":1})).unwrap().result, "0");
    assert!(t.elapsed() >= Duration::from_secs(1), "not before the timed move has run: {:?}", t.elapsed());
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
}

#[test]
fn scope_fine_move_with_backlash_comp_asks_the_mount_for_its_backlash_move() {
    // the stock imager sends `"backlash_comp":true`; the stock guider then moves with `:MTD` (a true or non-zero value)
    for (flag, mt) in [(json!(true), "MTD"), (json!(1), "MTD"), (json!(false), "MT"), (json!("yes"), "MT")] {
        let (m, log) = scripted(&[(":GDd#", &["-89.8000#"]), (":GU#", &["NZ010004900#"])]);
        let g = Guider::new(m, "Seestar S50").with_poll(Duration::from_millis(20));
        call(&g, "scope_fine_move", json!({"speed":[3,2],"dur_sec":1,"backlash_comp":flag})).unwrap();
        assert_eq!(&log.lock().unwrap()[..6], &[":GDd#".to_string(), ":GU#".into(), ":Rvr16.00#".into(), format!(":{mt}e01#"), ":Rvd2.00#".into(), format!(":{mt}n01#")], "{flag}");
    }
}

/// The declination rate and move commands of one fine move with `y` on a wedge-less idle mount.
fn dec_moves(g: &Guider, log: &Arc<Mutex<Vec<String>>>, y: f64) -> Vec<String> {
    log.lock().unwrap().clear();
    call(g, "scope_fine_move", json!({"speed":[0,y],"dur_sec":1})).unwrap();
    log.lock().unwrap().iter().filter(|c| c.starts_with(":Rvd") || c.starts_with(":MTn") || c.starts_with(":MTs")).cloned().collect()
}

#[test]
fn a_declination_reversal_in_a_fine_move_is_taken_up_first_when_asked_for() {
    let (m, log) = scripted(&[(":GDd#", &["45.0000#"]), (":GU#", &["NZ010004900#"])]);
    let g = Guider::new(m, "Seestar S50").with_poll(Duration::from_millis(20)).with_dec_takeup(1.0);
    assert_eq!(dec_moves(&g, &log, 2.0), [":Rvd2.00#", ":MTn01#"], "the first move: the direction before it is unknown");
    assert_eq!(dec_moves(&g, &log, 2.0), [":Rvd2.00#", ":MTn01#"], "the same way");
    // 60 arcsec at no more than 6x takes 1 s, at 3.99x sidereal
    assert_eq!(dec_moves(&g, &log, -2.0), [":Rvd3.99#", ":MTs01#", ":Rvd2.00#", ":MTs01#"]);
    // something else moved the mount: which way the gears rest is no longer known
    call(&g, "scope_abort_slew", json!([])).unwrap();
    assert_eq!(dec_moves(&g, &log, 2.0), [":Rvd2.00#", ":MTn01#"]);
    // a sync moves nothing
    let _ = call(&g, "scope_sync", json!([1.0, 45.0]));
    assert_eq!(dec_moves(&g, &log, -2.0)[1], ":MTs01#");
    assert_eq!(log.lock().unwrap().iter().filter(|c| c.starts_with(":MTs")).count(), 2);
}

#[test]
fn a_declination_reversal_is_left_alone_without_the_setting() {
    let (m, log) = scripted(&[(":GDd#", &["45.0000#"]), (":GU#", &["NZ010004900#"])]);
    let g = Guider::new(m, "Seestar S50").with_poll(Duration::from_millis(20));
    dec_moves(&g, &log, 2.0);
    assert_eq!(dec_moves(&g, &log, -2.0), [":Rvd2.00#", ":MTs01#"]);
}

#[test]
fn scope_fine_move_needs_a_numeric_speed_pair() {
    let (m, log) = scripted(&[]);
    let g = Guider::new(m, "Seestar S50");
    for p in [json!({}), json!({"speed":[1]}), json!({"speed":"ab"}), json!({"speed":[true, 2]}), json!([1, 2])] {
        assert_eq!(call(&g, "scope_fine_move", p).unwrap_err().0, 207);
    }
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn a_fixed_point_number_that_is_not_finite_prints_as_zero() {
    assert_eq!((f6(f64::NAN), f6(f64::INFINITY), f6(1.5)), ("0.000000".to_string(), "0.000000".to_string(), "1.500000".to_string()));
}

#[test]
fn set_time_refuses_a_zone_offset_no_zone_has_and_never_panics_on_a_huge_one() {
    // zones run from -12 to +14 hours; anything else (or a value that would overflow the arithmetic) is refused untouched
    let (m, log) = scripted(&[]);
    let g = Guider::new(m, "Seestar S50");
    for off in ["15", "-13", "99", "1e300", "NaN", "inf", "-1e18"] {
        assert_eq!(call(&g, "scope_set_time", json!({"utc":"2026-12-08T16:49:53Z","offset":off})).unwrap_err().0, 207, "{off}");
    }
    assert!(log.lock().unwrap().is_empty(), "nothing reached the mount");
}

struct DeadSerial;
impl crate::mount::Serial for DeadSerial {
    fn write_all(&mut self, _bytes: &[u8]) -> std::io::Result<()> {
        Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "gone"))
    }
    fn read_some(&mut self, _buf: &mut [u8], _timeout: Duration) -> std::io::Result<usize> {
        Ok(0)
    }
}

#[test]
fn abort_slew_replies_zero_even_when_the_write_fails() {
    // spec card: the driver result is ignored and the reply is always 0 (a connected mount is still required, 315)
    let g = Guider::new(Arc::new(Mount::new(Some(Box::new(DeadSerial)))), "Seestar S50");
    assert_eq!(call(&g, "scope_abort_slew", json!([])).unwrap().result, "0");
    let g = Guider::new(Arc::new(Mount::new(None)), "Seestar S50");
    assert_eq!(call(&g, "scope_abort_slew", json!([])).unwrap_err().0, 315);
}

// the azimuth step of scope_sync (design 2026-12-21-guider-azimuth-from-sync): a made-up site on the equator, 40 degrees west, at a time when
// the local sidereal time is about 0 h, so RA 21 h at Dec 0 is due west at 45 degrees and RA 0 h at Dec 5 is 85 degrees up
const SYNC_NOW: f64 = 1_774_017_960.0;

fn site_guider(m: Arc<Mount>) -> Guider {
    Guider::new(m, "x").with_site(Some((0.0, -40.0))).with_time(SYNC_NOW)
}

#[test]
fn the_azimuth_is_sent_only_when_the_mount_is_two_degrees_or_more_off_and_the_difference_wraps() {
    assert_eq!(azimuth_to_send(270.0, 100.0), Some(270));
    assert_eq!(azimuth_to_send(1.0, 359.5), None);
    assert_eq!(azimuth_to_send(1.0, 357.0), Some(1));
    assert_eq!(azimuth_to_send(359.6, 100.0), Some(0));
    assert_eq!(azimuth_to_send(359.6, 0.0), None);
    assert_eq!(azimuth_to_send(270.0, 271.9), None);
}

#[test]
fn sync_sets_the_azimuth_first_when_the_mount_is_far_off() {
    let (m, log) = scripted(&[
        (":GU#", &["NhZ018101221#"]),
        (":GA#", &["+45*00:00#"]),
        (":GZ#", &["100*00:00#"]),
        (":SZ270#", &["1"]),
        (":Sr21:00:00#", &["1"]),
        (":Sd+00*00'00#", &["1"]),
        (":CM#", &["N/A#"]),
    ]);
    assert_eq!(call(&site_guider(m), "scope_sync", json!([21.0, 0.0])).unwrap().result, "0");
    assert_eq!(*log.lock().unwrap(), vec![":GU#", ":GA#", ":GZ#", ":SZ270#", ":Sr21:00:00#", ":Sd+00*00'00#", ":CM#"]);
}

#[test]
fn sync_leaves_the_azimuth_alone_when_it_is_within_two_degrees() {
    let (m, log) = scripted(&[
        (":GU#", &["NhZ018101221#"]),
        (":GA#", &["+45*00:00#"]),
        (":GZ#", &["270*30:00#"]),
        (":Sr21:00:00#", &["1"]),
        (":Sd+00*00'00#", &["1"]),
        (":CM#", &["N/A#"]),
    ]);
    assert_eq!(call(&site_guider(m), "scope_sync", json!([21.0, 0.0])).unwrap().result, "0");
    assert_eq!(*log.lock().unwrap(), vec![":GU#", ":GA#", ":GZ#", ":Sr21:00:00#", ":Sd+00*00'00#", ":CM#"]);
}

#[test]
fn sync_near_the_zenith_reads_nothing_and_sends_no_azimuth() {
    let (m, log) = scripted(&[(":Sr00:00:00#", &["1"]), (":Sd+05*00'00#", &["1"]), (":CM#", &["N/A#"])]);
    assert_eq!(call(&site_guider(m), "scope_sync", json!([0.0, 5.0])).unwrap().result, "0");
    assert_eq!(*log.lock().unwrap(), vec![":Sr00:00:00#", ":Sd+05*00'00#", ":CM#"]);
}

#[test]
fn sync_in_eq_mode_sends_no_azimuth() {
    let (m, log) = scripted(&[(":GU#", &["NhGW018101221#"]), (":Sr21:00:00#", &["1"]), (":Sd+00*00'00#", &["1"]), (":CM#", &["N/A#"])]);
    assert_eq!(call(&site_guider(m), "scope_sync", json!([21.0, 0.0])).unwrap().result, "0");
    assert_eq!(*log.lock().unwrap(), vec![":GU#", ":Sr21:00:00#", ":Sd+00*00'00#", ":CM#"]);
}

#[test]
fn a_refused_azimuth_does_not_stop_the_sync() {
    let (m, log) = scripted(&[
        (":GU#", &["NhZ018101221#"]),
        (":GA#", &["+45*00:00#"]),
        (":GZ#", &["100*00:00#"]),
        (":SZ270#", &["0"]),
        (":Sr21:00:00#", &["1"]),
        (":Sd+00*00'00#", &["1"]),
        (":CM#", &["N/A#"]),
    ]);
    assert_eq!(call(&site_guider(m), "scope_sync", json!([21.0, 0.0])).unwrap().result, "0");
    assert_eq!(*log.lock().unwrap(), vec![":GU#", ":GA#", ":GZ#", ":SZ270#", ":Sr21:00:00#", ":Sd+00*00'00#", ":CM#"]);
}

const SYNC_ONLY: [&str; 3] = [":Sr21:00:00#", ":Sd+00*00'00#", ":CM#"];

fn sync_script() -> Vec<(&'static str, &'static [&'static str])> {
    vec![(":Sr21:00:00#", &["1"]), (":Sd+00*00'00#", &["1"]), (":CM#", &["N/A#"])]
}

#[test]
fn sync_during_a_movement_sends_no_azimuth() {
    let mut script = sync_script();
    script.extend([(":GU#", &["NhZ018101221#"][..]), (":GA#", &["+45*00:00#"][..]), (":GZ#", &["100*00:00#"][..])]);
    let (m, log) = scripted(&script);
    let g = site_guider(m);
    *g.moving.lock().unwrap() = Some("ScopeGoto");
    let _ = call(&g, "scope_sync", json!([21.0, 0.0]));
    assert!(!log.lock().unwrap().iter().any(|c| c.starts_with(":SZ")), "{:?}", log.lock().unwrap());
}

#[test]
fn sync_to_a_place_below_the_horizon_sends_no_azimuth() {
    // RA 12 h at this time is straight down
    let (m, log) = scripted(&[(":Sr12:00:00#", &["1"]), (":Sd+00*00'00#", &["1"]), (":CM#", &["e5#"])]);
    let _ = call(&site_guider(m), "scope_sync", json!([12.0, 0.0]));
    assert_eq!(*log.lock().unwrap(), vec![":Sr12:00:00#", ":Sd+00*00'00#", ":CM#"]);
}

#[test]
fn sync_when_the_mounts_altitude_disagrees_with_the_solved_place_sends_no_azimuth() {
    // a wrong clock or a wrong solve: the altitude zero does not depend on the azimuth zero, so it is the check
    let (m, log) = scripted(&[
        (":GU#", &["NhZ018101221#"]),
        (":GA#", &["+10*00:00#"]),
        (":Sr21:00:00#", &["1"]),
        (":Sd+00*00'00#", &["1"]),
        (":CM#", &["N/A#"]),
    ]);
    assert_eq!(call(&site_guider(m), "scope_sync", json!([21.0, 0.0])).unwrap().result, "0");
    assert_eq!(*log.lock().unwrap(), vec![":GU#", ":GA#", ":Sr21:00:00#", ":Sd+00*00'00#", ":CM#"]);
}

#[test]
fn sync_with_an_unset_clock_reads_nothing_and_sends_no_azimuth() {
    let (m, log) = scripted(&sync_script());
    let g = Guider::new(m, "x").with_site(Some((0.0, -40.0))).with_time(0.0);
    assert_eq!(call(&g, "scope_sync", json!([21.0, 0.0])).unwrap().result, "0");
    assert_eq!(*log.lock().unwrap(), SYNC_ONLY.to_vec());
}

#[test]
fn a_goto_on_charger_sends_ce_as_stock_does() {
    // spec R18 step 4: `:CE#` while the charger is online, else `:CD#`
    let (m, log) = scripted(&[(":CE#", &["1"]), (":Sr01:30:00#", &["1"]), (":Sd+20*15'00#", &["1"]), (":MS#", &["0"]), (":GDd#", &["12.5#"]), (":GU#", &["NhZ018101221#"])]);
    let (hub, _c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20)).with_charger(|| true);
    assert_eq!(g.call(&req_p("scope_goto", json!({"ra":1.5,"dec":20.25})), &hub).unwrap().result, "0");
    assert_eq!(log.lock().unwrap()[0], ":CE#", "{:?}", log.lock().unwrap());
}

#[test]
fn a_goto_is_not_over_until_the_mount_says_no_goto_is_running() {
    // the first goto after a boot passed through a state ending in 5 without `N`, short of the target; stock waits for `N` (spec R19)
    let (_g, _hub, c, log) = goto_arriving(&["nhZbb018009995#", "nhZbb018009995#", "NhZ018101221#"], "0", "e5#");
    let ev = event_lines(c, 3);
    assert!(ev[2].contains("\"state\":\"complete\""), "{}", ev[2]);
    let polls = log.lock().unwrap().iter().filter(|l| *l == ":GU#").count();
    assert!(polls >= 3, "called done after {polls} status reads");
}

#[test]
fn a_park_is_refused_while_the_mount_is_still_stopping_after_an_abort() {
    // seen on the unit: `:hC#` sent while the mount stops after an abort is ignored, and it has no reply to say so
    let (m, log) = scripted(&[(":GDd#", &["12.5#"]), (":GU#", &["nhZ010000006#", "NhZ018101221#"])]);
    let (hub, _c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
    g.call(&req("scope_abort_slew"), &hub).unwrap();
    assert_eq!(call(&g, "scope_park", json!({"equ_mode":false})).unwrap_err().0, 203);
    assert!(!log.lock().unwrap().contains(&":hC#".to_string()), "parked into a stopping mount: {:?}", log.lock().unwrap());
    assert_eq!(call(&g, "scope_park", json!({"equ_mode":false})).unwrap().result, "0");
}

#[test]
fn a_park_is_refused_while_the_mount_is_still_stopping_after_the_arrows_are_let_go() {
    // review D84: `scope_move none` sends the same `:Q#` as an abort, and a park right after it would be dropped just the same
    let (m, log) = scripted(&[(":GDd#", &["12.5#"]), (":GU#", &["nhZ010000006#", "NhZ018101221#"])]);
    let (hub, _c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20));
    g.call(&req_p("scope_move", json!(["none"])), &hub).unwrap();
    assert_eq!(call(&g, "scope_park", json!({"equ_mode":false})).unwrap_err().0, 203);
    assert!(!log.lock().unwrap().contains(&":hC#".to_string()), "parked into a stopping mount: {:?}", log.lock().unwrap());
    assert_eq!(call(&g, "scope_park", json!({"equ_mode":false})).unwrap().result, "0");
}

/// The app asks for this when it leaves polar alignment and repeats it while refused, so it never gets to park (seen 2026-12-27).
#[test]
fn clear_az_state_is_answered_without_touching_the_mount() {
    let (m, log) = scripted(&[]);
    assert_eq!(call(&Guider::new(m, "x"), "clear_az_state", Value::Null).unwrap().result, "0");
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn a_manual_move_into_a_limit_warns_until_it_is_stopped() {
    let (m, _log) = scripted(&[(":GU#", &["nNR01#"])]);
    let sounds = Arc::new(Mutex::new(Vec::new()));
    let s = sounds.clone();
    let (hub, c) = hub_with_listener();
    let g = Guider::new(m, "Seestar S50").with_hub(hub.clone()).with_poll(Duration::from_millis(20)).with_sound(move |n| s.lock().unwrap().push(n));
    g.call(&Request { params: json!({"percent":10,"angle":90,"level":1,"dur_sec":5}), ..req("scope_speed_move") }, &hub).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    g.call(&Request { params: json!({"percent":0,"angle":90,"level":1,"dur_sec":5}), ..req("scope_speed_move") }, &hub).unwrap();
    std::thread::sleep(Duration::from_millis(60));
    let heard = sounds.lock().unwrap().len();
    // once at the start, then each six polls (120 ms)
    assert!((2..=4).contains(&heard), "{heard} prompts");
    assert!(sounds.lock().unwrap().iter().all(|&n| n == 24));
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(c), &mut line).unwrap();
    let alert: serde_json::Value = serde_json::from_str(line.trim_end()).unwrap();
    assert_eq!((alert["Event"].as_str(), alert["code"].as_i64(), alert["error"].as_str()), (Some("Alert"), Some(532), Some("move upper limit")));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(sounds.lock().unwrap().len(), heard, "warned after the stop");
}
