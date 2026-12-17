// SPDX-License-Identifier: GPL-3.0-or-later
//! Black-box: run the real binary, talk to its three listeners, and fuzz them. A thread that panics prints
//! "panicked" to stderr (the release profile aborts instead), so the test counts those and fails on any.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

struct Daemon {
    child: Child,
    json: u16,
    control: u16,
    raw: u16,
}

impl Daemon {
    fn start() -> Daemon {
        let (json, control, raw) = (free_port(), free_port(), free_port());
        let child = Command::new(env!("CARGO_BIN_EXE_freestar-guider"))
            .args(["--listen", &format!("127.0.0.1:{json}"), "--control", &format!("127.0.0.1:{control}"), "--bridge", &format!("127.0.0.1:{raw}")])
            .args(["--config", "/nonexistent/guider.json"])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let d = Daemon { child, json, control, raw };
        let t0 = Instant::now();
        while TcpStream::connect(("127.0.0.1", d.json)).is_err() || TcpStream::connect(("127.0.0.1", d.control)).is_err() {
            assert!(t0.elapsed() < Duration::from_secs(10), "daemon did not listen");
            std::thread::sleep(Duration::from_millis(50));
        }
        d
    }
    fn ask(&self, port: u16, line: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(line.as_bytes()).unwrap();
        let mut r = BufReader::new(s);
        let mut out = String::new();
        r.read_line(&mut out).unwrap();
        out
    }
    /// `ask`, tried again for up to `within` while the daemon refuses or resets: just after a flood of connections its slots may still be
    /// held by the last ones until the idle limit (15 s) closes them, which is a refusal, not a crash.
    fn ask_eventually(&self, port: u16, line: &str, within: Duration) -> String {
        let end = Instant::now() + within;
        loop {
            let attempt = (|| -> std::io::Result<String> {
                let mut s = TcpStream::connect(("127.0.0.1", port))?;
                s.set_read_timeout(Some(Duration::from_secs(3)))?;
                s.write_all(line.as_bytes())?;
                let mut out = String::new();
                BufReader::new(s).read_line(&mut out)?;
                Ok(out)
            })();
            match attempt {
                Ok(out) if !out.is_empty() => return out,
                _ if Instant::now() >= end => return String::new(),
                _ => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }
    fn stop(&mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let mut err = String::new();
        let _ = self.child.stderr.take().unwrap().read_to_string(&mut err);
        err
    }
}

#[test]
fn answers_on_4400_and_4040_with_the_stock_shapes() {
    let mut d = Daemon::start();
    let r = d.ask(d.json, "{\"method\":\"test_connection\",\"id\":1156}\n");
    assert!(r.contains("\"method\":\"test_connection\",\"result\":\"server connected!\",\"code\":0,\"id\":1156}"), "{r}");
    let r = d.ask(d.json, "{\"method\":\"scope_get_mode\",\"id\":273}\n");
    assert!(r.contains("\"code\":315"), "no mount on this host: {r}");
    let r = d.ask(d.control, "{\"method\":\"disconnect\",\"id\":1}\n");
    assert!(r.contains("\"result\":0"), "{r}");
    let r = d.ask(d.control, "{\"method\":\"set_settings\",\"id\":2,\"params\":{\"setting\":{\"baudrate\":9600}}}\n");
    assert!(r.contains("\"result\":0"), "{r}");
    let err = d.stop();
    assert!(!err.contains("panicked"), "{err}");
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn fuzzing_every_listener_never_panics_a_thread_and_the_daemon_still_answers() {
    let mut d = Daemon::start();
    let ports = [d.json, d.control, d.raw];
    let mut handles = Vec::new();
    for t in 0..6u64 {
        handles.push(std::thread::spawn(move || {
            let mut rng = Rng(0x9e3779b97f4a7c15 ^ (t + 1));
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(2) {
                let port = ports[(rng.next() % 3) as usize];
                let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else { continue };
                let _ = s.set_write_timeout(Some(Duration::from_millis(200)));
                let n = (rng.next() % 600) as usize;
                let mut buf: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
                match rng.next() % 4 {
                    0 => buf.extend_from_slice(b"\n{\"id\":1,\"method\":\"scope_get_state\"}\n"),
                    1 => buf = b"{\"id\":1,\"method\":\"set_settings\",\"params\":[[[[{\"setting\":{\"baudrate\":\"\xff\"}}]]]]}\r".to_vec(),
                    2 => buf.extend(std::iter::repeat_n(b'{', 70_000)),
                    _ => {}
                }
                let _ = s.write_all(&buf);
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let r = d.ask_eventually(d.json, "{\"method\":\"test_connection\",\"id\":7}\n", Duration::from_secs(25));
    assert!(r.contains("\"id\":7"), "still answering after the fuzz: {r}");
    let err = d.stop();
    assert!(!err.contains("panicked"), "a thread panicked:\n{err}");
}
