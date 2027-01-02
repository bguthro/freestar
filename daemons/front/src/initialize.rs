// SPDX-License-Identifier: GPL-3.0-or-later
//! What stock does before the frames of a stack, and when one is stopped (design `2026-12-15-stack-initialize-design.md`). The wheel is
//! stock's and the camera jobs are the stack daemon's, and only the front reaches both, so it runs the sequence.
use crate::backend::{call, event_line, reply_parts, CALL_TIMEOUT};
use crate::events::{relay, restart_view, star_view, Hub};
use freestar_events::goto as ev;
use freestar_events::stack as stack_ev;
use freestar_events::view as view_ev;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The exposure a stack takes when the request names none (stackd's default, stock's).
const DEFAULT_EXPOSURE_MS: u64 = 10_000;
/// Frames in a dark (stock's own masters: `STACKCNT` 5).
const DARK_FRAMES: u32 = 5;
/// How long the wheel may take to reach a position, and a dark or focus run to finish.
const WHEEL_LIMIT: Duration = Duration::from_secs(15);
const JOB_LIMIT: Duration = Duration::from_secs(300);
const STEP: Duration = Duration::from_millis(200);
const START_TIMEOUT: Duration = Duration::from_secs(40);
/// Our request ids on the connection to stock; replies are picked by id, events are skipped.
const STOCK_ID: u64 = 9_000_001;

/// How long a camera job may run before it is cut off: five minutes, or for a dark the time its frames need and some to spare (a run of
/// 60 s frames cannot finish in five minutes, review R13).
fn job_limit(method: &str, exposure_ms: u64) -> Duration {
    if method == "start_create_dark" {
        let frames = Duration::from_millis(exposure_ms.saturating_mul(u64::from(DARK_FRAMES)));
        return JOB_LIMIT.max(frames.mul_f64(1.5) + Duration::from_secs(60));
    }
    JOB_LIMIT
}

/// One request to stock on a connection of its own. The result of a code 0 reply.
pub(crate) fn stock_call(stock: SocketAddr, method: &str, params: Value) -> Option<Value> {
    let mut s = TcpStream::connect_timeout(&stock, CALL_TIMEOUT).ok()?;
    s.set_read_timeout(Some(CALL_TIMEOUT)).ok()?;
    s.set_write_timeout(Some(CALL_TIMEOUT)).ok()?;
    let line = format!("{}\r\n", json!({"id": STOCK_ID, "method": method, "params": params}));
    s.write_all(line.as_bytes()).ok()?;
    let end = Instant::now() + CALL_TIMEOUT;
    let mut r = BufReader::new(s.take(1 << 20));
    let mut line = String::new();
    while Instant::now() < end {
        line.clear();
        if r.read_line(&mut line).ok()? == 0 {
            break;
        }
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
        if v["id"] == STOCK_ID {
            return (v["code"] == 0).then(|| v["result"].clone());
        }
    }
    None
}

/// Where the wheel belongs when it is not closed: the light-pollution filter while the app has it on (`stack_lenhance`, which
/// `freestar-optics` keeps), else the open position.
fn open_position(hub: &Hub, stock: SocketAddr) -> u64 {
    let lp = wheel_call(hub, stock, "get_setting", json!({})).is_some_and(|v| v["stack_lenhance"] == true);
    if lp { 2 } else { 1 }
}

/// One wheel method of `freestar-optics`, whose events go on to the clients. With no socket set (unit tests) the stock imager is asked.
fn wheel_call(hub: &Hub, stock: SocketAddr, method: &str, params: Value) -> Option<Value> {
    let Some(optics) = hub.optics.get() else { return stock_call(stock, method, params) };
    let reply = call(optics, method, &params, CALL_TIMEOUT).ok().filter(|r| r["code"] == 0)?;
    for event in reply.get("events").and_then(Value::as_array).into_iter().flatten() {
        if let Some(line) = event_line(event) {
            hub.send(event, line);
        }
    }
    Some(reply["result"].clone())
}

