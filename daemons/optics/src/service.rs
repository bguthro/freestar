// SPDX-License-Identifier: GPL-3.0-or-later
//! What `freestar-opticsd` answers on its socket: stock's wheel and focuser methods, in stock's shapes (seen from stock on the unit for
//! the getters). One move at a time for each motor; a move runs on its own thread and its end is an event (`poll_events`).

use crate::focuser::{Eaf, EafFocuser, PositionStore, MAX_POSITION, MIN_POSITION};
use crate::wheel::{Gpio, Wheel};
use freestar_events::optics::{focuser_move, wheel_move};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

/// What the service needs of the focuser (`EafFocuser`, or a fake).
pub trait FocusMotor: Send {
    fn position(&mut self) -> Option<i64>;
    fn backlash(&mut self) -> u32;
    fn open(&mut self) -> Result<(), &'static str>;
    fn move_to(&mut self, position: i64) -> Result<(), &'static str>;
    fn home(&mut self, focus: Option<i64>) -> Result<(), &'static str>;
    fn cancel(&self) -> Arc<AtomicBool>;
    /// `arrived`: the train of the move in progress has ended. `hurry`: the next move waits, so the hold after it may end.
    fn hold_flags(&self) -> (Arc<AtomicBool>, Arc<AtomicBool>);
}

impl<E: Eaf + Send, S: PositionStore + Send> FocusMotor for EafFocuser<E, S> {
    fn position(&mut self) -> Option<i64> {
        EafFocuser::position(self).ok()
    }
    fn backlash(&mut self) -> u32 {
        EafFocuser::backlash(self)
    }
    fn open(&mut self) -> Result<(), &'static str> {
        EafFocuser::open(self)
    }
    fn move_to(&mut self, position: i64) -> Result<(), &'static str> {
        EafFocuser::move_to(self, position)
    }
    fn home(&mut self, focus: Option<i64>) -> Result<(), &'static str> {
        EafFocuser::home(self, focus)
    }
    fn cancel(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }
    fn hold_flags(&self) -> (Arc<AtomicBool>, Arc<AtomicBool>) {
        (self.arrived.clone(), self.hurry.clone())
    }
}

/// What the service needs of the wheel.
pub trait WheelMotor: Send {
    fn move_to(&mut self, position: u32) -> Result<(), &'static str>;
}

impl<G: Gpio + Send> WheelMotor for Wheel<G> {
    fn move_to(&mut self, position: u32) -> Result<(), &'static str> {
        Wheel::move_to(self, position)
    }
}

/// Events kept for a front that is not reading them.
const MAX_PENDING: usize = 100;

/// A number's lowest and highest value, and whether it is a whole one.
type Range = (f64, f64, bool);

/// `set_focuser_setting`'s members and their ranges (`None`: a boolean, or an integer as one).
const FOCUS_SETTINGS: [(&str, Option<Range>); 14] = [
    ("fine_step", Some((0.0, 5000.0, true))),
    ("coarse_step", Some((0.0, 5000.0, true))),
    ("af_exp_sec", Some((0.0, 30.0, false))),
    ("af_temp_span", Some((0.0, 50.0, true))),
    ("af_init_step", Some((0.0, 500.0, true))),
    ("af_time_span_hour", Some((0.0, 24.0, false))),
    ("af_temp_change_on", None),
    ("af_time_change_on", None),
    ("af_wheel_change", None),
    ("af_before_capture", None),
    ("af_merid_flip", None),
    ("af_track_on", None),
    ("af_only_one", None),
    ("af_bin", Some((1.0, 4.0, true))),
];

/// Stock's values, as it answered on the unit.
fn defaults() -> Value {
    json!({
        "homing": true,
        "unidirection": false,
        "wheel": {"names": ["dark", "IRCUT", "LP"], "exp_sec": [2.0, 2.0, 2.0]},
        "focuser": {"fine_step": 10, "coarse_step": 30, "af_exp_sec": 2.0, "af_temp_span": 2, "af_init_step": 30, "af_time_span_hour": 1.0,
            "af_temp_change_on": true, "af_time_change_on": false, "af_wheel_change": true, "af_before_capture": false, "af_merid_flip": false,
            "af_track_on": true, "af_only_one": false, "af_bin": 1},
    })
}

/// A focuser setting as it is kept, or `None` for a member or a value `set_focuser_setting` refuses.
fn focus_setting(key: &str, value: &Value) -> Option<Value> {
    match FOCUS_SETTINGS.iter().find(|(k, _)| *k == key)?.1 {
        None => value.as_bool().or_else(|| value.as_i64().map(|n| n != 0)).map(Value::from),
        Some((low, high, whole)) => {
            let n = value.as_f64().filter(|n| (low..=high).contains(n))?;
            if whole {
                value.as_i64().map(Value::from)
            } else {
                Some(json!(n))
            }
        }
    }
}

