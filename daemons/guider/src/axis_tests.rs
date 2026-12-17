// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::mount::tests::fake;
use std::time::Duration;

const OPEN: &[(&str, Option<&str>)] = &[
    (":ZV#", Some("openmount-0.2.0-dev#")),
    (":ZQ#", Some("geom=altaz;cpd1=20480;cpd2=20480;sign1=+1;sign2=+1;vmax1=34000;vmax2=34000;amax1=200000;amax2=200000;wd=1000;feat=clk,pos,vel,tbl,ofs#")),
    (":ZWD2000#", Some("1")),
    (":ZM10240,0#", Some("1")),
    (":ZM10240,-2048#", Some("1")),
    (":ZM0,-2048#", Some("1")),
    (":ZM0,0#", Some("1")),
    (":ZM0,20480#", Some("e22#")),
    (":ZL#", Some("-9216000,9216000,-204800,1781760#")),
    (":ZL-2048000,2048000,0,1740800#", Some("1")),
    (":ZL0,0,0,0#", Some("0")),
    (":ZLR#", Some("1")),
    (":GU#", Some("nhG018001994#")),
    (":GA#", Some("+45*00:00#")),
    (":GZ#", Some("180*00:00#")),
    (":ZPG#", Some("123456,204800,921600,10240,0,V,0#")),
];

fn drive(script: &[(&str, Option<&str>)]) -> (Arc<Drive>, Arc<Mutex<Vec<String>>>) {
    let (m, f) = fake(script);
    (Drive::with_periods(Arc::new(m), Duration::from_millis(40), Duration::from_millis(60)), f.log)
}

fn count(log: &Arc<Mutex<Vec<String>>>, cmd: &str) -> usize {
    log.lock().unwrap().iter().filter(|c| *c == cmd).count()
}

#[test]
fn open_path_is_detected_once_and_sets_the_watchdog() {
    let (d, log) = drive(OPEN);
    assert_eq!(d.path().unwrap(), Path::Open { cpd: [20480.0, 20480.0], vmax: [34000, 34000] });
    assert_eq!(d.path().unwrap().name(), "openmount");
    assert_eq!(count(&log, ":ZV#"), 1, "cached after the first time");
    assert_eq!(count(&log, ":ZWD2000#"), 1);
    let j: serde_json::Value = serde_json::from_str(&d.axis_rates_json().unwrap()).unwrap();
    assert_eq!(j["path"], "openmount");
    assert!((j["axes"][0]["max"].as_f64().unwrap() - 34000.0 / 20480.0).abs() < 1e-6);
    assert!((j["axes"][1]["min"].as_f64().unwrap() - 1.0 / 20480.0).abs() < 1e-8);
}

#[test]
fn a_rate_is_kept_alive_until_set_to_zero_and_the_other_axis_is_untouched() {
    let (d, log) = drive(OPEN);
    d.set_rate(7, 0, 0.5).unwrap();
    d.set_rate(7, 1, -0.1).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(count(&log, ":ZM10240,-2048#") >= 3, "re-sent every period: {:?}", log.lock().unwrap());
    d.set_rate(7, 0, 0.0).unwrap();
    assert_eq!(count(&log, ":ZM0,-2048#"), 1, "axis 1 keeps its rate when axis 0 stops");
    d.set_rate(7, 1, 0.0).unwrap();
    assert_eq!(count(&log, ":ZM0,0#"), 1);
    std::thread::sleep(Duration::from_millis(150));
    let n = log.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(log.lock().unwrap().len(), n, "nothing more is sent once both axes are at rest");
    assert_eq!(d.commanded(), ([0.0, 0.0], None));
}

#[test]
fn rates_outside_the_range_are_refused_and_nothing_is_sent() {
    let (d, log) = drive(OPEN);
    assert_eq!(d.set_rate(1, 0, 2.0).unwrap_err().0, 204);
    assert_eq!(d.set_rate(1, 0, 1e-7).unwrap_err().0, 204);
    assert_eq!(d.set_rate(1, 2, 0.1).unwrap_err().0, 209);
    assert_eq!(d.set_rate(1, 0, f64::NAN).unwrap_err().0, 108);
    assert!(!log.lock().unwrap().iter().any(|c| c.starts_with(":ZM")));
}

