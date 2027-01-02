// SPDX-License-Identifier: GPL-3.0-or-later
//! The camera hand-over's events: while the flag file exists, one thread polls the stack, view and optics daemons (`poll_events` drains each
//! daemon's queue) and hands every event to every connected client as a stock-shaped event line. A daemon that is down is skipped
//! until it is back. Events with no client connected are drained and dropped. Event bodies are never logged.
use crate::backend::{call, event_line, CALL_TIMEOUT};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// Something that can be handed an event line: a connected client. `deliver` is false once the client is gone.
pub(crate) trait Listener: Send + Sync {
    fn deliver(&self, line: &str) -> bool;
}

/// The clients to tell. Holds them weakly, so a closed client is dropped from the list by the next event.
#[derive(Default)]
pub(crate) struct Hub {
    /// The imager that holds the app's settings; set by the server.
    pub(crate) stock: std::sync::OnceLock<std::net::SocketAddr>,
    clients: Mutex<Vec<Weak<dyn Listener>>>,
    /// A live view restart is under way (one at a time).
    restarting: AtomicBool,
    /// How many times a client has stopped the live view (a restart that began before the latest stop must not leave it running).
    stops: AtomicU64,
    /// How many dither watches have started: only the latest goes on.
    dither_runs: AtomicU64,
    /// The stop count the restart under way goes by: a later stop cancels it.
    restart_since: AtomicU64,
    /// What the restart under way starts: the latest view a client asked for.
    wanted: std::sync::Mutex<Value>,
    /// How many times a view has been asked for while one comes back: a start that began before the latest is not what the client wants.
    wishes: AtomicU64,
    /// The target name of the latest `iscope_start_view` a client sent: a stack that comes without a name takes it, as stock's does from its view.
    target_name: std::sync::Mutex<Option<String>>,
    /// The `target_ra_dec` of the view start that gave the name, as the app sent it.
    target_ra_dec: std::sync::Mutex<Value>,
    /// `freestar-optics`'s socket, where the wheel is moved. Not set in unit tests, whose fake stock has the wheel.
    pub(crate) optics: std::sync::OnceLock<PathBuf>,
    /// A continuous capture's initialize sequence is under way (one at a time).
    pub(crate) initializing: AtomicBool,
    /// The axis and the third frame of the last polar alignment, for the app's later re-check.
    pub(crate) polar: Mutex<Option<(crate::polar_math::Dir, crate::polar_math::Frame)>>,
    /// A polar alignment is under way; the app asked for its last reading.
    pub(crate) polar_running: AtomicBool,
    /// The stage a run last reported (a pause says it again).
    pub(crate) polar_stage: Mutex<(&'static str, u8)>,
    pub(crate) polar_finish: AtomicBool,
    /// The app's `start_solve` is running; the last one's result (`Some(None)`: it found nothing; `None`: none yet).
    pub(crate) solving: AtomicBool,
    pub(crate) solved: Mutex<Option<Option<Value>>>,
    /// A goto is under way; how many times one has been told to give up; held while one of its slews is sent.
    pub(crate) goto_running: AtomicBool,
    pub(crate) goto_cancels: AtomicU64,
    pub(crate) slew: Mutex<()>,
    /// A view plan runs; how many times one has been told to stop or been replaced.
    pub(crate) plan_running: AtomicBool,
    pub(crate) plan_cancels: AtomicU64,
    /// Non zero while the plan that runs is a mosaic: the cancel count of that plan, so only its own end clears it. The app's own stack start is the one the plan makes.
    pub(crate) mosaic_running: AtomicU64,
    /// The live view an app's autofocus took the camera from, and the count of stops then.
    after_focus: Mutex<Option<(u64, Value)>>,
    /// Held from asking a daemon for its events to sending the last of them.
    relaying: Mutex<()>,
    /// `Some` while a dark's `complete` event is being kept back (stock sends it once the wheel is open again).
    held: Mutex<Option<Vec<String>>>,
}

impl Hub {
    /// Adds a client, dropping the ones that are gone: with the hand-over off nothing is broadcast, and reconnecting clients must not pile up.
    pub(crate) fn add(&self, l: Weak<dyn Listener>) {
        let mut g = self.clients.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|w| w.strong_count() > 0);
        g.push(l);
    }

