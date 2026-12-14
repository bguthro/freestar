// SPDX-License-Identifier: GPL-3.0-or-later
//! Black-box: run the real binary against a fake stock imager. A thread that panics prints "panicked" to stderr
//! (the release profile aborts instead), so each test fails on any.
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream, UdpSocket};
use std::os::unix::net::UnixDatagram;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CLASSIFICATION: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/classification.json");

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn tmpdir() -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    // short: a Unix socket path must fit in about 100 bytes
    let d = PathBuf::from("/tmp").join(format!("fs-sys-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A fake stock imager on `l`: answers `get_setting`, logs every method it is sent. Like the real 32-bit imager
/// (observed on the unit 2026-12-10), it echoes the request id modulo 2^32.
fn fake_stock(l: TcpListener) -> Arc<Mutex<Vec<String>>> {
    let log = Arc::new(Mutex::new(Vec::new()));
    let lg = log.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(s) = s else { continue };
            let lg = lg.clone();
            std::thread::spawn(move || {
                let mut w = s.try_clone().unwrap();
                for line in BufReader::new(s).lines() {
                    let Ok(line) = line else { return };
                    let v: Value = serde_json::from_str(&line).unwrap();
                    let m = v["method"].as_str().unwrap_or("").to_owned();
                    lg.lock().unwrap().push(m.clone());
                    let body = if m == "get_setting" {
                        "\"result\":{\"lang\":\"en\",\"beep_volume\":\"close\",\"auto_power_off\":false},\"code\":0".to_owned()
                    } else if m == "scope_park" {
                        "\"result\":0,\"code\":0".to_owned()
                    } else {
                        "\"error\":\"method not found\",\"code\":103".to_owned()
                    };
                    let _ = w.write_all(format!("{{\"jsonrpc\":\"2.0\",\"Timestamp\":\"1.0\",\"method\":\"{m}\",{body},\"id\":{}}}\r\n", v["id"].as_u64().map(|n| (n % (1u64 << 32)) as u32).unwrap_or(0)).as_bytes());
                }
            });
        }
    });
    log
}

struct Daemon {
    child: Child,
    port: u16,
    dir: PathBuf,
}

impl Daemon {
    fn spawn(stock: u16, extra_env: Option<(&str, &str)>) -> Daemon {
        Daemon::spawn_args(stock, extra_env, &[])
    }

    fn spawn_args(stock: u16, extra_env: Option<(&str, &str)>, extra_args: &[&str]) -> Daemon {
        let (port, dir) = (free_port(), tmpdir());
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_freestar-system"));
        cmd.args(["--listen", &format!("127.0.0.1:{port}"), "--stock", &format!("127.0.0.1:{stock}")])
            .args(["--classification", CLASSIFICATION, "--state", dir.join("system.json").to_str().unwrap()])
            .args(extra_args)
            .env_remove("NOTIFY_SOCKET")
            .stderr(Stdio::piped());
        if let Some((k, v)) = extra_env {
            cmd.env(k, v);
        }
        Daemon { child: cmd.spawn().unwrap(), port, dir }
    }