/// Switch the light-pollution filter, as the app's setting does.
pub(crate) fn set_lp(hub: &Hub, stock: SocketAddr, on: bool) {
    wheel_call(hub, stock, "set_setting", json!({"stack_lenhance": on}));
}

/// Move the filter wheel (0 closed, 1 open, 2 light-pollution filter) and wait until it says it is there.
pub(crate) fn wheel(hub: &Hub, stock: SocketAddr, position: u64) -> bool {
    let end = Instant::now() + WHEEL_LIMIT;
    // refused while the wheel is still on another move: ask again
    while wheel_call(hub, stock, "set_wheel_position", json!([position])).is_none() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(STEP);
    }
    loop {
        if wheel_call(hub, stock, "get_wheel_position", json!({})).and_then(|v| v.as_u64()) == Some(position) {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(STEP);
    }
}

struct Sequence {
    stack: PathBuf,
    stock: SocketAddr,
    hub: Arc<Hub>,
    stops: u64,
    params: Value,
    /// A plan's stop count when the sequence began: a plan told to stop since then cancels it too.
    plan_cancels: Option<u64>,
    /// The app's dither during a stack, if the front can do it (`dither.rs`).
    dither: Option<crate::dither::Dither>,
}

impl Sequence {
    /// The stack has started: the dither, if the app has it on, watches it.
    fn dither(&self) {
        if let Some(d) = self.dither {
            d.watch(self.stack.clone(), self.stock, self.hub.dither_canceled(self.stops));
            if d.wobble_period > 0.0 {
                crate::wobble::watch(d.wobble_period, d.mount, self.stack.clone(), self.hub.dither_canceled(self.stops));
            }
        }
    }

    /// A client stopped the view or the stack since the capture was asked for.
    fn canceled(&self) -> bool {
        self.hub.stops() != self.stops || self.plan_cancels.is_some_and(|c| self.hub.plan_cancels.load(Ordering::SeqCst) != c)
    }

    fn event(&self, event: Value) {
        if let Some(line) = event_line(&event) {
            self.hub.broadcast(&line);
        }
    }

    /// A stack daemon method, with the events of its reply sent on. False unless it answered code 0.
    fn stack(&self, method: &str, params: Value) -> bool {
        let Ok(reply) = call(&self.stack, method, &params, START_TIMEOUT) else { return false };
        for e in reply.get("events").and_then(Value::as_array).into_iter().flatten() {
            self.event(e.clone());
        }
        reply["code"] == 0
    }

    /// Start a camera job and wait for it to end (its own events reach the clients through the pump). `stop` cancels it.
    fn job(&self, method: &str, params: Value, stop: &str) {
        let limit = job_limit(method, params["exposure_ms"].as_u64().unwrap_or(0));
        if !self.stack(method, params) {
            crate::warn_once("initialize-job", &format!("{method} did not start; the capture goes on without it"));
            return;
        }
        let end = Instant::now() + limit;
        loop {
            if self.canceled() || Instant::now() >= end {
                let _ = call(&self.stack, stop, &json!({}), CALL_TIMEOUT);
                return;
            }
            match call(&self.stack, "get_job_state", &json!({}), CALL_TIMEOUT) {
                Ok(r) if r["result"]["working"] == true => std::thread::sleep(STEP),
                _ => break,
            }
        }
        // the job's last event goes out before whatever follows it
        relay(&self.stack, &self.hub);
    }

    fn fail(&self, reason: &str) {
        crate::warn_once("initialize", reason);
        self.event(stack_ev::stack_fail_refused("fail to operate", 207));
    }