/// `set_wheel_setting`'s members, checked: the code it refuses them with otherwise.
fn wheel_settings(object: &Map<String, Value>) -> Result<Vec<(&'static str, Value)>, i64> {
    let mut out = vec![];
    if let Some(names) = object.get("names").and_then(Value::as_array) {
        if names.len() != 3 {
            return Err(209);
        }
        if !names.iter().all(Value::is_string) {
            return Err(105);
        }
        out.push(("names", json!(names)));
    }
    if let Some(times) = object.get("exp_sec").and_then(Value::as_array) {
        if times.len() != 3 {
            return Err(209);
        }
        let times: Option<Vec<f64>> = times.iter().map(Value::as_f64).collect();
        out.push(("exp_sec", json!(times.ok_or(108)?)));
    }
    Ok(out)
}

/// The defaults with whatever the file holds that is good.
fn load(path: &Path) -> Value {
    let mut settings = defaults();
    let Some(file) = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return settings };
    for key in ["homing", "unidirection"] {
        if let Some(b) = file[key].as_bool() {
            settings[key] = json!(b);
        }
    }
    if let Some(object) = file["wheel"].as_object() {
        for (key, value) in wheel_settings(object).unwrap_or_default() {
            settings["wheel"][key] = value;
        }
    }
    for (key, value) in file["focuser"].as_object().into_iter().flatten() {
        if let Some(v) = focus_setting(key, value) {
            settings["focuser"][key] = v;
        }
    }
    settings
}

#[derive(Default)]
struct State {
    /// Where the focuser is when it is not moving.
    focus_at: Option<i64>,
    /// Where it is going while it moves; stock reports that as the position from the start of the move.
    focus_to: Option<i64>,
    homing: bool,
    /// Counts the focuser moves, so that a move overtaken during its hold leaves the next one's state alone.
    focus_move: u64,
    backlash: u32,
    wheel_at: Option<u32>,
    wheel_moving: bool,
    /// The last position the wheel was sent to.
    wheel_to: u32,
    /// The light-pollution filter is the open position in use (the app's `stack_lenhance`, which stock is not told of).
    lp: bool,
    pending: Vec<Value>,
    settings: Value,
}

impl State {
    fn push(&mut self, event: Value) {
        if self.pending.len() >= MAX_PENDING {
            self.pending.remove(0);
        }
        self.pending.push(event);
    }

    fn focus_position(&self) -> Option<i64> {
        self.focus_to.or(self.focus_at)
    }
}

pub struct Optics {
    state: Arc<Mutex<State>>,
    focus: Arc<Mutex<Box<dyn FocusMotor>>>,
    wheel: Arc<Mutex<Box<dyn WheelMotor>>>,
    cancel: Arc<AtomicBool>,
    arrived: Arc<AtomicBool>,
    hurry: Arc<AtomicBool>,
    file: PathBuf,
    /// Exists while the wheel was last sent to dark, so that a restarted daemon does not open it under a dark run.
    pub closed_mark: Option<PathBuf>,
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A method's one argument: stock takes it bare or as the first of an array.
fn first(params: &Value) -> &Value {
    params.as_array().and_then(|a| a.first()).unwrap_or(params)
}

impl Optics {
    /// `file` keeps the settings (`/home/pi/freestar/optics.json`).
    pub fn new(mut focus: Box<dyn FocusMotor>, wheel: Box<dyn WheelMotor>, file: PathBuf) -> Self {
        let state = State { wheel_to: 1, focus_at: focus.position(), backlash: focus.backlash(), settings: load(&file), ..State::default() };
        let cancel = focus.cancel();
        let (arrived, hurry) = focus.hold_flags();
        Optics { state: Arc::new(Mutex::new(state)), focus: Arc::new(Mutex::new(focus)), wheel: Arc::new(Mutex::new(wheel)), cancel, arrived, hurry, file, closed_mark: None }
    }