#[test]
fn a_soft_limit_refusal_is_reported() {
    let (d, _log) = drive(OPEN);
    assert_eq!(d.set_rate(1, 1, 1.0).unwrap_err().0, 527);
    assert_eq!(d.commanded().0, [0.0, 0.0]);
}

#[test]
fn only_the_owner_may_change_moving_rates_and_its_close_stops_the_mount() {
    let (d, log) = drive(OPEN);
    d.set_rate(1, 0, 0.5).unwrap();
    assert_eq!(d.set_rate(2, 0, 0.0).unwrap_err().0, 207);
    d.released(2); // not the owner: nothing happens
    assert_eq!(count(&log, ":ZM0,0#"), 0);
    d.released(1);
    assert_eq!(count(&log, ":ZM0,0#"), 1);
    assert_eq!(d.commanded().0, [0.0, 0.0]);
    d.set_rate(2, 0, 0.5).unwrap(); // free again
    d.forget();
}

#[test]
fn soft_limits_are_read_and_set_in_degrees() {
    let (d, log) = drive(OPEN);
    let j: serde_json::Value = serde_json::from_str(&d.soft_limits_json().unwrap()).unwrap();
    assert!((j["axis0"][1].as_f64().unwrap() - 450.0).abs() < 1e-9);
    assert!((j["axis1"][0].as_f64().unwrap() + 10.0).abs() < 1e-9);
    d.set_soft_limits([-100.0, 100.0, 0.0, 85.0]).unwrap();
    assert_eq!(count(&log, ":ZL-2048000,2048000,0,1740800#"), 1);
    assert_eq!(d.set_soft_limits([5.0, 1.0, 0.0, 1.0]).unwrap_err().0, 209, "lo >= hi refused before sending");
    d.reset_soft_limits().unwrap();
}

#[test]
fn status_has_the_snapshot_fields() {
    let (d, _log) = drive(OPEN);
    let j: serde_json::Value = serde_json::from_str(&d.status_json().unwrap()).unwrap();
    assert_eq!(j["path"], "openmount");
    assert_eq!(j["mode"], "V");
    assert!((j["alt"].as_f64().unwrap() - 45.0).abs() < 1e-9);
    assert!((j["rates"][0].as_f64().unwrap() - 0.5).abs() < 1e-9);
    assert_eq!(j["counts"][1], 921600);
    assert!(j["fault"].is_null());
}

#[test]
fn a_stock_mount_uses_timed_moves_and_stops_only_the_axis_set_to_zero() {
    // the stock firmware does not answer `:ZV#` (silence, read timeout)
    let (d, log) = drive(&[(":ZV#", None)]);
    assert_eq!(d.path().unwrap(), Path::Stock);
    assert_eq!(d.soft_limits_json().unwrap_err().0, 210);
    d.set_rate(3, 1, 300.0 * SIDEREAL_DEG_S).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(count(&log, ":Rvd300.00#") >= 2, "{:?}", log.lock().unwrap());
    assert!(count(&log, ":MTn02#") >= 2);
    assert_eq!(count(&log, ":Qe#"), 0, "the idle base is not sent stops");
    d.set_rate(3, 0, -10.0 * SIDEREAL_DEG_S).unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert!(log.lock().unwrap().iter().any(|c| c == ":MTe02#"), "negative base rate is east");
    d.set_rate(3, 1, 0.0).unwrap();
    std::thread::sleep(Duration::from_millis(30)); // send-only commands: let the fake log them
    assert_eq!(count(&log, ":Qn#"), 1, "{:?}", log.lock().unwrap());
    d.set_rate(3, 0, 0.0).unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(count(&log, ":Qe#"), 1);
    assert_eq!(d.set_rate(3, 0, 500.0 * SIDEREAL_DEG_S).unwrap_err().0, 204);
}