    /// Stock's two cases: no master, a dark with the wheel closed and no Initialise; a master, an Initialise that moves the
    /// wheel and focuses. The wheel is left open on every way out.
    fn run(&self, dark_needed: bool, continuous: bool) {
        // What stock sends as a stack begins; the app takes the recording as running from these (without them its stop stays
        // dimmed). The `View` needs every member: one without `mode` or `cam_id` threw the app out of the view (release 446).
        self.event(view_ev::continuous_exposure("cancel", 0, 0.0));
        // asked before the wheel moves: stock reports the filter from where the wheel is, so once it is closed it says the filter is off
        let open_at = open_position(&self.hub, self.stock);
        // with the target of the view it follows: the app takes its title from this event ("Unknown Target" without one)
        let name = &self.params["target_name"];
        if name.as_str().is_some_and(|n| !n.is_empty()) {
            // the coordinates are the view's only when the stack is of the same target
            let ra_dec = if self.hub.target_name().as_deref() == name.as_str() { self.hub.target_ra_dec() } else { Value::Null };
            let mut view = view_ev::star_target("star", &ra_dec, name, open_at == 2, false);
            if let Some(v) = view.as_object_mut().filter(|_| ra_dec.is_null()) {
                v.shift_remove("target_ra_dec");
            }
            self.event(view);
        } else {
            self.event(view_ev::star("working", 0, "star", 80, open_at == 2));
        }
        // the record button's stack with a master goes straight on, as stock does once it has initialized
        if !continuous && !dark_needed {
            if self.canceled() {
                return;
            }
            if !self.stack("iscope_start_stack", self.params.clone()) {
                self.fail("the stack did not start");
            } else {
                self.dither();
            }
            return;
        }
        if !dark_needed {
            self.event(ev::initialise("working", Some(0)));
        }
        if dark_needed {
            // stock announces the dark before it closes the wheel, and the app shows its progress from that
            self.event(stack_ev::dark_library_progress(0, 0.0));
        }
        let closed = wheel(&self.hub, self.stock, 0);
        if closed && dark_needed && !self.canceled() {
            let exposure = self.params["exposure_ms"].as_u64().unwrap_or(DEFAULT_EXPOSURE_MS);
            self.hub.hold_dark_complete();
            self.job("start_create_dark", json!({"exposure_ms": exposure, "count": DARK_FRAMES}), "stop_create_dark");
        }
        let open = wheel(&self.hub, self.stock, open_at);
        self.hub.release();
        if self.canceled() {
            return;
        }
        if !closed || !open {
            return self.fail("the filter wheel did not move; the capture is not started");
        }
        if !dark_needed {
            self.job("start_auto_focuse", json!({"route": ["View", "Initialise"]}), "stop_auto_focuse");
            if self.canceled() {
                return;
            }
            self.event(ev::initialise("complete", None));
        }
        if !self.stack("iscope_start_stack", self.params.clone()) {
            self.fail("the stack did not start after the initialize steps");
        } else {
            self.dither();
        }
    }
}

/// One star auto-focus, run and waited for, as a plan's `plan_target_af` asks before an item's stack. The same job and events as the opening
/// steps of a stack; a failed or stopped focus leaves the stack to go on. A plan that is told to stop ends the job.
pub(crate) fn auto_focus(stack: &Path, stock: SocketAddr, hub: &Arc<Hub>) {
    let sequence = Sequence { stack: stack.to_path_buf(), stock, hub: hub.clone(), stops: hub.stops(), params: Value::Null, plan_cancels: Some(hub.plan_cancels.load(Ordering::SeqCst)), dither: None };
    sequence.job("start_auto_focuse", json!({"route": ["View", "Initialise"]}), "stop_auto_focuse");
}

