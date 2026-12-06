// SPDX-License-Identifier: GPL-3.0-or-later
//! Loopback tests of the whole daemon with a fake installer.
use freestar_updater::install::{Installer, Verdict};
use freestar_updater::server::{serve, Config, Handle};
use md5::{Digest, Md5};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Fake {
    verdict: Mutex<Verdict>,
    install_err: Mutex<Option<String>>,
    calls: Mutex<Vec<String>>,
}

impl Fake {
    fn new(v: Verdict) -> Arc<Fake> {
        Arc::new(Fake { verdict: Mutex::new(v), install_err: Mutex::new(None), calls: Mutex::new(vec![]) })
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl Installer for Fake {
    fn check(&self, pkg: &Path) -> Verdict {
        self.calls.lock().unwrap().push(format!("check {}", pkg.file_name().unwrap().to_string_lossy()));
        match &*self.verdict.lock().unwrap() {
            Verdict::Freestar => Verdict::Freestar,
            Verdict::Refused(s) => Verdict::Refused(s.clone()),
        }
    }
    fn install(&self, _pkg: &Path) -> Result<(), String> {
        self.calls.lock().unwrap().push("install".into());
        match &*self.install_err.lock().unwrap() {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }
    fn reboot(&self) {
        self.calls.lock().unwrap().push("reboot".into());
    }
}

struct Rig {
    h: Option<Handle>,
    fake: Arc<Fake>,
    staging: PathBuf,
}

impl Rig {
    fn new(v: Verdict) -> Rig {
        let staging = std::env::temp_dir().join(format!("fsu-srv-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&staging);
        let fake = Fake::new(v);
        let cfg = Config {
            control: "127.0.0.1:0".parse().unwrap(),
            upload: "127.0.0.1:0".parse().unwrap(),
            staging: staging.clone(),
            idle_conn: Duration::from_millis(600),
            idle_recv: Duration::from_millis(300),
        };
        let h = serve(cfg, fake.clone()).unwrap();
        Rig { h: Some(h), fake, staging }
    }
    fn h(&self) -> &Handle {
        self.h.as_ref().unwrap()
    }
    fn control(&self) -> Ctl {
        let s = TcpStream::connect(self.h().control_addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut c = Ctl { r: BufReader::new(s.try_clone().unwrap()), w: s };
        let g = c.line().expect("greeting");
        assert_eq!(g["Event"], "Version");
        assert_eq!(g["name"], "ASI AIR updater");
        c
    }
    fn upload(&self) -> TcpStream {
        TcpStream::connect(self.h().upload_addr).unwrap()
    }
    fn staged(&self) -> Vec<String> {
        match std::fs::read_dir(&self.staging) {
            Ok(d) => d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect(),
            Err(_) => vec![],
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(h) = self.h.take() {
            h.stop();
        }
        let _ = std::fs::remove_dir_all(&self.staging);
    }
}

struct Ctl {
    r: BufReader<TcpStream>,
    w: TcpStream,
}

impl Ctl {
    fn send(&mut self, v: Value) {
        self.w.write_all(format!("{v}\n").as_bytes()).unwrap();
    }
    fn line(&mut self) -> Option<Value> {
        let mut s = String::new();
        match self.r.read_line(&mut s) {
            Ok(0) | Err(_) => None,
            Ok(_) => {
                assert!(s.ends_with("\r\n"), "device lines end CRLF: {s:?}");
                Some(serde_json::from_str(s.trim_end()).unwrap())
            }
        }
    }
    /// The next line that is an event of this name, skipping nothing else.
    fn event(&mut self, name: &str) -> Value {
        let v = self.line().unwrap_or_else(|| panic!("no {name} event"));
        assert_eq!(v["Event"], name, "{v}");
        assert_eq!(v["route"], json!([]));
        v
    }
    fn closed(&mut self) -> bool {
        let mut b = [0u8; 1];
        match self.r.get_mut().read(&mut b) {
            Ok(n) => n == 0, // EOF
            Err(e) => !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut), // reset
        }
    }
}

fn md5hex(d: &[u8]) -> String {
    Md5::digest(d).iter().map(|x| format!("{x:02x}")).collect()
}

fn begin(id: i64, data: &[u8]) -> Value {
    json!({"id": id, "method": "begin_recv",
           "params": [{"file_name": "air", "run_update": true, "file_len": data.len(), "md5": md5hex(data)}]})
}

#[test]
fn heartbeat_and_unknown_methods() {
    let rig = Rig::new(Verdict::Freestar);
    let mut c = rig.control();
    c.send(json!({"id": 1, "method": "test_connection"}));
    let r = c.line().unwrap();
    assert_eq!((r["result"].clone(), r["code"].clone(), r["id"].clone()), (json!("server connected!"), json!(0), json!(1)));
    for m in ["trigger_test_crash", "ota_get_session", "nope"] {
        c.send(json!({"id": 2, "method": m}));
        let r = c.line().unwrap();
        assert_eq!((r["code"].clone(), r["id"].clone()), (json!(103), json!(2)), "{m}");
    }
    c.w.write_all(b"this is not json\n").unwrap();
    assert_eq!(c.line().unwrap()["code"], 100);
    c.send(json!({"id": 3, "method": "stop_recv"}));
    let r = c.line().unwrap();
    assert_eq!((r["result"].clone(), r["code"].clone()), (json!(0), json!(0)));
}

#[test]
fn a_third_connection_is_closed_at_once() {
    let rig = Rig::new(Verdict::Freestar);
    let _a = rig.control();
    let _b = rig.control();
    let s = TcpStream::connect(rig.h().control_addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut c = Ctl { r: BufReader::new(s.try_clone().unwrap()), w: s };
    assert!(c.closed());
}

#[test]
fn a_silent_connection_is_closed_after_the_idle_time() {
    let rig = Rig::new(Verdict::Freestar);
    let mut c = rig.control();
    c.r.get_mut().set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    assert!(c.closed());
}

#[test]
fn an_over_long_line_closes_the_connection() {
    let rig = Rig::new(Verdict::Freestar);
    let mut c = rig.control();
    let junk = vec![b'a'; 200 * 1024];
    let _ = c.w.write_all(&junk);
    assert!(c.closed());
}

#[test]
fn a_good_release_is_installed_and_the_unit_reboots() {
    let rig = Rig::new(Verdict::Freestar);
    let data = vec![42u8; 150_000];
    let mut c = rig.control();
    let mut u = rig.upload();
    c.send(begin(100, &data));
    let r = c.line().unwrap();
    assert_eq!((r["result"].clone(), r["id"].clone()), (json!(0), json!(100)), "{r}");
    u.write_all(&data).unwrap();
    assert_eq!(c.event("Receive")["state"], "complete");
    for desc in ["copy file", "write disk", "restart server"] {
        let e = c.event("Update");
        assert_eq!((e["state"].clone(), e["desc"].clone()), (json!("working"), json!(desc)));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(rig.fake.calls(), vec!["check air", "install", "reboot"]);
    assert!(rig.staged().is_empty(), "{:?}", rig.staged());
}

#[test]
fn a_zwo_package_is_refused_and_nothing_is_installed() {
    let rig = Rig::new(Verdict::Refused("a ZWO firmware package".into()));
    let data = vec![1u8; 5000];
    let mut c = rig.control();
    let mut u = rig.upload();
    c.send(begin(1, &data));
    c.line().unwrap();
    u.write_all(&data).unwrap();
    assert_eq!(c.event("Receive")["state"], "complete");
    let e = c.event("Update");
    assert_eq!((e["state"].clone(), e["desc"].clone(), e["code"].clone()), (json!("fail"), json!("error"), json!(525)));
    assert_eq!(e["error"], "a ZWO firmware package");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(rig.fake.calls(), vec!["check air"]);
    assert!(rig.staged().is_empty());
}

#[test]
fn a_failed_install_does_not_reboot() {
    let rig = Rig::new(Verdict::Freestar);
    *rig.fake.install_err.lock().unwrap() = Some("no space".into());
    let data = vec![2u8; 3000];
    let mut c = rig.control();
    let mut u = rig.upload();
    c.send(begin(1, &data));
    c.line().unwrap();
    u.write_all(&data).unwrap();
    c.event("Receive");
    c.event("Update"); // copy file
    c.event("Update"); // write disk
    let e = c.event("Update");
    assert_eq!((e["state"].clone(), e["error"].clone()), (json!("fail"), json!("no space")));
    std::thread::sleep(Duration::from_millis(100));
    assert!(!rig.fake.calls().contains(&"reboot".to_string()));
    assert!(rig.staged().is_empty());
}

#[test]
fn a_wrong_md5_is_reported_and_leaves_nothing() {
    let rig = Rig::new(Verdict::Freestar);
    let data = vec![3u8; 2000];
    let mut c = rig.control();
    let mut u = rig.upload();
    let mut b = begin(1, &data);
    b["params"][0]["md5"] = json!(md5hex(b"other"));
    c.send(b);
    c.line().unwrap();
    u.write_all(&data).unwrap();
    assert_eq!(c.event("Receive")["state"], "md5 verify_fail");
    assert_eq!(c.event("Update")["state"], "fail");
    assert!(rig.fake.calls().is_empty());
    assert!(rig.staged().is_empty());
}

#[test]
fn a_stalled_upload_ends_at_the_receive_timeout_and_frees_the_slot() {
    let rig = Rig::new(Verdict::Freestar);
    let data = vec![4u8; 4000];
    let mut c = rig.control();
    let mut u = rig.upload();
    c.send(begin(1, &data));
    c.line().unwrap();
    u.write_all(&data[..1000]).unwrap(); // then nothing
    assert_eq!(c.event("Receive")["state"], "recv timeout");
    assert_eq!(c.event("Update")["code"], 204);
    assert!(rig.staged().is_empty());
    // The slot is free again: a new upload on a new 4361 connection is accepted.
    let mut u2 = rig.upload();
    c.send(begin(2, &data));
    assert_eq!(c.line().unwrap()["result"], 0);
    u2.write_all(&data).unwrap();
    assert_eq!(c.event("Receive")["state"], "complete");
}

#[test]
fn begin_recv_needs_a_4361_connection() {
    let rig = Rig::new(Verdict::Freestar);
    let mut c = rig.control();
    c.send(begin(1, b"abc"));
    let r = c.line().unwrap();
    assert_eq!((r["code"].clone(), r["id"].clone()), (json!(524), json!(1)));
}

#[test]
fn a_second_begin_recv_while_one_is_active_gets_524() {
    let rig = Rig::new(Verdict::Freestar);
    let data = vec![5u8; 4000];
    let mut c = rig.control();
    let mut c2 = rig.control();
    let _u = rig.upload();
    let _u2 = rig.upload();
    c.send(begin(1, &data));
    assert_eq!(c.line().unwrap()["result"], 0);
    c2.send(begin(2, &data));
    assert_eq!(c2.line().unwrap()["code"], 524);
}

#[test]
fn bad_begin_recv_params_get_the_spec_codes() {
    let rig = Rig::new(Verdict::Freestar);
    let mut c = rig.control();
    let _u = rig.upload();
    c.send(json!({"id": 1, "method": "begin_recv", "params": [{"file_name": "../x", "run_update": true, "file_len": 9, "md5": "x"}]}));
    assert_eq!(c.line().unwrap()["code"], 102);
    c.send(json!({"id": 2, "method": "begin_recv"}));
    assert_eq!(c.line().unwrap()["code"], 107);
    c.send(json!({"id": 3, "method": "begin_recv", "params": [{"file_name": "a", "run_update": true, "file_len": 0, "md5": "x"}]}));
    assert_eq!(c.line().unwrap()["code"], 1);
}

#[test]
fn events_reach_every_connection_from_the_requesters_host() {
    let rig = Rig::new(Verdict::Refused("no".into()));
    let data = vec![6u8; 1000];
    let mut c = rig.control();
    let mut other = rig.control(); // same host (127.0.0.1): it gets the events too
    let mut u = rig.upload();
    c.send(begin(1, &data));
    c.line().unwrap();
    u.write_all(&data).unwrap();
    assert_eq!(c.event("Receive")["state"], "complete");
    assert_eq!(other.event("Receive")["state"], "complete");
}

#[test]
fn startup_clears_stale_uploads_but_nothing_else() {
    let staging = std::env::temp_dir().join(format!("fsu-stale-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(staging.join("keepdir")).unwrap();
    std::fs::write(staging.join("air"), b"half an upload").unwrap();
    std::fs::write(staging.join("keepdir").join("x"), b"not ours").unwrap();
    let cfg = Config {
        control: "127.0.0.1:0".parse().unwrap(),
        upload: "127.0.0.1:0".parse().unwrap(),
        staging: staging.clone(),
        idle_conn: Duration::from_millis(600),
        idle_recv: Duration::from_millis(300),
    };
    let h = serve(cfg, Fake::new(Verdict::Freestar)).unwrap();
    assert!(!staging.join("air").exists());
    assert!(staging.join("keepdir").join("x").exists(), "a directory is never removed");
    h.stop();
    let _ = std::fs::remove_dir_all(&staging);
}