#[test]
fn the_guider_routes_the_methods_stops_on_close_and_abort_forgets_the_rates() {
    use crate::methods::Guider;
    use crate::protocol::Request;
    use crate::server::{ConnInfo, Handler, Hub};
    let (m, f) = fake(&[OPEN, &[(":Q#", None)]].concat());
    let m = Arc::new(m);
    let g = Guider::new(m.clone(), "Seestar S50").with_drive(Drive::with_periods(m, Duration::from_millis(40), Duration::from_millis(60)));
    let hub = Hub::default();
    let conn = ConnInfo { id: 9, peer: "127.0.0.1".parse().unwrap() };
    let req = |method: &str, params: serde_json::Value| Request { method: method.into(), id: serde_json::json!(1), params };
    let r = g.call_conn(&req("scope_axis_rate", serde_json::json!({"axis": 0, "rate": 0.5})), &hub, &conn).unwrap();
    assert_eq!(r.result, "0");
    assert!(g.call_conn(&req("scope_get_axis_rates", serde_json::Value::Null), &hub, &conn).unwrap().result.contains("openmount"));
    g.closed(&conn);
    assert_eq!(count(&f.log, ":ZM0,0#"), 1, "closing the owner connection stops the mount");
    g.call_conn(&req("scope_axis_rate", serde_json::json!({"axis": 0, "rate": 0.5})), &hub, &conn).unwrap();
    g.call(&req("scope_abort_slew", serde_json::Value::Null), &hub).unwrap();
    assert_eq!(g.drive.commanded().0, [0.0, 0.0], "abort (:Q#) also ends velocity mode, so the rates are forgotten");
    assert_eq!(g.call_conn(&req("scope_axis_rate", serde_json::json!({"axis": 3, "rate": 0.1})), &hub, &conn).unwrap_err().0, 209);
}

#[test]
fn table_commands_pass_through_with_ownership_and_a_close_ends_the_table() {
    let script = [OPEN, &[
        (":ZTB1700000000000#", Some("1")),
        (":ZTP0,100,200,10,20#", Some("1")),
        (":ZTP500,100,200,10,20#", Some("e23#")),
        (":ZTS#", Some("A,2,62,0,1000,-5#")),
        (":ZO0,0,0,0,0,0#", Some("1")),
        (":ZTE#", Some("1")),
    ]].concat();
    let (d, log) = drive(&script);
    assert_eq!(d.z_command(1, ":ZTB1700000000000#").unwrap(), "1");
    assert_eq!(d.z_command(1, ":ZTP0,100,200,10,20#").unwrap(), "1");
    assert_eq!(d.z_command(1, ":ZTP500,100,200,10,20#").unwrap(), "e23", "firmware faults come back as text");
    assert_eq!(d.z_command(2, ":ZTS#").unwrap(), "A,2,62,0,1000,-5", "anyone may read");
    assert_eq!(d.z_command(2, ":ZTP0,1,2,3,4#").unwrap_err().0, 207, "only the table's owner may write");
    assert_eq!(d.z_command(2, ":ZTB1#").unwrap_err().0, 207);
    assert_eq!(d.z_command(1, ":ZO0,0,0,0,0,0#").unwrap(), "1");
    for bad in [":ZM1,1#", ":ZWD10000#", ":ZB1#", ":ZR#", ":ZWO100#", "ZTS#", ":ZTS#:ZR#", ":ZTS"] {
        assert!(d.z_command(1, bad).is_err(), "{bad} must be refused");
    }
    d.released(2);
    assert_eq!(count(&log, ":ZTE#"), 0);
    d.released(1);
    assert_eq!(count(&log, ":ZTE#"), 1, "the owner's close ends the table");
    assert!(!log.lock().unwrap().iter().any(|c| c.starts_with(":ZM1") || c.starts_with(":ZWD10") || c == ":ZB1#" || c == ":ZR#"));
}

#[test]
fn table_commands_are_not_supported_on_a_stock_mount() {
    let (d, _log) = drive(&[(":ZV#", None)]);
    assert_eq!(d.z_command(1, ":ZTS#").unwrap_err().0, 210);
}