/// For a stack start: answer at once, as stock does, and run the steps and the stack on a thread of their own.
/// `None` leaves the request to the ordinary path (the stack daemon cannot say).
pub(crate) fn begin(request: &Value, stack: &Path, prelude: &[(PathBuf, Value)], stock: SocketAddr, hub: &Arc<Hub>, dither: Option<crate::dither::Dither>) -> Option<Vec<String>> {
    let stops = hub.stops(); // before any call below, so a stop that comes during them is seen (review R06)
    let mut params = request.get("params").cloned().unwrap_or(Value::Null);
    if params["target_name"].as_str().is_none_or(str::is_empty) {
        if let (Some(name), Some(p)) = (hub.target_name(), params.as_object_mut()) {
            p.insert("target_name".into(), name.into());
        }
    }
    let asked = call(stack, "prepare_stack", &params, CALL_TIMEOUT).ok()?;
    // every stack starts with stock's steps; a daemon that cannot say keeps the ordinary path
    // a resumed stack (`restart` false) goes straight on; a continuous capture always has its steps
    if params["restart"] == false && asked["result"]["continuous"] != true {
        return None;
    }
    // the app names no exposure: the daemon reads its setting, and the dark must be of the same one
    if let (None, Some(ms), Some(p)) = (params["exposure_ms"].as_u64(), asked["result"]["exposure_ms"].as_u64(), params.as_object_mut()) {
        p.insert("exposure_ms".into(), ms.into());
    }
    let has_dark = asked["result"]["dark"].as_bool()?;
    let continuous = asked["result"]["continuous"] == true;
    let dark_needed = !has_dark && params["use_dark"] != false;
    if hub.initializing.swap(true, Ordering::SeqCst) {
        let busy = json!({"code": 259, "error": "stack is already running"});
        return Some(vec![reply_parts(request, &Ok(busy)).0]);
    }
    // stock ends the live view before it starts (silently here, as for any stack)
    for (socket, q) in prelude {
        let _ = call(socket, q["method"].as_str().unwrap_or(""), &q["params"], CALL_TIMEOUT);
    }
    let sequence = Sequence { stack: stack.to_path_buf(), stock, hub: hub.clone(), stops, params, plan_cancels: None, dither };
    let work = move || {
        sequence.run(dark_needed, continuous);
        sequence.hub.initializing.store(false, Ordering::SeqCst);
    };
    if std::thread::Builder::new().name("front-initialize".into()).spawn(work).is_err() {
        hub.initializing.store(false, Ordering::SeqCst);
        return None;
    }
    Some(vec![reply_parts(request, &Ok(json!({"code": 0, "result": 0}))).0])
}

/// `start_create_hpc`: stock closes the filter wheel itself for the darks and then puts it back. `None` leaves the request to the stack
/// daemon, which refuses it (it is busy) or cannot be asked.
pub(crate) fn hot_pixels(request: &Value, stack: &Path, prelude: &[(PathBuf, Value)], stock: SocketAddr, hub: &Arc<Hub>) -> Option<Vec<String>> {
    let stops = hub.stops();
    if call(stack, "get_job_state", &json!({}), CALL_TIMEOUT).ok()?["result"]["working"] != false || hub.initializing.swap(true, Ordering::SeqCst) {
        return None;
    }
    for (socket, q) in prelude {
        let _ = call(socket, q["method"].as_str().unwrap_or(""), &q["params"], CALL_TIMEOUT);
    }
    let sequence = Sequence { stack: stack.to_path_buf(), stock, hub: hub.clone(), stops, params: Value::Null, plan_cancels: None, dither: None };
    let work = move || {
        let was = wheel_call(&sequence.hub, stock, "get_wheel_position", json!({})).and_then(|v| v.as_u64()).unwrap_or_else(|| open_position(&sequence.hub, stock));
        let closed = wheel(&sequence.hub, stock, 0);
        if closed && !sequence.canceled() {
            sequence.job("start_create_hpc", json!({}), "stop_create_hpc");
        }
        let back = wheel(&sequence.hub, stock, was);
        if !closed || !back {
            crate::warn_once("hot-pixels", "the filter wheel did not move for the hot-pixel run");
        }
        if !closed {
            sequence.event(stack_ev::create_hpc("fail", 0, None, Some((207, "fail to operate"))));
        }
        sequence.hub.initializing.store(false, Ordering::SeqCst);
    };
    if std::thread::Builder::new().name("front-hot-pixels".into()).spawn(work).is_err() {
        hub.initializing.store(false, Ordering::SeqCst);
        return None;
    }
    Some(vec![reply_parts(request, &Ok(json!({"code": 0, "result": 0}))).0])
}

