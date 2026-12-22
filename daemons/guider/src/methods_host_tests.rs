// SPDX-License-Identifier: GPL-3.0-or-later
//! `pi_set_time`, `set_user_location` and `get_user_location`. Every time and place here is made up.
use super::*;
use crate::mount::StreamSerial;
use crate::startup::Clock;
use serde_json::json;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct FakeHost {
    log: Mutex<Vec<String>>,
    refuse_zone: bool,
}

impl crate::host::Host for FakeHost {
    fn set_zone(&self, zone: &str) -> Result<(), String> {
        self.log.lock().unwrap().push(format!("zone {zone}"));
        if self.refuse_zone {
            Err("no such zone".into())
        } else {
            Ok(())
        }
    }
    fn set_clock(&self, c: &crate::host::Calendar, zone: Option<&str>) -> Result<(), String> {
        self.log.lock().unwrap().push(format!("clock {}-{}-{} {}:{}:{} in {:?}", c.year, c.mon, c.day, c.hour, c.min, c.sec, zone));
        Ok(())
    }
    fn clock(&self) -> Clock {
        Clock { year: 2030, month: 3, day: 4, hour: 5, minute: 6, second: 7, west_minutes: 300 }
    }
}

/// A guider whose mount acks every command with `1` and logs what it was sent.
fn rig(host: bool, dir: &std::path::Path) -> (Guider, Arc<FakeHost>, Arc<Mutex<Vec<String>>>) {
    let (a, mut b) = UnixStream::pair().unwrap();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let l = sent.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 128];
        loop {
            match b.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    l.lock().unwrap().push(String::from_utf8_lossy(&buf[..n]).into_owned());
                    let _ = b.write_all(b"1");
                }
            }
        }
    });
    let mount = Mount::new(Some(Box::new(StreamSerial(a)))).with_timeout(Duration::from_millis(300));
    let fake = Arc::new(FakeHost::default());
    let mut g = Guider::new(Arc::new(mount), "Seestar S50");
    if host {
        g = g.with_host(fake.clone(), dir.join("guider.json"));
    }
    (g, fake, sent)
}

fn call(g: &Guider, method: &str, params: serde_json::Value) -> Result<Success, Failure> {
    g.call(&Request { method: method.into(), id: json!(1), params }, &Hub::new())
}

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("freestar-guider-host-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn time_params() -> serde_json::Value {
    json!([{"year": 2030, "mon": 3, "day": 4, "hour": 5, "min": 6, "sec": 7, "time_zone": "America/Chicago"}])
}

#[test]
fn the_three_methods_are_not_found_without_a_host() {
    let d = temp("nohost");
    let (g, _, _) = rig(false, &d);
    for m in ["pi_set_time", "set_user_location", "get_user_location"] {
        assert_eq!(call(&g, m, json!({})).unwrap_err().0, 103, "{m}");
    }
}

#[test]
fn pi_set_time_sets_the_zone_then_the_clock_then_the_mount() {
    let d = temp("time");
    let (g, host, sent) = rig(true, &d);
    let ok = call(&g, "pi_set_time", time_params()).unwrap();
    assert_eq!(ok.result, "0");
    assert_eq!(*host.log.lock().unwrap(), vec!["zone America/Chicago", "clock 2030-3-4 5:6:7 in Some(\"America/Chicago\")"]);
    assert_eq!(*sent.lock().unwrap(), vec![":SH0#", ":SG+05:00#", ":SC03/04/30#", ":SL05:06:07#"], "the mount gets the host clock that was just set");
}

#[test]
fn pi_set_time_with_only_a_zone_leaves_the_clock_alone() {
    let d = temp("zone");
    let (g, host, _) = rig(true, &d);
    call(&g, "pi_set_time", json!({"time_zone": "Etc/UTC"})).unwrap();
    assert_eq!(*host.log.lock().unwrap(), vec!["zone Etc/UTC"]);
}

#[test]
fn pi_set_time_needs_all_six_calendar_members() {
    let d = temp("partial");
    let (g, host, _) = rig(true, &d);
    call(&g, "pi_set_time", json!([{"year": 2030, "mon": 3, "day": 4, "hour": 5, "min": 6, "sec": -1}])).unwrap();
    assert!(host.log.lock().unwrap().is_empty());
}