    /// What stock does when it opens them: the focuser's control lines, its homing once a boot (only when switched on; `mark` says it has
    /// been done, stock's `/tmp/zwo/eaf_inited`), and the wheel to the IR-cut filter.
    pub fn start(&self, mark: &Path, stored_focus: Option<i64>) {
        let home = {
            let mut s = lock(&self.state);
            let home = s.settings["homing"] == true && !mark.exists();
            s.homing = home;
            if home {
                s.focus_to = stored_focus.or(s.focus_at);
            }
            home
        };
        let (focus, state, mark) = (self.focus.clone(), self.state.clone(), mark.to_path_buf());
        // held before the thread starts, so that no move gets in first
        let mut motor = lock(&focus);
        if let Err(e) = motor.open() {
            eprintln!("freestar-opticsd: the focuser's lines were not set: {e}");
        }
        let at = motor.position();
        drop(motor);
        lock(&self.state).focus_at = at;
        if home {
            std::thread::spawn(move || {
                let mut motor = lock(&focus);
                match motor.home(stored_focus) {
                    Ok(()) => {
                        // stock keeps its own files in this folder (`/tmp/zwo`), whatever user it runs as
                        if let Some(dir) = mark.parent().filter(|d| !d.exists()) {
                            use std::os::unix::fs::PermissionsExt;
                            let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o777)));
                        }
                        let _ = std::fs::write(&mark, "done");
                    }
                    Err(e) => eprintln!("freestar-opticsd: homing failed: {e}"),
                }
                let at = motor.position();
                let mut s = lock(&state);
                (s.focus_at, s.focus_to, s.homing) = (at, None, false);
            });
        }
        let closed = self.closed_mark.as_ref().is_some_and(|m| m.exists());
        let mut s = lock(&self.state);
        self.move_wheel(&mut s, if closed { 0 } else { 1 });
    }

    /// Neither motor is moving.
    pub fn idle(&self) -> bool {
        let s = lock(&self.state);
        s.focus_to.is_none() && !s.homing && !s.wheel_moving
    }

    /// Starts the wheel toward `target` and returns its `start` event.
    fn move_wheel(&self, s: &mut State, target: u32) -> Value {
        (s.wheel_moving, s.wheel_at, s.wheel_to) = (true, None, target);
        if target != 0 {
            s.lp = target == 2;
        }
        if let Some(mark) = &self.closed_mark {
            let _ = if target == 0 { std::fs::write(mark, "") } else { std::fs::remove_file(mark) };
        }
        let event = wheel_move("start", None, None);
        s.push(event.clone());
        let (wheel, state) = (self.wheel.clone(), self.state.clone());
        std::thread::spawn(move || {
            let result = lock(&wheel).move_to(target);
            let mut s = lock(&state);
            s.wheel_moving = false;
            match result {
                Ok(()) => {
                    s.wheel_at = Some(target);
                    s.push(wheel_move("complete", Some(target), None));
                }
                Err(e) => {
                    eprintln!("freestar-opticsd: the wheel: {e}");
                    s.push(wheel_move("fail", None, Some(("fail to operate", 207))));
                }
            }
        });
        event
    }

    fn move_focuser(&self, params: &Value) -> Result<(Value, Vec<Value>), i64> {
        let step = params.get("step").or_else(|| params.get(0)).and_then(Value::as_i64).ok_or(104)?;
        let ret = params.get("ret_step").or_else(|| params.get(1)).is_some_and(|v| v == &json!(true) || v.as_i64().is_some_and(|n| n != 0));
        // our own autofocus asks quietly: it sends the events of its sweep itself
        let quiet = params.get("quiet") == Some(&json!(true));
        let to = step.clamp(MIN_POSITION, MAX_POSITION);
        let mut s = lock(&self.state);
        // a move that only holds still (its train has ended) is overtaken, as stock accepts the next one then
        if s.homing || (s.focus_to.is_some() && !self.arrived.load(Ordering::SeqCst)) {
            return Err(203);
        }
        let from = s.focus_position().ok_or(207)?;
        s.focus_to = Some(to);
        s.focus_move += 1;
        let this = s.focus_move;
        self.cancel.store(false, Ordering::SeqCst);
        self.arrived.store(false, Ordering::SeqCst);
        self.hurry.store(true, Ordering::SeqCst);
        let hurry = self.hurry.clone();
        let (focus, state) = (self.focus.clone(), self.state.clone());
        std::thread::spawn(move || {
            let began = Instant::now();
            let mut motor = lock(&focus);
            // the move before has let go; this one holds in full unless another is asked
            if lock(&state).focus_move == this {
                hurry.store(false, Ordering::SeqCst);
            }
            let result = motor.move_to(to);
            let at = motor.position();
            let canceled = motor.cancel().load(Ordering::SeqCst);
            let mut s = lock(&state);
            s.focus_at = at;
            if s.focus_move == this {
                s.focus_to = None;
            }
            if let Err(e) = result {
                eprintln!("freestar-opticsd: the focuser: {e}");
            }
            if !quiet {
                let lapse = began.elapsed().as_millis() as u64;
                let (word, failure) = match result {
                    Ok(()) => ("complete", None),
                    Err(_) if canceled => ("cancel", None),
                    Err(_) => ("fail", Some(("fail to operate", 207))),
                };
                s.push(focuser_move(word, lapse, at.unwrap_or(from), failure));
            }
        });
        let events = if quiet { vec![] } else { vec![focuser_move("working", 0, from, None)] };
        let result = if ret { json!({"step": to}) } else { json!(0) };
        Ok((result, events))
    }

    /// The app's light-pollution filter. A closed wheel (darks) stays closed, and goes there when it is opened again.
    fn set_lp(&self, on: bool) -> Result<(Value, Vec<Value>), i64> {
        let target = if on { 2 } else { 1 };
        for _ in 0..100 {
            let mut s = lock(&self.state);
            s.lp = on;
            if s.wheel_to == 0 || (s.wheel_to == target && (s.wheel_moving || s.wheel_at == Some(target))) {
                return Ok((json!(0), vec![]));
            }
            if !s.wheel_moving {
                let event = self.move_wheel(&mut s, target);
                s.pending.retain(|e| *e != event);
                return Ok((json!(0), vec![event]));
            }
            drop(s);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Err(203)
    }

    /// Changes the settings and keeps them. The file is written beside and renamed over, so it is never half written.
    fn keep(&self, change: impl FnOnce(&mut Value)) -> Result<(Value, Vec<Value>), i64> {
        let mut s = lock(&self.state);
        change(&mut s.settings);
        let tmp = self.file.with_extension("json.new");
        std::fs::write(&tmp, s.settings.to_string()).and_then(|()| std::fs::rename(&tmp, &self.file)).map_err(|_| 207)?;
        Ok((json!(0), vec![]))
    }

    fn answer(&self, method: &str, params: &Value) -> Result<(Value, Vec<Value>), i64> {
        let ok = |v: Value| Ok((v, vec![]));
        match method {
            "poll_events" => ok(json!(std::mem::take(&mut lock(&self.state).pending))),
            "get_connected_focuser" => ok(json!([{"name": "ZWO GPIO EAF", "id": 0}])),
            "get_connected_wheels" => ok(json!([{"name": "EFW", "id": 0}])),
            "open_wheel" | "close_wheel" | "open_focuser" | "close_focuser" => ok(json!(0)),
            "get_focuser_position" => {
                let at = lock(&self.state).focus_position().ok_or(207)?;
                ok(if first(params).get("ret_obj").is_some_and(|v| v == &json!(true) || v == &json!(1)) { json!({"step": at}) } else { json!(at) })
            }
            "get_focuser_state" => {
                let s = lock(&self.state);
                let moving = s.homing || (s.focus_to.is_some() && !self.arrived.load(Ordering::SeqCst));
                let word = if moving { "moving" } else { "idle" };
                ok(json!({"state": word, "name": "ZWO GPIO EAF", "id": 0, "max_step_range": MAX_POSITION}))
            }
            "move_focuser" => self.move_focuser(params),
            "stop_focuser" => {
                let s = lock(&self.state);
                if s.focus_to.is_some() && !s.homing {
                    self.cancel.store(true, Ordering::SeqCst);
                }
                ok(json!(0))
            }
            "get_focuser_setting" => {
                let s = lock(&self.state);
                let mut v = s.settings["focuser"].clone();
                v["position"] = json!(s.focus_position());
                v["max_step"] = json!(MAX_POSITION);
                v["backlash"] = json!(s.backlash);
                ok(v)
            }
            "set_focuser_setting" => {
                let object = first(params).as_object().ok_or(107)?;
                let changes: Option<Vec<(String, Value)>> = object.iter().map(|(k, v)| Some((k.clone(), focus_setting(k, v)?))).collect();
                let changes = changes.ok_or(109)?;
                self.keep(|s| changes.into_iter().for_each(|(k, v)| s["focuser"][k] = v))
            }
            "get_focuser_value" => {
                let name = first(params).as_str().filter(|n| !n.is_empty()).ok_or(105)?.to_lowercase();
                match ["max_step", "backlash", "reset_step"].iter().find(|c| c.contains(&name)) {
                    Some(&"max_step") => ok(json!(MAX_POSITION)),
                    Some(&"backlash") => ok(json!(lock(&self.state).backlash)),
                    Some(_) => Err(210),
                    None => Err(109),
                }
            }
            // re-zeroing and backlash are not set from the app
            "set_focuser_value" => Err(210),
            "set_wheel_position" => {
                let target = first(params).as_u64().filter(|p| *p <= 2).ok_or(109)? as u32;
                let mut s = lock(&self.state);
                if s.wheel_moving {
                    return Err(203);
                }
                let event = self.move_wheel(&mut s, target);
                // handed to the asker with the reply, so not also queued
                s.pending.retain(|e| *e != event);
                Ok((json!(0), vec![event]))
            }
            "get_setting" => ok(json!({"stack_lenhance": lock(&self.state).lp})),
            "set_setting" => self.set_lp(params.get("stack_lenhance").and_then(Value::as_bool).ok_or(109)?),
            "get_wheel_position" => ok(lock(&self.state).wheel_at.map_or(json!(-1), |p| json!(p))),
            "get_wheel_state" => {
                let s = lock(&self.state);
                ok(json!({"id": 0, "state": if s.wheel_moving { "moving" } else { "idle" }, "unidirection": s.settings["unidirection"]}))
            }
            "get_wheel_setting" => ok(lock(&self.state).settings["wheel"].clone()),
            "get_wheel_slot_name" => ok(lock(&self.state).settings["wheel"]["names"].clone()),
            "set_wheel_setting" => {
                let changes = wheel_settings(first(params).as_object().ok_or(107)?)?;
                self.keep(|s| changes.into_iter().for_each(|(k, v)| s["wheel"][k] = v))
            }
            "set_wheel_slot_name" => {
                let changes = wheel_settings(&Map::from_iter([("names".to_string(), params.clone())]))?;
                if changes.is_empty() {
                    return Err(109);
                }
                self.keep(|s| changes.into_iter().for_each(|(k, v)| s["wheel"][k] = v))
            }
            "set_wheel_unidirection" => {
                let on = first(params).as_bool().ok_or(109)?;
                self.keep(|s| s["unidirection"] = json!(on))
            }
            _ => Err(103),
        }
    }

    /// One request's reply, in the view daemon's shape: the front adds the timestamps and sends `events` after the reply.
    pub fn call(&self, method: &str, params: &Value, id: u64) -> Value {
        let mut r = json!({"jsonrpc": "2.0", "method": method, "id": id});
        match self.answer(method, params) {
            Ok((result, events)) => {
                r["code"] = json!(0);
                r["result"] = result;
                r["events"] = json!(events);
            }
            Err(code) => {
                r["code"] = json!(code);
                r["error"] = json!(if code == 103 { "method not found" } else { "fail to operate" });
                r["events"] = json!([]);
            }
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::Duration;

    type Log = Arc<Mutex<Vec<String>>>;

    /// A motor whose moves wait for the test to let them end.
    struct FakeFocus {
        at: i64,
        log: Log,
        gate: Receiver<()>,
        cancel: Arc<AtomicBool>,
        arrived: Arc<AtomicBool>,
        hurry: Arc<AtomicBool>,
        hold: Arc<AtomicBool>,
    }
    impl FocusMotor for FakeFocus {
        fn hold_flags(&self) -> (Arc<AtomicBool>, Arc<AtomicBool>) {
            (self.arrived.clone(), self.hurry.clone())
        }
        fn position(&mut self) -> Option<i64> {
            Some(self.at)
        }
        fn backlash(&mut self) -> u32 {
            0
        }
        fn open(&mut self) -> Result<(), &'static str> {
            self.log.lock().unwrap().push("open".into());
            Ok(())
        }
        fn move_to(&mut self, position: i64) -> Result<(), &'static str> {
            self.log.lock().unwrap().push(format!("move {position}"));
            let _ = self.gate.recv_timeout(Duration::from_secs(5));
            if self.cancel.load(Ordering::SeqCst) {
                self.at += 7;
                return Err("focuser stopped");
            }
            self.at = position;
            self.arrived.store(true, Ordering::SeqCst);
            while self.hold.load(Ordering::SeqCst) && !self.hurry.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
            Ok(())
        }
        fn home(&mut self, focus: Option<i64>) -> Result<(), &'static str> {
            self.log.lock().unwrap().push(format!("home {focus:?}"));
            self.at = focus.unwrap_or(self.at);
            Ok(())
        }
        fn cancel(&self) -> Arc<AtomicBool> {
            self.cancel.clone()
        }
    }

    struct FakeWheel {
        log: Log,
        gate: Receiver<()>,
        fail: Arc<AtomicBool>,
    }
    impl WheelMotor for FakeWheel {
        fn move_to(&mut self, position: u32) -> Result<(), &'static str> {
            self.log.lock().unwrap().push(format!("wheel {position}"));
            let _ = self.gate.recv_timeout(Duration::from_secs(5));
            if self.fail.load(Ordering::SeqCst) {
                return Err("wheel ioctl failed");
            }
            Ok(())
        }
    }

    struct Rig {
        optics: Optics,
        log: Log,
        focus_go: Sender<()>,
        wheel_go: Sender<()>,
        wheel_fail: Arc<AtomicBool>,
        hold: Arc<AtomicBool>,
        dir: PathBuf,
    }

    fn rig(name: &str, settings: Option<&str>) -> Rig {
        let dir = std::env::temp_dir().join(format!("freestar-optics-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(s) = settings {
            std::fs::write(dir.join("optics.json"), s).unwrap();
        }
        let log: Log = Default::default();
        let (focus_go, f_gate) = channel();
        let (wheel_go, w_gate) = channel();
        let wheel_fail: Arc<AtomicBool> = Default::default();
        let hold: Arc<AtomicBool> = Default::default();
        let focus = FakeFocus { at: 1563, log: log.clone(), gate: f_gate, cancel: Default::default(), arrived: Default::default(), hurry: Default::default(), hold: hold.clone() };
        let wheel = FakeWheel { log: log.clone(), gate: w_gate, fail: wheel_fail.clone() };
        let optics = Optics::new(Box::new(focus), Box::new(wheel), dir.join("optics.json"));
        Rig { optics, log, focus_go, wheel_go, wheel_fail, hold, dir }
    }

    impl Rig {
        fn ok(&self, method: &str, params: Value) -> Value {
            let r = self.optics.call(method, &params, 1);
            assert_eq!(r["code"], 0, "{method} {params}: {r}");
            r["result"].clone()
        }
        fn code(&self, method: &str, params: Value) -> i64 {
            self.optics.call(method, &params, 1)["code"].as_i64().unwrap()
        }
        /// The next `n` events, waited for.
        fn events(&self, n: usize) -> Vec<Value> {
            let mut seen = vec![];
            for _ in 0..500 {
                seen.extend(self.ok("poll_events", json!({})).as_array().unwrap().clone());
                if seen.len() >= n {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            seen
        }
    }

    #[test]
    fn a_focuser_move_answers_at_once_reports_the_target_and_ends_with_an_event() {
        let r = rig("move", None);
        let reply = r.optics.call("move_focuser", &json!({"step": 1600, "ret_step": true}), 1);
        assert_eq!((reply["code"].as_i64(), &reply["result"]), (Some(0), &json!({"step": 1600})));
        assert_eq!(reply["events"][0]["state"], "working");
        assert_eq!(reply["events"][0]["position"], 1563);
        assert_eq!(r.ok("get_focuser_position", json!({})), 1600);
        assert_eq!(r.ok("get_focuser_state", json!({})), json!({"state": "moving", "name": "ZWO GPIO EAF", "id": 0, "max_step_range": 2600}));
        assert_eq!(r.code("move_focuser", json!({"step": 1700})), 203);
        r.focus_go.send(()).unwrap();
        let done = r.events(1);
        assert_eq!((&done[0]["Event"], &done[0]["state"], &done[0]["position"]), (&json!("FocuserMove"), &json!("complete"), &json!(1600)));
        assert_eq!(r.ok("get_focuser_state", json!({}))["state"], "idle");
    }

    #[test]
    fn a_move_is_clamped_to_the_travel_and_takes_the_positional_form() {
        let r = rig("clamp", None);
        r.focus_go.send(()).unwrap();
        assert_eq!(r.ok("move_focuser", json!([9000, true])), json!({"step": 2600}));
        r.events(1);
        r.focus_go.send(()).unwrap();
        assert_eq!(r.ok("move_focuser", json!({"step": -5})), 0);
        r.events(1);
        assert_eq!(r.ok("get_focuser_position", json!({"ret_obj": true})), json!({"step": 0}));
        assert_eq!(r.code("move_focuser", json!({})), 104);
        assert_eq!(*r.log.lock().unwrap(), ["move 2600", "move 0"]);
    }

    #[test]
    fn a_quiet_move_sends_no_events() {
        let r = rig("quiet", None);
        r.focus_go.send(()).unwrap();
        let reply = r.optics.call("move_focuser", &json!({"step": 1600, "quiet": true}), 1);
        assert_eq!(reply["events"], json!([]));
        for _ in 0..100 {
            if r.ok("get_focuser_state", json!({}))["state"] == "idle" {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(r.ok("poll_events", json!({})), json!([]));
    }

    #[test]
    fn stopping_ends_the_move_where_the_motor_got_to() {
        let r = rig("stop", None);
        r.ok("move_focuser", json!({"step": 1700}));
        r.ok("stop_focuser", json!({}));
        r.focus_go.send(()).unwrap();
        let done = r.events(1);
        assert_eq!((&done[0]["state"], &done[0]["position"]), (&json!("cancel"), &json!(1570)));
        assert_eq!(r.ok("get_focuser_position", json!({})), 1570);
    }

    #[test]
    fn a_wheel_move_is_unknown_while_it_runs_and_announced() {
        let r = rig("wheel", None);
        let reply = r.optics.call("set_wheel_position", &json!([2]), 1);
        assert_eq!((reply["code"].as_i64(), &reply["events"][0]["state"]), (Some(0), &json!("start")));
        assert_eq!(r.ok("get_wheel_position", json!({})), -1);
        assert_eq!(r.ok("get_wheel_state", json!({})), json!({"id": 0, "state": "moving", "unidirection": false}));
        assert_eq!(r.code("set_wheel_position", json!([1])), 203);
        r.wheel_go.send(()).unwrap();
        let done = r.events(1);
        assert_eq!((&done[0]["Event"], &done[0]["state"], &done[0]["position"]), (&json!("WheelMove"), &json!("complete"), &json!(2)));
        assert_eq!(r.ok("get_wheel_position", json!({})), 2);
        assert_eq!(r.code("set_wheel_position", json!([3])), 109);
        assert_eq!(r.code("set_wheel_position", json!({})), 109);
    }

    #[test]
    fn a_wheel_that_fails_is_reported_and_its_position_stays_unknown() {
        let r = rig("wheel-fail", None);
        r.wheel_fail.store(true, Ordering::SeqCst);
        r.wheel_go.send(()).unwrap();
        r.ok("set_wheel_position", json!(1));
        let done = r.events(1);
        assert_eq!((&done[0]["state"], &done[0]["code"]), (&json!("fail"), &json!(207)));
        assert_eq!(r.ok("get_wheel_position", json!({})), -1);
    }

    #[test]
    fn the_getters_answer_as_stock_did_on_the_unit() {
        let r = rig("getters", None);
        assert_eq!(r.ok("get_connected_focuser", json!({})), json!([{"name": "ZWO GPIO EAF", "id": 0}]));
        assert_eq!(r.ok("get_connected_wheels", json!({})), json!([{"name": "EFW", "id": 0}]));
        assert_eq!(r.ok("get_wheel_setting", json!({})), json!({"names": ["dark", "IRCUT", "LP"], "exp_sec": [2.0, 2.0, 2.0]}));
        assert_eq!(r.ok("get_wheel_slot_name", json!({})), json!(["dark", "IRCUT", "LP"]));
        assert_eq!(r.ok("get_focuser_setting", json!({})), json!({"fine_step": 10, "coarse_step": 30, "af_exp_sec": 2.0, "af_temp_span": 2,
            "af_init_step": 30, "af_time_span_hour": 1.0, "af_temp_change_on": true, "af_time_change_on": false, "af_wheel_change": true,
            "af_before_capture": false, "af_merid_flip": false, "af_track_on": true, "af_only_one": false, "af_bin": 1, "position": 1563,
            "max_step": 2600, "backlash": 0}));
        assert_eq!(r.ok("get_focuser_value", json!("max_step")), 2600);
        assert_eq!(r.ok("get_focuser_value", json!(["back"])), 0);
        assert_eq!(r.code("get_focuser_value", json!({})), 105);
        assert_eq!(r.code("get_focuser_value", json!("nothing")), 109);
        // setting backlash or re-zeroing from the app is not offered
        assert_eq!(r.code("set_focuser_value", json!({"name": "reset_step", "val": 100})), 210);
        for m in ["open_wheel", "close_wheel", "open_focuser", "close_focuser", "stop_focuser"] {
            assert_eq!(r.ok(m, json!({})), 0);
        }
        assert_eq!(r.code("get_focuser_caps", json!({})), 103);
    }

    #[test]
    fn settings_are_kept_across_a_restart_and_bad_ones_refused() {
        let r = rig("settings", None);
        r.ok("set_focuser_setting", json!({"coarse_step": 40, "af_track_on": 0}));
        r.ok("set_wheel_setting", json!([{"exp_sec": [1, 2, 3]}]));
        r.ok("set_wheel_slot_name", json!(["a", "b", "c"]));
        r.ok("set_wheel_unidirection", json!(true));
        assert_eq!(r.code("set_focuser_setting", json!({"coarse_step": 9999})), 109);
        assert_eq!(r.code("set_focuser_setting", json!({"position": 5})), 109);
        assert_eq!(r.code("set_focuser_setting", json!([])), 107);
        assert_eq!(r.code("set_wheel_setting", json!({"names": ["a"]})), 209);
        assert_eq!(r.code("set_wheel_setting", json!({"names": [1, 2, 3]})), 105);
        assert_eq!(r.code("set_wheel_setting", json!({"exp_sec": ["x", 1, 2]})), 108);
        let again = rig("settings-again", Some(&std::fs::read_to_string(r.dir.join("optics.json")).unwrap()));
        let f = again.ok("get_focuser_setting", json!({}));
        assert_eq!((&f["coarse_step"], &f["af_track_on"], &f["fine_step"]), (&json!(40), &json!(false), &json!(10)));
        assert_eq!(again.ok("get_wheel_setting", json!({})), json!({"names": ["a", "b", "c"], "exp_sec": [1.0, 2.0, 3.0]}));
        assert_eq!(again.ok("get_wheel_state", json!({}))["unidirection"], true);
    }

    #[test]
    fn starting_up_opens_the_focuser_and_the_wheel_and_homes_once_a_boot_unless_switched_off() {
        for (name, settings, marked, homed) in [("default", None, false, true), ("off", Some("{\"homing\": false}"), false, false), ("done", None, true, false)] {
            let r = rig(&format!("start-{name}"), settings);
            let mark = r.dir.join("eaf_inited");
            if marked {
                std::fs::write(&mark, "done").unwrap();
            }
            r.wheel_go.send(()).unwrap();
            r.optics.start(&mark, Some(1600));
            r.events(2);
            while !r.optics.idle() {
                std::thread::sleep(Duration::from_millis(5));
            }
            let log = r.log.lock().unwrap().clone();
            assert_eq!(log.contains(&"home Some(1600)".to_string()), homed, "{name}: {log:?}");
            assert!(log.contains(&"open".to_string()) && log.contains(&"wheel 1".to_string()), "{name}: {log:?}");
            assert_eq!(mark.exists(), marked || homed, "{name}");
        }
    }

    #[test]
    fn a_wheel_closed_for_darks_stays_closed_when_the_daemon_restarts() {
        let mut r = rig("closed", Some("{\"homing\": false}"));
        r.optics.closed_mark = Some(r.dir.join("wheel-closed"));
        for (to, want) in [(0, "wheel 0"), (1, "wheel 1")] {
            r.wheel_go.send(()).unwrap();
            r.ok("set_wheel_position", json!(to));
            r.events(2);
            r.log.lock().unwrap().clear();
            // what a restarted daemon does
            r.wheel_go.send(()).unwrap();
            r.optics.start(&r.dir.join("eaf_inited"), None);
            r.events(2);
            assert!(r.log.lock().unwrap().contains(&want.to_string()), "{to}: {:?}", r.log.lock().unwrap());
        }
    }

    #[test]
    fn a_mark_folder_it_has_to_make_is_left_writable_for_stock() {
        use std::os::unix::fs::PermissionsExt;
        let r = rig("mark-dir", Some("{\"homing\": true}"));
        let mark = r.dir.join("zwo/eaf_inited");
        r.wheel_go.send(()).unwrap();
        r.optics.start(&mark, Some(1600));
        r.events(2);
        while !r.optics.idle() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(mark.exists());
        assert_eq!(std::fs::metadata(mark.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o777);
    }

    #[test]
    fn the_light_pollution_setting_moves_the_wheel_and_is_the_last_open_position() {
        let r = rig("lp", None);
        for _ in 0..4 {
            r.wheel_go.send(()).unwrap();
        }
        assert_eq!(r.ok("get_setting", json!({})), json!({"stack_lenhance": false}));
        r.ok("set_setting", json!({"stack_lenhance": true}));
        r.events(1);
        assert_eq!(r.ok("get_setting", json!({})), json!({"stack_lenhance": true}));
        assert!(r.log.lock().unwrap().contains(&"wheel 2".to_string()));
        // closed for darks: the setting is kept for the way back and the wheel stays closed
        r.ok("set_wheel_position", json!([0]));
        r.ok("set_setting", json!({"stack_lenhance": false}));
        r.ok("set_setting", json!({"stack_lenhance": true}));
        assert_eq!(r.ok("get_setting", json!({})), json!({"stack_lenhance": true}));
        while !r.optics.idle() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(r.log.lock().unwrap().iter().filter(|l| l.starts_with("wheel")).count(), 2);
        // the app's own wheel control sets it too
        r.ok("set_wheel_position", json!([1]));
        assert_eq!(r.ok("get_setting", json!({})), json!({"stack_lenhance": false}));
        assert_eq!(r.code("set_setting", json!({"stack_lenhance": "yes"})), 109);
    }

    #[test]
    fn a_focuser_move_is_taken_while_the_last_one_still_holds() {
        let r = rig("hold", None);
        r.hold.store(true, Ordering::SeqCst);
        r.ok("move_focuser", json!({"step": 1600}));
        // the train ends; the hold goes on
        r.focus_go.send(()).unwrap();
        while r.ok("get_focuser_state", json!({}))["state"] != "idle" {
            std::thread::sleep(Duration::from_millis(5));
        }
        r.ok("move_focuser", json!({"step": 1700}));
        assert_eq!(r.ok("get_focuser_position", json!({})), 1700);
        r.focus_go.send(()).unwrap();
        r.hold.store(false, Ordering::SeqCst);
        while !r.optics.idle() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(r.ok("get_focuser_position", json!({})), 1700);
    }

    #[test]
    fn a_garbled_settings_file_gives_the_defaults() {
        let r = rig("garbled", Some("not json"));
        assert_eq!(r.ok("get_focuser_setting", json!({}))["coarse_step"], 30);
    }

    #[test]
    fn idle_is_reached_only_when_both_motors_have_finished() {
        let r = rig("idle", None);
        assert!(r.optics.idle());
        r.ok("move_focuser", json!({"step": 1600}));
        assert!(!r.optics.idle());
        r.focus_go.send(()).unwrap();
        r.events(1);
        assert!(r.optics.idle());
    }
}
