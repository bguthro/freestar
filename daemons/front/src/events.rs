// SPDX-License-Identifier: GPL-3.0-or-later
//! The camera hand-over's events: while the flag file exists, one thread polls the stack and view daemons (`poll_events` drains each
//! daemon's queue) and hands every event to every connected client as a stock-shaped event line. A daemon that is down is skipped
//! until it is back. Events with no client connected are drained and dropped. Event bodies are never logged.
use crate::backend::{call, event_line, CALL_TIMEOUT};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// Something that can be handed an event line: a connected client. `deliver` is false once the client is gone.
pub(crate) trait Listener: Send + Sync {
    fn deliver(&self, line: &str) -> bool;
}

/// The clients to tell. Holds them weakly, so a closed client is dropped from the list by the next event.
#[derive(Default)]
pub(crate) struct Hub(Mutex<Vec<Weak<dyn Listener>>>);

impl Hub {
    /// Adds a client, dropping the ones that are gone: with the hand-over off nothing is broadcast, and reconnecting clients must not pile up.
    pub(crate) fn add(&self, l: Weak<dyn Listener>) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|w| w.strong_count() > 0);
        g.push(l);
    }

    /// Sends the line to every live client; the count of clients left. The delivery happens outside the lock, so a client that has stopped
    /// reading (a write can wait up to 30 s) holds up neither another client joining nor the next event for the others.
    pub(crate) fn broadcast(&self, line: &str) -> usize {
        let snapshot: Vec<Weak<dyn Listener>> = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let dead: Vec<Weak<dyn Listener>> = snapshot.into_iter().filter(|w| !w.upgrade().is_some_and(|l| l.deliver(line))).collect();
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|w| w.strong_count() > 0 && !dead.iter().any(|d| d.ptr_eq(w)));
        g.len()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

/// True for the terminal event of the app's continuous capture (`Stack` `fail` or `complete` carrying `cont_capt_frame`).
fn ends_continuous_capture(event: &Value) -> bool {
    event.get("Event").and_then(Value::as_str) == Some("Stack")
        && matches!(event.get("state").and_then(Value::as_str), Some("fail" | "complete"))
        && event.get("cont_capt_frame").is_some()
}

/// How often, and how many times, the view's start is asked again: the stack daemon's camera stream closes a moment after its terminal
/// event, and until it has, the view daemon answers 207.
const RESTART_EVERY: Duration = Duration::from_millis(400);
const RESTART_TRIES: usize = 10;
/// Starting the view re-opens the camera, which can take longer than a normal call (release 424 on the unit: the start outlived the
/// 8 s call timeout, the view was running by the next try and the reply with its events was lost).
const RESTART_TIMEOUT: Duration = Duration::from_secs(40);

/// Starts the live view on a thread of its own (the pump keeps polling) and broadcasts the events its start reply carries: the view
/// daemon hands the new view's first events back in the reply, not in its queue.
fn restart_view(view: PathBuf, hub: Arc<Hub>) {
    let work = move || {
        let mut code = -1;
        for _ in 0..RESTART_TRIES {
            let reply = call(&view, "iscope_start_view", &json!({"mode": "star", "selected_cam": "View"}), RESTART_TIMEOUT);
            code = reply.as_ref().ok().and_then(|r| r.get("code")?.as_i64()).unwrap_or(-1);
            if code == 0 {
                for line in reply.iter().filter_map(|r| r.get("events")?.as_array()).flatten().filter_map(event_line) {
                    hub.broadcast(&line);
                }
                return;
            }
            std::thread::sleep(RESTART_EVERY);
        }
        crate::warn_once("view-restart", &format!("the live view did not start again after a continuous capture (last code {code})"));
    };
    if let Err(e) = std::thread::Builder::new().name("front-view-restart".into()).spawn(work) {
        crate::warn_once("view-restart", &format!("no thread to start the live view again: {e}"));
    }
}