#[test]
fn pi_set_time_wants_an_object() {
    let d = temp("badtime");
    let (g, _, _) = rig(true, &d);
    assert_eq!(call(&g, "pi_set_time", json!(null)).unwrap_err().0, 107);
    assert_eq!(call(&g, "pi_set_time", json!([5])).unwrap_err().0, 107);
}

#[test]
fn a_refused_zone_is_216_and_nothing_else_is_done() {
    let d = temp("refuse");
    let (a, _, sent) = rig(true, &d);
    let host = Arc::new(FakeHost { refuse_zone: true, ..Default::default() });
    let g = a.with_host(host.clone(), d.join("guider.json"));
    assert_eq!(call(&g, "pi_set_time", time_params()).unwrap_err().0, 216);
    assert_eq!(*host.log.lock().unwrap(), vec!["zone America/Chicago"]);
    assert!(sent.lock().unwrap().is_empty());
}

#[test]
fn set_user_location_stores_the_site_keeps_the_other_settings_and_sets_the_mount() {
    let d = temp("site");
    let f = d.join("guider.json");
    std::fs::write(&f, "{\"device\":\"/dev/ttyS3\",\"trace\":true}").unwrap();
    let (g, _, sent) = rig(true, &d);
    let ok = call(&g, "set_user_location", json!({"lon": -10.5, "lat": 20.25, "force": true})).unwrap();
    assert_eq!(ok.result, "0");
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    assert_eq!(saved["site"], json!({"lat": 20.25, "lon": -10.5}));
    assert_eq!(saved["device"], "/dev/ttyS3");
    assert_eq!(saved["trace"], true);
    assert_eq!(*sent.lock().unwrap(), vec![":St+20*15'00#", ":Sg+010*30'00#"]);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(call(&g, "get_user_location", json!(null)).unwrap().result, "[-10.500000,20.250000]");
}

#[test]
fn set_user_location_checks_its_params() {
    let d = temp("badsite");
    let (g, _, sent) = rig(true, &d);
    assert_eq!(call(&g, "set_user_location", json!({"lon": 1.0})).unwrap_err().0, 104);
    assert_eq!(call(&g, "set_user_location", json!({"lon": "x", "lat": 1.0})).unwrap_err().0, 104);
    assert_eq!(call(&g, "set_user_location", json!({"lon": 181.0, "lat": 1.0})).unwrap_err().0, 204);
    assert_eq!(call(&g, "set_user_location", json!({"lon": 1.0, "lat": -90.5})).unwrap_err().0, 204);
    assert!(!d.join("guider.json").exists(), "a refused site writes nothing");
    assert!(sent.lock().unwrap().is_empty());
}

#[test]
fn get_user_location_without_a_site_is_204() {
    let d = temp("nosite");
    let (g, _, _) = rig(true, &d);
    assert_eq!(call(&g, "get_user_location", json!(null)).unwrap_err().0, 204);
}

#[test]
fn a_config_file_that_cannot_be_read_is_not_replaced_by_one_with_only_the_site() {
    // review R19: a hand edit with a trailing comma read as `{}`, and the next location the app sent wrote `guider.json` with `site` alone:
    // the admission mode, the public key and the device were gone, and the bridge was open from the next start
    let dir = std::env::temp_dir().join(format!("freestar-site-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("guider.json");
    let broken = r#"{"admission": "signed", "public_key": "abc",}"#;
    std::fs::write(&path, broken).unwrap();
    use crate::methods::host_methods::save_site;
    assert!(save_site(&path, 10.0, 20.0).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken, "the file was overwritten");
    std::fs::remove_file(&path).unwrap();
    save_site(&path, 10.0, 20.0).unwrap(); // no file yet: one is made
    assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(&path).unwrap()).unwrap()["site"]["lat"], 10.0);
    std::fs::write(&path, r#"{"admission":"signed"}"#).unwrap();
    save_site(&path, 11.0, 21.0).unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!((v["admission"].as_str(), v["site"]["lat"].as_f64()), (Some("signed"), Some(11.0)), "other members are kept");
    std::fs::remove_dir_all(&dir).unwrap();
}