/// The app's `iscope_stop_view` ends the stack too (it is routed to the view daemon only, and the stack daemon ran on).
/// With `stage` `Stack` the view goes on, as stock's does: it is answered here and started again. `None` leaves the request
/// to the ordinary path, which stops the view.
pub(crate) fn stop(request: &Value, stack: &Path, view: &Path, hub: &Arc<Hub>) -> Option<Vec<String>> {
    let stage = request["params"]["stage"].as_str();
    if stage.is_some_and(|s| s != "Stack") {
        return None;
    }
    // silent: the events come through the pump, and a stack that is not running has none
    let _ = call(stack, "iscope_stop_stack", &json!({}), START_TIMEOUT);
    if stage.is_none() && hub.restarting() {
        // the view daemon is busy starting; the restart sees this stop and takes the view down again
        let mut lines = vec![reply_parts(request, &Ok(json!({"code": 0, "result": 0}))).0];
        lines.extend([
            view_ev::continuous_exposure("cancel", 0, 0.0),
            view_ev::star("cancel", 0, "none", 80, false),
        ].iter().filter_map(event_line));
        return Some(lines);
    }
    stage?;
    restart_view(view.to_path_buf(), hub.clone(), star_view());
    hub.want_view(); // one already under way goes on
    Some(vec![reply_parts(request, &Ok(json!({"code": 0, "result": 0}))).0])
}

/// A start of the live view while a stack runs ends the stack and goes back to the view, as stock does. The stack daemon lets
/// the camera go only when the exposure in flight returns, so the app is answered at once and the view is started when it can be.
pub(crate) fn start_view(request: &Value, stack: &Path, view: &Path, stock: SocketAddr, hub: &Arc<Hub>) -> Option<Vec<String>> {
    let answer = || Some(vec![reply_parts(request, &Ok(json!({"code": 0, "result": 0}))).0]);
    let params = request.get("params").filter(|p| p.is_object()).cloned().unwrap_or_else(star_view);
    // a scenery view looks through the open wheel with the mount still, as stock sets it up; neither failing stops the view
    let prepare = || {
        if params["mode"] == "scenery" {
            stock_call(stock, "scope_set_track_state", json!(false));
            wheel(hub, stock, 1);
        }
    };
    if hub.restarting() {
        prepare();
        hub.want(params.clone());
        return answer();
    }
    if !crate::goto::maybe_stacking(stack) {
        prepare();
        return None;
    }
    hub.view_stopped(); // the opening steps of a stack, if still running, give up
    let _ = call(stack, "iscope_stop_stack", &json!({}), START_TIMEOUT);
    prepare();
    restart_view(view.to_path_buf(), hub.clone(), params.clone());
    answer()
}

/// The live view an autofocus is about to take the camera from, as a start would ask for it again.
pub(crate) fn live_view(view: &Path) -> Option<Value> {
    let reply = call(view, "get_view_state", &json!({}), CALL_TIMEOUT).ok()?;
    let v = &reply["result"]["View"];
    (v["state"] == "working" && v["mode"] != "scenery").then(|| json!({"mode": v["mode"], "selected_cam": "View"}))
}

/// The stack daemon focuses on stars and cannot have the camera while a scenery view holds it: then the view daemon, which
/// has the pictures, takes the app's focus requests.
pub(crate) fn for_scenery(method: &str, view: &Path) -> bool {
    matches!(method, "start_auto_focuse" | "stop_auto_focuse")
        && call(view, "get_view_state", &json!({}), CALL_TIMEOUT).is_ok_and(|r| {
            let v = &r["result"]["View"];
            v["mode"] == "scenery" && v["state"] == "working"
        })
}

/// Stock refuses a dark run while a view works (524 `function conflict`), and the spec gives a bias or flat run the same; under the
/// hand-over the view is ours, so the refusal is made here, before the front takes the camera from it. `None` lets the request go on.
pub(crate) fn dark_in_view(request: &Value, view: &Path) -> Option<Vec<String>> {
    (matches!(request["method"].as_str(), Some("start_create_dark" | "start_create_calib_frame" | "start_create_hpc")) && call(view, "get_view_state", &json!({}), CALL_TIMEOUT).is_ok_and(|r| r["result"]["View"]["state"] == "working"))
        .then(|| crate::goto::answer(request, json!({"code": 524, "error": "function conflict"})))
        .flatten()
}

#[cfg(test)]
#[path = "initialize_tests.rs"]
mod tests;