/// One pass: drain both daemons and broadcast what they had. Returns the number of events sent.
/// When the stack daemon reports the end of a continuous capture, the live view is started again, as stock does (its
/// `ContinuousExposure working` follows the terminal `Stack` event); the events in its reply are broadcast after the terminal one.
pub(crate) fn pump_once(stack: &Path, view: &Path, hub: &Arc<Hub>) -> usize {
    let mut sent = 0;
    for socket in [stack, view] {
        let Ok(reply) = call(socket, "poll_events", &json!({}), CALL_TIMEOUT) else { continue };
        let Some(events) = reply.get("result").and_then(Value::as_array) else { continue };
        for event in events {
            let Some(line) = event_line(event) else { continue };
            hub.broadcast(&line);
            sent += 1;
            if socket == stack && ends_continuous_capture(event) {
                restart_view(view.to_path_buf(), hub.clone());
            }
        }
    }
    sent
}

/// The pump thread's body: every `every`, if the hand-over flag exists, one pass. Never returns.
pub(crate) fn run(flag: PathBuf, stack: PathBuf, view: PathBuf, hub: Arc<Hub>, every: Duration) {
    loop {
        std::thread::sleep(every);
        if flag.exists() {
            pump_once(&stack, &view, &hub);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Instant;

    struct Blocker(Arc<AtomicBool>);
    impl Listener for Blocker {
        fn deliver(&self, _: &str) -> bool {
            while !self.0.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            true
        }
    }

    struct Counter(AtomicUsize);
    impl Listener for Counter {
        fn deliver(&self, _: &str) -> bool {
            self.0.fetch_add(1, Ordering::SeqCst);
            true
        }
    }

    #[test]
    fn a_stalled_client_does_not_hold_up_a_new_one_joining() {
        let hub = Arc::new(Hub::default());
        let release = Arc::new(AtomicBool::new(false));
        let stalled: Arc<dyn Listener> = Arc::new(Blocker(release.clone()));
        hub.add(Arc::downgrade(&stalled));
        let h = hub.clone();
        let t = std::thread::spawn(move || h.broadcast("x"));
        std::thread::sleep(Duration::from_millis(100));
        let fresh: Arc<dyn Listener> = Arc::new(Counter(AtomicUsize::new(0)));
        let t0 = Instant::now();
        hub.add(Arc::downgrade(&fresh));
        assert!(t0.elapsed() < Duration::from_millis(500), "add waited for the stalled client: {:?}", t0.elapsed());
        release.store(true, Ordering::SeqCst);
        assert_eq!(t.join().unwrap(), 2);
    }

    #[test]
    fn gone_clients_are_dropped_when_another_joins_even_with_no_event() {
        let hub = Hub::default();
        for _ in 0..5 {
            let l: Arc<dyn Listener> = Arc::new(Counter(AtomicUsize::new(0)));
            hub.add(Arc::downgrade(&l));
        }
        let keep: Arc<dyn Listener> = Arc::new(Counter(AtomicUsize::new(0)));
        hub.add(Arc::downgrade(&keep));
        assert_eq!(hub.len(), 1);
    }

    /// A fake daemon on a Unix socket: answers `poll_events` with `events` once (then none) and records each other method it is asked.
    fn fake_daemon(path: &Path, events: Value) -> Arc<Mutex<Vec<String>>> {
        fake_daemon_refusing(path, events, 0)
    }

    /// As `fake_daemon`, but `iscope_start_view` answers 207 (no events) that many times before it starts.
    fn fake_daemon_refusing(path: &Path, events: Value, refusals: usize) -> Arc<Mutex<Vec<String>>> {
        use std::io::{BufRead, BufReader, Write};
        let l = std::os::unix::net::UnixListener::bind(path).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (s2, mut once, mut refusals) = (seen.clone(), Some(events), refusals);
        std::thread::spawn(move || {
            for conn in l.incoming().flatten() {
                let mut line = String::new();
                let _ = BufReader::new(&conn).read_line(&mut line);
                let req: Value = serde_json::from_str(line.trim()).unwrap();
                let method = req["method"].as_str().unwrap().to_string();
                let method_is_start = method == "iscope_start_view";
                let result = if method == "poll_events" { once.take().unwrap_or(json!([])) } else { s2.lock().unwrap().push(method); json!(0) };
                if method_is_start && refusals > 0 {
                    refusals -= 1;
                    let _ = writeln!(&conn, "{}", json!({"id": 0, "code": 207, "events": []}));
                    continue;
                }
                let _ = writeln!(&conn, "{}", json!({"id": 0, "result": result, "code": 0, "events": if method_is_start { json!([{"Event": "ContinuousExposure", "state": "working", "route": ["View"]}]) } else { json!([]) }}));
            }
        });
        seen
    }

    struct Collect(Mutex<Vec<String>>);
    impl Listener for Collect {
        fn deliver(&self, line: &str) -> bool {
            self.0.lock().unwrap().push(line.to_string());
            true
        }
    }

    fn pump_with_stack_events(events: Value) -> Vec<String> {
        // lines the clients get: the events themselves, plus one for each restart that works
        let n = events.as_array().map_or(0, |a| a.len());
        let restarts = events.as_array().map_or(0, |a| a.iter().filter(|e| ends_continuous_capture(e)).count());
        pump_collecting(events, 0, n + restarts).0
    }

    /// The view daemon's methods asked of it, and the lines the clients were given.
    fn pump_collecting(events: Value, refusals: usize, expect_lines: usize) -> (Vec<String>, Vec<String>) {
        let dir = std::env::temp_dir().join(format!("front-ev-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (stack, view) = (dir.join("stack.sock"), dir.join("view.sock"));
        let _stack_seen = fake_daemon(&stack, events);
        let view_seen = fake_daemon_refusing(&view, json!([]), refusals);
        let (hub, client) = (Arc::new(Hub::default()), Arc::new(Collect(Mutex::new(Vec::new()))));
        let listener: Arc<dyn Listener> = client.clone();
        hub.add(Arc::downgrade(&listener));
        pump_once(&stack, &view, &hub);
        // the restart runs on its own thread: wait for the view to have been asked and the clients told, or give up
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(6) && client.0.lock().unwrap().len() < expect_lines {
            std::thread::sleep(Duration::from_millis(50));
        }
        let seen = view_seen.lock().unwrap().clone();
        let _ = std::fs::remove_dir_all(&dir);
        let lines = client.0.lock().unwrap().clone();
        (seen, lines)
    }

    #[test]
    fn the_restarted_views_events_reach_the_clients_after_the_terminal_stack_event() {
        let (_, lines) = pump_collecting(json!([{"Event": "Stack", "state": "fail", "cont_capt_frame": 5, "route": ["View"]}]), 0, 2);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].contains("\"Stack\"") && lines[1].contains("ContinuousExposure"), "{lines:?}");
    }

    #[test]
    fn the_end_of_a_continuous_capture_starts_the_live_view_again() {
        for state in ["fail", "complete"] {
            let seen = pump_with_stack_events(json!([{"Event": "Stack", "state": state, "cont_capt_frame": 5, "route": ["View"]}]));
            assert_eq!(seen, vec!["iscope_start_view"], "state {state}");
        }
    }

    #[test]
    fn other_stack_events_do_not_start_the_view() {
        let seen = pump_with_stack_events(json!([
            {"Event": "Stack", "state": "frame_complete", "cont_capt_frame": 2},
            {"Event": "Stack", "state": "working", "cont_capt_frame": 3},
            {"Event": "Stack", "state": "fail", "error": "x", "code": 263},
            {"Event": "Exposure", "state": "fail", "cont_capt_frame": 5}
        ]));
        assert!(seen.is_empty(), "{seen:?}");
    }

    #[test]
    fn the_view_restart_is_retried_while_the_camera_is_still_closing() {
        let (asked, lines) = pump_collecting(json!([{"Event": "Stack", "state": "fail", "cont_capt_frame": 5, "route": ["View"]}]), 2, 2);
        assert_eq!(asked, vec!["iscope_start_view"; 3], "two refused asks, then the one that started it");
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].contains("ContinuousExposure"), "{lines:?}");
    }
}
