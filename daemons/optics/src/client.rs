// SPDX-License-Identifier: GPL-3.0-or-later
//! How the other daemons move the focuser: ask `freestar-opticsd` on its socket.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const SOCKET: &str = "/run/freestar/optics.sock";

/// A move asked while the one before is still settling is asked again for this long.
const BUSY_WAIT: Duration = Duration::from_secs(5);
/// The whole travel takes under 5 s.
const MOVE_WAIT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(50);

pub struct Client(pub PathBuf);

impl Client {
    fn call(&self, method: &str, params: Value) -> Option<Value> {
        let mut s = UnixStream::connect(&self.0).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
        s.set_write_timeout(Some(Duration::from_secs(3))).ok()?;
        writeln!(s, "{}", json!({"id": 0, "method": method, "params": params})).ok()?;
        let mut line = String::new();
        BufReader::new(s.take(1 << 16)).read_line(&mut line).ok()?;
        serde_json::from_str(line.trim()).ok()
    }

    fn result(&self, method: &str) -> Option<Value> {
        self.call(method, json!({})).filter(|r| r["code"] == 0).map(|r| r["result"].clone())
    }

    pub fn position(&self) -> Option<i64> {
        self.result("get_focuser_position")?.as_i64()
    }

    /// The app's light-pollution filter (`stack_lenhance`), which the daemon keeps under the hand-over.
    pub fn lp(&self) -> Option<bool> {
        self.result("get_setting")?["stack_lenhance"].as_bool()
    }

    /// Starts a move; `quiet` keeps its `FocuserMove` events back (for a sweep that sends its own). False if it was not accepted.
    pub fn start_move(&self, position: i64, quiet: bool) -> bool {
        let end = Instant::now() + BUSY_WAIT;
        loop {
            let Some(reply) = self.call("move_focuser", json!({"step": position, "ret_step": true, "quiet": quiet})) else { return false };
            if reply["code"] != 203 || Instant::now() >= end {
                return reply["code"] == 0;
            }
            std::thread::sleep(POLL);
        }
    }

    /// Moves, with events, and returns once the motor is there.
    pub fn move_and_wait(&self, position: i64) -> Result<(), &'static str> {
        if !self.start_move(position, false) {
            return Err("focuser");
        }
        let end = Instant::now() + MOVE_WAIT;
        while self.result("get_focuser_state").ok_or("focuser")?["state"] != "idle" {
            if Instant::now() >= end {
                return Err("focuser");
            }
            std::thread::sleep(POLL);
        }
        if self.position() == Some(position) {
            Ok(())
        } else {
            Err("focuser")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A fake daemon: busy for the first `busy` moves, then moving for two state polls; it ends up `short` steps short of the target.
    fn fake(name: &str, busy: usize, short: i64) -> (Client, Arc<Mutex<Vec<String>>>) {
        let path = std::env::temp_dir().join(format!("fs-optics-client-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        let s = seen.clone();
        std::thread::spawn(move || {
            let (mut busy, mut polls, mut at) = (busy, 0, 1000);
            for c in l.incoming().flatten() {
                let mut line = String::new();
                let _ = BufReader::new(&c).read_line(&mut line);
                let q: Value = serde_json::from_str(line.trim()).unwrap();
                s.lock().unwrap().push(format!("{} {}", q["method"].as_str().unwrap(), q["params"]));
                let reply = match q["method"].as_str().unwrap() {
                    "move_focuser" if busy > 0 => {
                        busy -= 1;
                        json!({"code": 203})
                    }
                    "move_focuser" => {
                        (at, polls) = (q["params"]["step"].as_i64().unwrap() - short, 2);
                        json!({"code": 0, "result": {"step": at}})
                    }
                    "get_focuser_state" => {
                        let state = if polls > 0 { "moving" } else { "idle" };
                        polls -= i32::from(polls > 0);
                        json!({"code": 0, "result": {"state": state}})
                    }
                    _ => json!({"code": 0, "result": at}),
                };
                writeln!(&c, "{reply}").unwrap();
            }
        });
        (Client(path), seen)
    }

    #[test]
    fn a_started_move_waits_out_a_busy_focuser_and_can_be_quiet() {
        let (c, seen) = fake("busy", 2, 0);
        assert!(c.start_move(1200, true));
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 3);
        assert_eq!(seen[2], r#"move_focuser {"quiet":true,"ret_step":true,"step":1200}"#);
    }

    #[test]
    fn a_waited_move_returns_when_the_focuser_is_there() {
        let (c, seen) = fake("wait", 0, 0);
        assert_eq!(c.move_and_wait(1200), Ok(()));
        assert_eq!(seen.lock().unwrap().iter().filter(|m| m.starts_with("get_focuser_state")).count(), 3);
        assert_eq!(c.position(), Some(1200));
    }

    #[test]
    fn the_light_pollution_setting_is_read_from_the_daemon() {
        let path = std::env::temp_dir().join(format!("fs-optics-client-lp-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let _ = BufReader::new(&c).read_line(&mut String::new());
                writeln!(&c, r#"{{"code":0,"result":{{"stack_lenhance":true}}}}"#).unwrap();
            }
        });
        assert_eq!(Client(path).lp(), Some(true));
        assert_eq!(Client(PathBuf::from("/nonexistent/optics.sock")).lp(), None);
    }

    #[test]
    fn a_move_that_ends_short_is_an_error_and_so_is_no_daemon() {
        let (c, _) = fake("short", 0, 5);
        assert!(c.move_and_wait(1200).is_err());
        let none = Client(PathBuf::from("/nonexistent/optics.sock"));
        assert!(none.move_and_wait(1200).is_err());
        assert!(!none.start_move(1200, false));
        assert_eq!(none.position(), None);
    }
}