    /// Sends the line to every live client; the count of clients left. The delivery happens outside the lock, so a client that has stopped
    /// reading (a write can wait up to 30 s) holds up neither another client joining nor the next event for the others.
    pub(crate) fn broadcast(&self, line: &str) -> usize {
        let snapshot: Vec<Weak<dyn Listener>> = self.clients.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let dead: Vec<Weak<dyn Listener>> = snapshot.into_iter().filter(|w| !w.upgrade().is_some_and(|l| l.deliver(line))).collect();
        let mut g = self.clients.lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|w| w.strong_count() > 0 && !dead.iter().any(|d| d.ptr_eq(w)));
        g.len()
    }

    /// A dither watch for a stack that has started: it ends when a client stops the view (since `stops`) or a later stack starts a watch.
    pub(crate) fn dither_canceled(self: &Arc<Self>, stops: u64) -> impl Fn() -> bool + Send + 'static {
        let (hub, mine) = (self.clone(), self.dither_runs.fetch_add(1, Ordering::SeqCst) + 1);
        move || hub.stops() != stops || hub.dither_runs.load(Ordering::SeqCst) != mine
    }

    /// The view to start again when the autofocus that is about to take the camera ends.
    pub(crate) fn restore_after_focus(&self, params: Value) {
        *self.after_focus.lock().unwrap_or_else(|e| e.into_inner()) = Some((self.stops(), params));
    }

    /// That view, once; none if the view has been stopped since.
    pub(crate) fn take_after_focus(&self) -> Option<Value> {
        let (stops, params) = self.after_focus.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        (stops == self.stops()).then_some(params)
    }

    /// A request to stop the live view went to the view daemon (the app's, or the front's own before a stack).
    pub(crate) fn view_stopped(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
    }

    /// Keep the dark's `complete` back until `release`.
    pub(crate) fn hold_dark_complete(&self) {
        *self.held.lock().unwrap_or_else(|e| e.into_inner()) = Some(Vec::new());
    }

    /// Send what was kept back, and keep nothing back from now on.
    pub(crate) fn release(&self) {
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner()).take();
        for line in held.unwrap_or_default() {
            self.broadcast(&line);
        }
    }

    /// A daemon's event line on its way to the clients.
    pub(crate) fn send(&self, event: &Value, line: String) {
        if event["Event"] == "DarkLibrary" && event["state"] == "complete" {
            if let Some(held) = self.held.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                held.push(line);
                return;
            }
        }
        self.broadcast(&line);
    }

    /// How many times the live view has been stopped so far.
    /// A client asks for this view while one is coming back: that is what comes back.
    pub(crate) fn want(&self, params: Value) {
        *self.wanted.lock().unwrap_or_else(|e| e.into_inner()) = params;
        self.wishes.fetch_add(1, Ordering::SeqCst);
        self.want_view();
    }

    /// Notes the target of a view start; a view start without a name, or a move of the arm elsewhere, forgets it.
    /// The joystick (`scope_speed_move`) keeps it: it is used to reframe the same target.
    pub(crate) fn remember_target(&self, request: &Value) {
        match request["method"].as_str() {
            Some("iscope_start_view") => {
                let name = request["params"]["target_name"].as_str().filter(|n| !n.is_empty());
                self.set_target(name, &request["params"]["target_ra_dec"]);
            }
            Some("scope_park" | "scope_goto" | "scope_move_to_horizon") => self.set_target(None, &Value::Null),
            _ => {}
        }
    }

    pub(crate) fn set_target(&self, name: Option<&str>, ra_dec: &Value) {
        *self.target_name.lock().unwrap_or_else(|e| e.into_inner()) = name.map(str::to_owned);
        *self.target_ra_dec.lock().unwrap_or_else(|e| e.into_inner()) = name.map_or(Value::Null, |_| ra_dec.clone());
    }

    /// The `target_ra_dec` that came with the name (null when none did).
    pub(crate) fn target_ra_dec(&self) -> Value {
        self.target_ra_dec.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The name a stack without one is given.
    pub(crate) fn target_name(&self) -> Option<String> {
        self.target_name.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn wanted(&self) -> Value {
        self.wanted.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn restarting(&self) -> bool {
        self.restarting.load(Ordering::SeqCst)
    }

    /// The restart under way is wanted as of now: only a stop from here on cancels it.
    pub(crate) fn want_view(&self) {
        self.restart_since.store(self.stops(), Ordering::SeqCst);
    }

    pub(crate) fn restart_canceled(&self) -> bool {
        self.stops() != self.restart_since.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub(crate) fn restart_pending(&self) {
        self.restarting.store(true, Ordering::SeqCst);
        self.want_view();
    }

    pub(crate) fn stops(&self) -> u64 {
        self.stops.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.clients.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

/// True for the terminal event of the app's continuous capture (`Stack` `fail` or `complete` carrying `cont_capt_frame`).
fn ends_continuous_capture(event: &Value) -> bool {
    event.get("Event").and_then(Value::as_str) == Some("Stack")
        && matches!(event.get("state").and_then(Value::as_str), Some("fail" | "complete"))
        && event.get("cont_capt_frame").is_some()
}

/// True for the last event of an autofocus sweep.
fn ends_autofocus(event: &Value) -> bool {
    event["Event"] == "AutoFocus" && matches!(event["state"].as_str(), Some("complete" | "fail" | "cancel"))
}

/// How often, and how many times, the view's start is asked again: the stack daemon's camera stream closes a moment after its terminal
/// event, and until it has, the view daemon answers 207.
const RESTART_EVERY: Duration = Duration::from_millis(400);
const RESTART_TRIES: usize = 10;
/// Starting the view re-opens the camera, which can take longer than a normal call (release 424 on the unit: the start outlived the
/// 8 s call timeout, the view was running by the next try and the reply with its events was lost).
const RESTART_TIMEOUT: Duration = Duration::from_secs(40);

/// The star view as a restart asks for it.
pub(crate) fn star_view() -> Value {
    json!({"mode": "star", "selected_cam": "View"})
}

/// Starts the live view on a thread of its own (the pump keeps polling) and broadcasts the events its start reply carries: the view
/// daemon hands the new view's first events back in the reply, not in its queue. One restart at a time. Ends when the view started,
/// when it is found already running (203: someone else started it), after `RESTART_TRIES` refusals, or when a client stopped the view
/// since it began: a start that was in flight then is stopped again and its events are not sent.
pub(crate) fn restart_view(view: PathBuf, hub: Arc<Hub>, params: Value) {
    if hub.restarting.swap(true, Ordering::SeqCst) {
        return;
    }
    hub.want(params);
    let h = hub.clone();
    let work = move || {
        let canceled = || h.restart_canceled();
        let mut code = -1;
        for _ in 0..RESTART_TRIES {
            if canceled() {
                break;
            }
            let wish = h.wishes.load(Ordering::SeqCst);
            let reply = call(&view, "iscope_start_view", &h.wanted(), RESTART_TIMEOUT);
            code = reply.as_ref().ok().and_then(|r| r.get("code")?.as_i64()).unwrap_or(-1);
            if code == 0 {
                if canceled() {
                    let _ = call(&view, "iscope_stop_view", &json!({}), CALL_TIMEOUT);
                } else if h.wishes.load(Ordering::SeqCst) != wish {
                    // a client asked for another view while this one started (the start took seconds, and was answered 0 for the new one):
                    // this one is stopped and the latest is started (review R15)
                    let _ = call(&view, "iscope_stop_view", &json!({}), CALL_TIMEOUT);
                    continue;
                } else {
                    for line in reply.iter().filter_map(|r| r.get("events")?.as_array()).flatten().filter_map(event_line) {
                        h.broadcast(&line);
                    }
                }
                break;
            }
            if code == 203 {
                break;
            }
            std::thread::sleep(RESTART_EVERY);
            if canceled() {
                break;
            }
        }
        if code != 0 && code != 203 && !canceled() {
            crate::warn_once("view-restart", &format!("the live view did not start again after a capture or a focus (last code {code})"));
        }
        h.restarting.store(false, Ordering::SeqCst);
    };
    if let Err(e) = std::thread::Builder::new().name("front-view-restart".into()).spawn(work) {
        hub.restarting.store(false, Ordering::SeqCst);
        crate::warn_once("view-restart", &format!("no thread to start the live view again: {e}"));
    }
}

/// Drain one daemon's queue and broadcast it, returning what it held. One drain at a time, so that a caller who drains after a
/// job has ended knows the job's last event is out, even if the pump was the one that took it.
pub(crate) fn relay(socket: &Path, hub: &Hub) -> Vec<Value> {
    let _one = hub.relaying.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(reply) = call(socket, "poll_events", &json!({}), CALL_TIMEOUT) else { return vec![] };
    let mut events = reply.get("result").and_then(Value::as_array).cloned().unwrap_or_default();
    events.retain(|event| event_line(event).map(|line| hub.send(event, line)).is_some());
    // here and not in the pump: a job that has ended drains the queue itself
    if events.iter().any(|e| e["Event"] == "AutoFocus" && e["state"] == "complete") {
        record_focus(hub);
    }
    events
}

/// One pass: drain both daemons and broadcast what they had. Returns the number of events sent.
/// When the stack daemon reports the end of a continuous capture, the live view is started again, as stock does (its
/// `ContinuousExposure working` follows the terminal `Stack` event); the events in its reply are broadcast after the terminal one.
pub(crate) fn pump_once(stack: &Path, view: &Path, hub: &Arc<Hub>) -> usize {
    let mut sent = 0;
    for socket in [stack, view] {
        let events = relay(socket, hub);
        sent += events.len();
        if socket == stack && events.iter().any(ends_continuous_capture) {
            // as stock does: the run is over, so the next stack is an ordinary one
            // on a thread of its own: a stock that is slow to answer must not hold up the events
            if let Some(stock) = hub.stock.get().copied() {
                let off = move || {
                    if crate::initialize::stock_call(stock, "set_setting", json!({"stack": {"cont_capt": false}})).is_none() {
                        crate::warn_once("cont-capt-off", "continuous capture could not be turned off");
                    }
                };
                if std::thread::Builder::new().name("front-cont-off".into()).spawn(off).is_err() {
                    crate::warn_once("cont-capt-off", "continuous capture could not be turned off");
                }
            }
            restart_view(view.to_path_buf(), hub.clone(), star_view());
        }
        if socket == stack && events.iter().any(ends_autofocus) {
            // stock keeps its view through a focus; ours hands the camera to the stack daemon and takes it back here
            if let Some(params) = hub.take_after_focus() {
                restart_view(view.to_path_buf(), hub.clone(), params);
            }
        }
    }
    sent
}

/// An autofocus of ours found the focus: stock keeps it (`focal_pos`), which is where the next boot's homing returns to. On a thread of
/// its own: a slow stock must not hold up the events.
fn record_focus(hub: &Hub) {
    let (Some(stock), Some(optics)) = (hub.stock.get().copied(), hub.optics.get().cloned()) else { return };
    let tell = move || {
        let at = call(&optics, "get_focuser_position", &json!({}), CALL_TIMEOUT).ok().and_then(|r| r["result"].as_i64());
        if at.and_then(|p| crate::initialize::stock_call(stock, "set_setting", json!({"focal_pos": p}))).is_none() {
            crate::warn_once("focal-pos", "the focus position was not recorded; the next start returns to the one before");
        }
    };
    if std::thread::Builder::new().name("front-focal-pos".into()).spawn(tell).is_err() {
        crate::warn_once("focal-pos", "the focus position was not recorded; the next start returns to the one before");
    }
}

/// The pump thread's body: every `every`, if the hand-over flag exists, one pass. Never returns.
pub(crate) fn run(flag: PathBuf, stack: PathBuf, view: PathBuf, optics: PathBuf, hub: Arc<Hub>, every: Duration) {
    loop {
        std::thread::sleep(every);
        if flag.exists() {
            pump_once(&stack, &view, &hub);
            relay(&optics, &hub);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Instant;

    #[test]
    fn a_view_asked_for_while_one_starts_is_started_after_it() {
        // review R15: the client was answered 0 for the scenery view, the star view came up, and nothing looked at the wish again
        let sock = std::env::temp_dir().join(format!("fs-restart-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let log: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let l = log.clone();
        std::thread::spawn(move || {
            for c in listener.incoming().flatten() {
                let mut line = String::new();
                std::io::BufRead::read_line(&mut std::io::BufReader::new(&c), &mut line).unwrap();
                let q: Value = serde_json::from_str(&line).unwrap();
                let m = q["method"].as_str().unwrap();
                l.lock().unwrap().push(format!("{m} {}", q["params"]["mode"].as_str().unwrap_or("")));
                if m == "iscope_start_view" && l.lock().unwrap().len() == 1 {
                    std::thread::sleep(Duration::from_millis(500));
                }
                std::io::Write::write_all(&mut &c, b"{\"code\":0,\"result\":0,\"events\":[]}\n").unwrap();
            }
        });
        let hub = Arc::new(Hub::default());
        restart_view(sock.clone(), hub.clone(), star_view());
        std::thread::sleep(Duration::from_millis(150));
        hub.want(json!({"mode": "scenery"})); // what `start_view` does while the restart runs
        let t = Instant::now();
        while hub.restarting() {
            assert!(t.elapsed() < Duration::from_secs(10), "the restart never ended");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(*log.lock().unwrap(), ["iscope_start_view star", "iscope_stop_view ", "iscope_start_view scenery"]);
        let _ = std::fs::remove_file(&sock);
    }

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

    /// How the fake view daemon answers `iscope_start_view`: 207 (no events) `refusals` times, or `always` as the code every time (with
    /// no events), then it starts; each answer waits `delay` first.
    #[derive(Clone, Default)]
    struct ViewBehavior {
        refusals: usize,
        always: Option<i64>,
        delay: Duration,
    }

    /// A fake daemon on a Unix socket: answers `poll_events` with `events` once (then none) and records each other method it is asked.
    fn fake_daemon(path: &Path, events: Value, b: ViewBehavior) -> Arc<Mutex<Vec<String>>> {
        use std::io::{BufRead, BufReader, Write};
        let l = std::os::unix::net::UnixListener::bind(path).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (s2, mut once, mut refusals) = (seen.clone(), Some(events), b.refusals);
        std::thread::spawn(move || {
            for conn in l.incoming().flatten() {
                let mut line = String::new();
                let _ = BufReader::new(&conn).read_line(&mut line);
                let req: Value = serde_json::from_str(line.trim()).unwrap();
                let method = req["method"].as_str().unwrap().to_string();
                let is_start = method == "iscope_start_view";
                let result = if method == "poll_events" { once.take().unwrap_or(json!([])) } else { s2.lock().unwrap().push(method); json!(0) };
                if is_start {
                    std::thread::sleep(b.delay);
                    let code = if let Some(c) = b.always { c } else if refusals > 0 { refusals -= 1; 207 } else { 0 };
                    if code != 0 {
                        let _ = writeln!(&conn, "{}", json!({"id": 0, "code": code, "events": []}));
                        continue;
                    }
                }
                let events = if is_start { json!([{"Event": "ContinuousExposure", "state": "working", "route": ["View"]}]) } else { json!([]) };
                let _ = writeln!(&conn, "{}", json!({"id": 0, "result": result, "code": 0, "events": events}));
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

    const FAIL: &str = r#"{"Event": "Stack", "state": "fail", "cont_capt_frame": 5, "route": ["View"]}"#;

    #[test]
    fn the_optics_daemons_events_are_pumped_under_the_hand_over() {
        let dir = std::env::temp_dir().join(format!("front-ev-optics-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (flag, optics) = (dir.join("flag"), dir.join("optics.sock"));
        std::fs::write(&flag, "").unwrap();
        let _seen = fake_daemon(&optics, json!([{"Event": "WheelMove", "state": "complete", "position": 1}]), ViewBehavior::default());
        let (hub, client) = (Arc::new(Hub::default()), Arc::new(Collect(Mutex::new(Vec::new()))));
        let listener: Arc<dyn Listener> = client.clone();
        hub.add(Arc::downgrade(&listener));
        let (none, h) = (dir.join("none.sock"), hub.clone());
        std::thread::spawn(move || run(flag, none.clone(), none, optics, h, Duration::from_millis(10)));
        let end = Instant::now() + Duration::from_secs(5);
        while client.0.lock().unwrap().is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(client.0.lock().unwrap()[0].contains("WheelMove"));
    }

    #[test]
    fn a_completed_autofocus_is_recorded_as_stocks_focus_position() {
        use std::io::{BufRead, BufReader, Write};
        let dir = std::env::temp_dir().join(format!("front-ev-focal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (stack, optics) = (dir.join("stack.sock"), dir.join("optics.sock"));
        let _stack = fake_daemon(&stack, json!([{"Event": "AutoFocus", "state": "complete", "position": 1610}]), ViewBehavior::default());
        let l = std::os::unix::net::UnixListener::bind(&optics).unwrap();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let _ = BufReader::new(&c).read_line(&mut String::new());
                let _ = writeln!(&c, r#"{{"code":0,"result":1610}}"#);
            }
        });
        let stock = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let hub = Arc::new(Hub::default());
        hub.stock.set(stock.local_addr().unwrap()).unwrap();
        hub.optics.set(optics).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (c, _) = stock.accept().unwrap();
            let mut line = String::new();
            let _ = BufReader::new(&c).read_line(&mut line);
            let q: Value = serde_json::from_str(line.trim()).unwrap();
            let _ = write!(&c, "{}\r\n", json!({"id": q["id"], "code": 0, "result": 0}));
            let _ = tx.send(q);
        });
        // a job's own drain (not the pump) records it too: it usually gets there first
        relay(&stack, &hub);
        let q = rx.recv_timeout(Duration::from_secs(5)).expect("stock was not told");
        assert_eq!((&q["method"], &q["params"]), (&json!("set_setting"), &json!({"focal_pos": 1610})));
    }

    fn fail_event() -> Value {
        serde_json::from_str(FAIL).unwrap()
    }

    thread_local!(static STOCK_FOR_TESTS: std::cell::Cell<Option<std::net::SocketAddr>> = const { std::cell::Cell::new(None) });

    /// Pumps once with the stack daemon reporting `events`; `after` runs right after the pump returns (the restart is on its own thread);
    /// then waits for `expect_lines` lines to reach the client (or 6 s) and `settle` more. Returns the view daemon's asks and the lines.
    fn pump_collecting(events: Value, b: ViewBehavior, expect_lines: usize, settle: Duration, after: impl FnOnce(&Hub)) -> (Vec<String>, Vec<String>) {
        let dir = std::env::temp_dir().join(format!("front-ev-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (stack, view) = (dir.join("stack.sock"), dir.join("view.sock"));
        let _stack_seen = fake_daemon(&stack, events, ViewBehavior::default());
        let view_seen = fake_daemon(&view, json!([]), b);
        let (hub, client) = (Arc::new(Hub::default()), Arc::new(Collect(Mutex::new(Vec::new()))));
        let listener: Arc<dyn Listener> = client.clone();
        hub.add(Arc::downgrade(&listener));
        if let Some(a) = STOCK_FOR_TESTS.with(|a| a.get()) {
            hub.stock.set(a).unwrap();
        }
        pump_once(&stack, &view, &hub);
        after(&hub);
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(6) && client.0.lock().unwrap().len() < expect_lines {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(settle);
        let seen = view_seen.lock().unwrap().clone();
        let _ = std::fs::remove_dir_all(&dir);
        let lines = client.0.lock().unwrap().clone();
        (seen, lines)
    }

    fn pump_with_stack_events(events: Value) -> Vec<String> {
        // lines the clients get: the events themselves, plus one for each restart that works
        let n = events.as_array().map_or(0, |a| a.len());
        let restarts = events.as_array().map_or(0, |a| a.iter().filter(|e| ends_continuous_capture(e)).count());
        pump_collecting(events, ViewBehavior::default(), n + restarts.min(1), Duration::ZERO, |_| {}).0
    }

    #[test]
    fn the_restarted_views_events_reach_the_clients_after_the_terminal_stack_event() {
        let (_, lines) = pump_collecting(json!([fail_event()]), ViewBehavior::default(), 2, Duration::ZERO, |_| {});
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
    fn the_end_of_a_continuous_capture_turns_the_setting_off_as_stock_does() {
        // seen on the sky: stock had cont_capt off after its run; ours left it on, so the next stack was a continuous one again
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let stock = l.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let mut line = String::new();
                std::io::BufRead::read_line(&mut std::io::BufReader::new(&c), &mut line).unwrap();
                let q: Value = serde_json::from_str(&line).unwrap();
                let _ = std::io::Write::write_all(&mut &c, format!("{}\r\n", json!({"id": q["id"], "code": 0, "result": 0})).as_bytes());
                tx.send((q["method"].clone(), q["params"].clone())).unwrap();
            }
        });
        pump_collecting(json!([fail_event()]), ViewBehavior::default(), 2, Duration::ZERO, |_| {});
        assert!(rx.try_recv().is_err(), "a front that does not know stock's address sends nothing");
        STOCK_FOR_TESTS.with(|a| a.set(Some(stock)));
        pump_collecting(json!([fail_event()]), ViewBehavior::default(), 2, Duration::ZERO, |_| {});
        STOCK_FOR_TESTS.with(|a| a.set(None));
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), (json!("set_setting"), json!({"stack": {"cont_capt": false}})));
    }

    #[test]
    fn a_stock_that_does_not_answer_does_not_hold_up_the_events() {
        // review D84: the pump thread waited for stock's reply, and every event behind it with it
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        STOCK_FOR_TESTS.with(|a| a.set(Some(l.local_addr().unwrap())));
        let t = Instant::now();
        let mut pumped = Duration::ZERO;
        pump_collecting(json!([fail_event()]), ViewBehavior::default(), 2, Duration::ZERO, |_| pumped = t.elapsed());
        STOCK_FOR_TESTS.with(|a| a.set(None));
        assert!(pumped < Duration::from_secs(2), "the pump took {pumped:?}");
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
        let b = ViewBehavior { refusals: 2, ..Default::default() };
        let (asked, lines) = pump_collecting(json!([fail_event()]), b, 2, Duration::ZERO, |_| {});
        assert_eq!(asked, vec!["iscope_start_view"; 3], "two refused asks, then the one that started it");
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].contains("ContinuousExposure"), "{lines:?}");
    }

    #[test]
    fn a_view_that_is_already_running_ends_the_restart_at_once() {
        let b = ViewBehavior { always: Some(203), ..Default::default() };
        let (asked, lines) = pump_collecting(json!([fail_event()]), b, 99, Duration::from_millis(1500), |_| {});
        assert_eq!(asked, vec!["iscope_start_view"], "203 is not retried");
        assert_eq!(lines.len(), 1, "only the Stack event: {lines:?}");
    }

    #[test]
    fn two_terminal_events_in_one_pass_start_the_view_once() {
        let b = ViewBehavior { delay: Duration::from_millis(300), ..Default::default() };
        let (asked, _) = pump_collecting(json!([fail_event(), fail_event()]), b, 3, Duration::from_millis(1000), |_| {});
        assert_eq!(asked, vec!["iscope_start_view"], "{asked:?}");
    }

    #[test]
    fn a_stop_of_the_view_while_the_restart_is_in_flight_stops_it_again_and_tells_no_one() {
        let b = ViewBehavior { delay: Duration::from_millis(400), ..Default::default() };
        let (asked, lines) = pump_collecting(json!([fail_event()]), b, 99, Duration::from_millis(1500), |hub| hub.view_stopped());
        assert_eq!(asked, vec!["iscope_start_view", "iscope_stop_view"], "{asked:?}");
        assert_eq!(lines.len(), 1, "only the Stack event: {lines:?}");
    }
}