    /// Connect and ask until the daemon answers (it closes connections unanswered until seeded).
    fn ask_when_ready(&self, line: &str) -> String {
        let t0 = Instant::now();
        loop {
            assert!(t0.elapsed() < Duration::from_secs(15), "daemon never answered");
            if let Ok(mut s) = TcpStream::connect(("127.0.0.1", self.port)) {
                s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                if s.write_all(line.as_bytes()).is_ok() {
                    let mut out = String::new();
                    if BufReader::new(s).read_line(&mut out).unwrap_or(0) > 0 {
                        return out;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn stop(&mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let mut err = String::new();
        let _ = self.child.stderr.take().unwrap().read_to_string(&mut err);
        err
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// This host's address on a non-loopback interface, if it has one.
fn outside_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

#[test]
fn serves_lines_on_loopback_only() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let stock = l.local_addr().unwrap().port();
    let log = fake_stock(l);
    let mut d = Daemon::spawn(stock, None);
    let r = d.ask_when_ready("{\"method\":\"popen\",\"id\":1156}\r\n");
    assert!(r.ends_with("}\r\n"), "{r:?}");
    assert!(r.contains("\"method\":\"popen\",\"error\":\"not supported\",\"code\":210,\"id\":1156}"), "{r}");
    let r = d.ask_when_ready("{\"method\":\"no_such_method\",\"id\":\"s\"}\n");
    assert!(r.contains("\"error\":\"method not found\",\"code\":103,\"id\":\"s\"}"), "{r}");
    assert_eq!(log.lock().unwrap()[0], "get_setting", "seeded from stock before serving");
    if let Some(ip) = outside_ip() {
        assert!(TcpStream::connect_timeout(&(ip, d.port).into(), Duration::from_secs(1)).is_err(), "reachable on {ip}");
    }
    let err = d.stop();
    assert!(!err.contains("panicked"), "{err}");
    assert!(!err.contains("1156"), "request ids are not logged at this level: {err}");
}

#[test]
fn a_non_loopback_listen_address_is_refused() {
    let out = Command::new(env!("CARGO_BIN_EXE_freestar-system")).args(["--listen", "0.0.0.0:4706", "--classification", CLASSIFICATION]).output().unwrap();
    assert!(!out.status.success());
    let out = Command::new(env!("CARGO_BIN_EXE_freestar-system")).args(["--stock", "192.0.2.1:4700", "--classification", CLASSIFICATION]).output().unwrap();
    assert!(!out.status.success());
}

fn exits_non_zero_with_one_line(classification: &str) {
    let dir = tmpdir();
    let out = Command::new(env!("CARGO_BIN_EXE_freestar-system"))
        .args(["--listen", &format!("127.0.0.1:{}", free_port()), "--stock", &format!("127.0.0.1:{}", free_port())])
        .args(["--classification", classification, "--state", dir.join("system.json").to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!out.status.success(), "exit status {:?}", out.status);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("classification"), "{err}");
}

#[test]
fn a_missing_classification_exits_non_zero() {
    exits_non_zero_with_one_line("/nonexistent/system-classification.json");
}

#[test]
fn a_wrong_version_or_malformed_classification_exits_non_zero() {
    let dir = tmpdir();
    let text = std::fs::read_to_string(CLASSIFICATION).unwrap();
    let wrong = dir.join("v2.json");
    std::fs::write(&wrong, text.replacen("\"version\": 1", "\"version\": 2", 1)).unwrap();
    assert_ne!(std::fs::read_to_string(&wrong).unwrap(), text, "the version was rewritten");
    exits_non_zero_with_one_line(wrong.to_str().unwrap());
    let bad = dir.join("bad.json");
    std::fs::write(&bad, &text[..text.len() / 2]).unwrap();
    exits_non_zero_with_one_line(bad.to_str().unwrap());
}

#[test]
fn ready_is_sent_only_after_seeding_from_a_stock_that_starts_late() {
    let dir = tmpdir();
    let sock_path = dir.join("notify");
    let sock = UnixDatagram::bind(&sock_path).unwrap();
    sock.set_read_timeout(Some(Duration::from_millis(1500))).unwrap();
    let stock = free_port();
    let mut d = Daemon::spawn(stock, Some(("NOTIFY_SOCKET", sock_path.to_str().unwrap())));
    let mut buf = [0u8; 64];
    assert!(sock.recv(&mut buf).is_err(), "READY before stock answered");
    // still alive and waiting: stock being down is no reason to exit
    assert!(d.child.try_wait().unwrap().is_none());
    let log = fake_stock(TcpListener::bind(("127.0.0.1", stock)).unwrap());
    sock.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let n = sock.recv(&mut buf).expect("READY after seeding");
    assert_eq!(&buf[..n], b"READY=1");
    assert_eq!(*log.lock().unwrap(), ["get_setting"], "stock was asked before READY");
    let err = d.stop();
    assert!(!err.contains("panicked"), "{err}");
}

#[test]
fn the_binary_answers_the_answer_methods_itself_and_stock_never_sees_them() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let stock = l.local_addr().unwrap().port();
    let log = fake_stock(l);
    let mut d = Daemon::spawn(stock, None);
    let r = d.ask_when_ready("{\"method\":\"test_connection\",\"id\":1}\r\n");
    assert!(r.contains("\"method\":\"test_connection\",\"result\":\"server connected!\",\"code\":0,\"id\":1}"), "{r}");
    let r = d.ask_when_ready("{\"method\":\"get_power_supply\",\"id\":2}\r\n");
    assert!(r.contains("\"error\":\"not supported\",\"code\":210,\"id\":2}"), "{r}");
    for m in ["test", "need_reboot", "pi_get_time"] {
        let r = d.ask_when_ready(&format!("{{\"method\":\"{m}\",\"id\":3}}\r\n"));
        assert!(!r.contains("not built"), "{m}: {r}");
    }
    assert_eq!(*log.lock().unwrap(), ["get_setting"], "only the seed reached stock");
    let err = d.stop();
    assert!(!err.contains("panicked"), "{err}");
}

/// `GET /metrics` on `port`, or None while nothing answers.
fn scrape(port: u16) -> Option<String> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    s.write_all(b"GET /metrics HTTP/1.0\r\n\r\n").ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

#[test]
fn metrics_serve_the_battery_even_when_stock_never_answers() {
    let power = tmpdir();
    for (rel, text) in [("battery/capacity", "21\n"), ("battery/voltage_now", "3536000\n"), ("bq25890-charger/online", "1\n"), ("bq25890-charger/temp", "8\n")] {
        let p = power.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let mport = free_port();
    // Stock is never started: the port is free, so seeding never completes, and the metrics must not wait for it.
    let mut d = Daemon::spawn_args(free_port(), None, &["--metrics", &format!("127.0.0.1:{mport}"), "--power-root", power.to_str().unwrap()]);
    let t0 = Instant::now();
    let body = loop {
        if let Some(b) = scrape(mport).filter(|b| b.contains("freestar_battery_percent{daemon=\"system\"} 21")) {
            break b;
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "no battery gauge served");
        std::thread::sleep(Duration::from_millis(100));
    };
    for want in ["freestar_battery_volts{daemon=\"system\"} 3.536", "freestar_charger_online{daemon=\"system\"} 1", "freestar_charger_temperature_celsius{daemon=\"system\"} 8"] {
        assert!(body.contains(want), "{want} in {body}");
    }
    let err = d.stop();
    assert!(!err.contains("panicked"), "{err}");
    let _ = std::fs::remove_dir_all(&power);
}

#[test]
fn one_port_serves_the_battery_and_the_imaging_daemons_that_are_up() {
    let live = freestar_telemetry::Registry::new();
    live.gauge("freestar_soc_temperature_celsius", "SoC.", &[]).set(41.0);
    let live_addr = freestar_telemetry::serve(live, "127.0.0.1:0").unwrap();
    let dead = free_port();
    let power = tmpdir();
    let p = power.join("battery/capacity");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, "30\n").unwrap();
    let mport = free_port();
    let mut d = Daemon::spawn_args(
        free_port(),
        None,
        &["--metrics", &format!("127.0.0.1:{mport}"), "--power-root", power.to_str().unwrap(), "--source", &format!("stackd={live_addr}"), "--source", &format!("camerad=127.0.0.1:{dead}")],
    );
    let t0 = Instant::now();
    let body = loop {
        if let Some(b) = scrape(mport).filter(|b| b.contains("freestar_battery_percent{daemon=\"system\"} 30")) {
            break b;
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "no battery gauge served");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(body.contains("freestar_soc_temperature_celsius{daemon=\"stackd\"} 41"), "{body}");
    assert!(!body.contains("camerad"), "a dead source is left out: {body}");
    let err = d.stop();
    assert!(!err.contains("panicked"), "{err}");
    let _ = std::fs::remove_dir_all(&power);
}

#[test]
fn a_source_that_is_not_loopback_is_refused() {
    let mut d = Daemon::spawn_args(free_port(), None, &["--metrics", "127.0.0.1:0", "--source", "stackd=192.0.2.1:9477"]);
    let t0 = Instant::now();
    while d.alive() && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!d.alive(), "a non-loopback source must stop the daemon");
    let err = d.stop();
    assert!(err.contains("--source") && err.contains("loopback"), "{err}");
}

fn power_tree(capacity: &str, online: &str) -> PathBuf {
    let power = tmpdir();
    for (rel, text) in [("battery/capacity", capacity), ("bq25890-charger/online", online)] {
        let p = power.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    power
}

fn parks(log: &Arc<Mutex<Vec<String>>>) -> usize {
    log.lock().unwrap().iter().filter(|m| *m == "scope_park").count()
}

#[test]
fn park_below_parks_a_flat_battery_once_and_ignores_the_other_cases() {
    // A flat gauge, no charger: stock is sent one scope_park, and not a second on later reads.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let log = fake_stock(l);
    let flat = power_tree("4\n", "0\n");
    let mut d = Daemon::spawn_args(port, None, &["--park-below", "5", "--power-root", flat.to_str().unwrap()]);
    let t0 = Instant::now();
    while parks(&log) == 0 {
        assert!(t0.elapsed() < Duration::from_secs(10), "never parked");
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(parks(&log), 1);
    assert!(!d.stop().contains("panicked"));
    // A charged battery, a charger online, and no flag at all: never parked.
    for (cap, on, args) in [("50", "0", vec!["--park-below", "5"]), ("2", "1", vec!["--park-below", "5"]), ("2", "0", vec![])] {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let log = fake_stock(l);
        let tree = power_tree(cap, on);
        let mut a = args.clone();
        a.extend(["--power-root", tree.to_str().unwrap()]);
        let mut d = Daemon::spawn_args(port, None, &a);
        d.ask_when_ready("{\"id\":1,\"method\":\"get_setting\"}\r\n");
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(parks(&log), 0, "{cap} {on} {args:?}");
        assert!(!d.stop().contains("panicked"));
        let _ = std::fs::remove_dir_all(&tree);
    }
    let _ = std::fs::remove_dir_all(&flat);
}

#[test]
fn a_park_below_outside_one_to_fifty_is_refused() {
    for bad in ["0", "51", "five", "-3"] {
        let out = Command::new(env!("CARGO_BIN_EXE_freestar-system")).args(["--park-below", bad, "--classification", CLASSIFICATION]).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{bad}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("--park-below"), "{err}");
    }
}
