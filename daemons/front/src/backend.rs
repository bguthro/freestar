// SPDX-License-Identifier: GPL-3.0-or-later
//! The camera hand-over's daemons as the front sees them: `freestar-stackd` and `freestar-viewd`, each on a Unix control socket that
//! answers one request per connection. `call` makes one request; `answer` turns the replies for one client request (or batch) into the
//! lines the client gets, in stock's reply shape with the client's own id, followed by any events the daemon attached.
//! A daemon that is down, slow or not answering in JSON gives stock's "fail to operate" error for that request and nothing else.
//! Nothing here logs request or reply bodies.
use crate::session::{error_body, timestamp};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

/// How long a daemon may take: stackd reads a request for 5 s, and a camera method can wait on the worker.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(8);
/// The wait for a method that saves the stack before it answers: sharpening alone takes about 6 s of it on the unit.
const SAVE_TIMEOUT: Duration = Duration::from_secs(60);
/// The longest reply line read.
const MAX_REPLY: u64 = 1 << 20;

#[derive(Debug, PartialEq, Eq)]
pub enum BackendError {
    Unreachable,
    Timeout,
    Bad,
}

/// One request to a daemon: the control socket takes `{"id","method","params"}` and answers one line.
pub fn call(socket: &Path, method: &str, params: &Value, timeout: Duration) -> Result<Value, BackendError> {
    let mut s = UnixStream::connect(socket).map_err(|_| BackendError::Unreachable)?;
    let saves = matches!(method, "iscope_stop_stack" | "save_stack");
    let _ = s.set_read_timeout(Some(if saves { SAVE_TIMEOUT } else { timeout }));
    let _ = s.set_write_timeout(Some(timeout));
    let request = json!({"id": 0, "method": method, "params": params});
    writeln!(s, "{request}").map_err(|_| BackendError::Unreachable)?;
    let mut line = String::new();
    match BufReader::new(s.take(MAX_REPLY)).read_line(&mut line) {
        Ok(0) => Err(BackendError::Bad),
        Ok(_) => serde_json::from_str(line.trim()).map_err(|_| BackendError::Bad),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Err(BackendError::Timeout),
        Err(_) => Err(BackendError::Bad),
    }
}

/// An event line in stock's shape: `Event` first, then a `Timestamp`, then the rest in order. None if it is not an event object.
pub(crate) fn event_line(event: &Value) -> Option<String> {
    let obj = event.as_object()?;
    let name = obj.get("Event")?.as_str()?;
    let mut s = format!("{{\"Event\":{},\"Timestamp\":\"{}\"", Value::from(name), timestamp());
    for (k, v) in obj.iter().filter(|(k, _)| *k != "Event" && *k != "Timestamp") {
        s.push_str(&format!(",{}:{}", Value::from(k.as_str()), v));
    }
    s.push('}');
    Some(s)
}

/// The reply to one client request, and the event lines to send after it.
pub(crate) fn reply_parts(request: &Value, result: &Result<Value, BackendError>) -> (String, Vec<String>) {
    let method = request.get("method").and_then(Value::as_str);
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let unavailable = || error_body(method, &id, 207, "camera service unavailable");
    let Ok(reply) = result else { return (unavailable(), vec![]) };
    let events = reply.get("events").and_then(Value::as_array).map(|e| e.iter().filter_map(event_line).collect()).unwrap_or_default();
    let code = reply.get("code").and_then(Value::as_i64);
    let line = match code {
        Some(0) => {
            let method = method.map(|m| format!("\"method\":{},", Value::from(m))).unwrap_or_default();
            format!(
                "{{\"jsonrpc\":\"2.0\",\"Timestamp\":\"{}\",{method}\"result\":{},\"code\":0,\"id\":{}}}",
                timestamp(),
                reply.get("result").unwrap_or(&Value::Null),
                id
            )
        }
        Some(c) => error_body(method, &id, c, reply.get("error").and_then(Value::as_str).unwrap_or("error")),
        None => unavailable(),
    };
    (line, events)
}

/// The most elements of one batch that are sent to a daemon; the rest are answered "unavailable" without a call.
pub const MAX_BATCH: usize = 64;

/// The lines for one client request, in order: for one request, its reply then its events; for a batch, the array of replies (in the
/// batch's order) then every event. Each item is a daemon's control socket and the request object. The whole thing has one deadline of
/// `timeout`; once it passes, or `stop` says the client is gone, the remaining elements are answered "unavailable" without a call.
pub(crate) fn answer(batch: bool, items: &[(PathBuf, Value)], prelude: &[(PathBuf, Value)], timeout: Duration, stop: &dyn Fn() -> bool) -> Vec<String> {
    let end = std::time::Instant::now() + timeout;
    let mut replies = Vec::new();
    let mut events = Vec::new();
    // asked first and silently: replies and events both dropped (the app must not see the view end; on stock a stack starts inside the
    // view), and a daemon that is down or slow costs nothing but its turn
    for (socket, request) in prelude {
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() || stop() {
            break;
        }
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let _ = call(socket, method, &params, left);
    }
    for (i, (socket, request)) in items.iter().enumerate() {
        let left = end.saturating_duration_since(std::time::Instant::now());
        let result = if i >= MAX_BATCH || left.is_zero() || stop() {
            Err(BackendError::Unreachable)
        } else {
            let method = request.get("method").and_then(Value::as_str).unwrap_or("");
            let params = request.get("params").cloned().unwrap_or(Value::Null);
            call(socket, method, &params, left)
        };
        let (line, ev) = reply_parts(request, &result);
        replies.push(line);
        events.extend(ev);
    }
    let mut out = as_sent(batch, replies);
    out.extend(events);
    out
}

/// The replies to one client request as they go out: a batch's as one array.
pub(crate) fn as_sent(batch: bool, replies: Vec<String>) -> Vec<String> {
    if batch {
        vec![format!("[{}]", replies.join(","))]
    } else {
        replies
    }
}

/// How long the merge waits for a daemon: it holds up only the stock replies behind it, so it is short.
const MERGE_TIMEOUT: Duration = Duration::from_secs(1);

/// Stock's `View` member while a stack runs: the stack inside it, as seen on a stock boot (2026-12-16).
fn stacking_view(stack: &Value) -> Value {
    let lapse = stack["lapse_ms"].clone();
    let mut view = serde_json::Map::new();
    view.insert("state".into(), json!("working"));
    view.insert("lapse_ms".into(), lapse.clone());
    view.insert("mode".into(), json!("star"));
    view.insert("cam_id".into(), json!(0));
    // the app's title during a stack; without it the app shows "Unknown Target"
    if let Some(name) = stack["target_name"].as_str().filter(|n| !n.is_empty()) {
        view.insert("target_name".into(), json!(name));
    }
    view.insert("lp_filter".into(), json!(false));
    view.insert("gain".into(), json!(80));
    view.insert(
        "Stack".into(),
        json!({"state": "working", "lapse_ms": lapse, "frame_errcode": stack["frame_errcode"], "stacked_frame": stack["stacked_frame"],
            "dropped_frame": stack["dropped_frame"], "can_annotate": stack["can_annotate"]}),
    );
    view.insert("stage".into(), json!("Stack"));
    Value::Object(view)
}

/// Stock's `get_view_state` or `iscope_get_app_state` reply with its `result.View` replaced by ours: the stack daemon's while a
/// stack runs, else the view daemon's (which drops the member when no view has run). With neither to go on, stock's stays.
/// Everything else, and the order of every key, is stock's. A reply with no object `result` is unchanged.
pub fn merge_view_state(mut stock: Value, stack: Option<Value>, view: Option<Value>) -> Value {
    let Some(result) = stock.get_mut("result").and_then(Value::as_object_mut) else { return stock };
    let ours = match (stack.filter(|s| s["stacking"] == true), view) {
        (Some(stack), _) => Some(stacking_view(&stack)),
        (None, Some(Value::Object(mut o))) => match o.remove("View") {
            Some(v) => Some(v),
            None => {
                result.shift_remove("View");
                None
            }
        },
        _ => None,
    };
    if let Some(v) = ours {
        result.insert("View".to_owned(), v);
    }
    stock
}

/// The line to deliver in place of one of those two stock replies, merged with the daemons' state; None if the line is not one.
pub(crate) fn merged_view_state_line(line: &str, stack: &Path, view: &Path) -> Option<String> {
    let v: Value = serde_json::from_str(line.trim_end_matches(['\r', '\n'])).ok()?;
    if !matches!(v.get("method").and_then(Value::as_str), Some("get_view_state" | "iscope_get_app_state"))
        || v.get("code").and_then(Value::as_i64) != Some(0)
        || !v.get("result").is_some_and(Value::is_object)
    {
        return None;
    }
    let state = |socket: &Path, method: &str| call(socket, method, &json!({}), MERGE_TIMEOUT).ok().and_then(|r| r.get("result").cloned());
    let merged = merge_view_state(v, state(stack, "get_stack_state"), state(view, "get_view_state"));
    serde_json::to_string(&merged).ok()
}

/// The members stock reports in `get_setting` only while its camera is open: the gain and exposure limits of this sensor, and that this
/// unit has no wide camera. While the camera is handed over stock has none, so the front supplies them (the values stock reports here).
fn camera_settings() -> [(&'static str, Value); 3] {
    [("isp_range_exp_us", json!([30, 1_000_000])), ("isp_range_gain", json!([0, 400])), ("wide_cam", json!(false))]
}

/// Stock's focus box center, the middle of the 1080 x 1920 picture: it reports [0, 0] while its camera is closed (the hand-over), and
/// the app then draws the box in the corner.
const PICTURE_CENTER: [u32; 2] = [540, 960];

/// Replaces a `center_xy` of [0, 0] in `setting`; true if it did.
fn fill_center(setting: &mut serde_json::Map<String, Value>) -> bool {
    match setting.get_mut("center_xy").filter(|c| **c == json!([0, 0])) {
        Some(c) => {
            *c = json!(PICTURE_CENTER);
            true
        }
        None => false,
    }
}

/// The line to deliver in place of stock's `get_setting` reply with the camera members it lacks added (and the same center in
/// `get_device_state`'s setting block); None if the line is not a successful reply of either with nothing missing. Members stock did
/// report are never changed.
pub fn fill_camera_settings_line(line: &str) -> Option<String> {
    let mut v: Value = serde_json::from_str(line.trim_end_matches(['\r', '\n'])).ok()?;
    if v.get("code").and_then(Value::as_i64) != Some(0) {
        return None;
    }
    let added = match v.get("method").and_then(Value::as_str) {
        Some("get_device_state") => fill_center(v.get_mut("result")?.get_mut("setting")?.as_object_mut()?),
        Some("get_setting") => {
            let result = v.get_mut("result")?.as_object_mut()?;
            let mut added = fill_center(result);
            for (name, value) in camera_settings() {
                if !result.contains_key(name) {
                    result.insert(name.to_owned(), value);
                    added = true;
                }
            }
            // without a camera stock reports this range as [0, 1000000]; with one it is [30, 1000000]
            if let Some(r) = result.get_mut("isp_range_exp_us_scenery").filter(|r| **r == json!([0, 1_000_000])) {
                *r = json!([30, 1_000_000]);
                added = true;
            }
            added
        }
        _ => return None,
    };
    if added { serde_json::to_string(&v).ok() } else { None }
}

/// The line to deliver in place of a stock reply that carries `stack_lenhance` under the hand-over: stock is not told of the setting
/// (`route.rs`), so `freestar-optics` has it. None for any other line, or while the daemon does not answer.
pub(crate) fn lp_line(line: &str, optics: &Path) -> Option<String> {
    if !line.contains("\"stack_lenhance\"") {
        return None;
    }
    let mut v: Value = serde_json::from_str(line.trim_end_matches(['\r', '\n'])).ok()?;
    let at = match v.get("method").and_then(Value::as_str) {
        Some("get_setting") => "/result/stack_lenhance",
        Some("get_device_state") => "/result/setting/stack_lenhance",
        _ => return None,
    };
    let member = v.pointer_mut(at)?;
    let ask = call(optics, "get_setting", &json!({}), Duration::from_secs(1)).ok().filter(|r| r["code"] == 0)?;
    *member = json!(ask["result"]["stack_lenhance"].as_bool()?);
    serde_json::to_string(&v).ok()
}

/// The line to deliver in place of stock's `get_setting` or `get_device_state` reply under the hand-over: the "Seestar Alpaca" switch is
/// `freestar-alpaca`'s, and stock is not told of it. None for any other line, or while the daemon does not answer.
pub(crate) fn alpaca_line(line: &str, alpaca: &Path) -> Option<String> {
    setting_line(line, alpaca, "alpaca_enable")
}

/// The same for the "Interface mode" switch, which is `freestar-usbnet`'s.
pub(crate) fn usb_line(line: &str, usb: &Path) -> Option<String> {
    setting_line(line, usb, "typec_mode")
}

/// `line` with the setting `key` as the daemon on `socket` holds it.
fn setting_line(line: &str, socket: &Path, key: &str) -> Option<String> {
    if !line.contains("\"get_setting\"") && !line.contains("\"get_device_state\"") {
        return None;
    }
    let mut v: Value = serde_json::from_str(line.trim_end_matches(['\r', '\n'])).ok()?;
    let at = match v.get("method").and_then(Value::as_str) {
        Some("get_setting") => "/result",
        Some("get_device_state") => "/result/setting",
        _ => return None,
    };
    let setting = v.pointer_mut(at)?.as_object_mut()?;
    let ask = call(socket, "get_setting", &json!({}), Duration::from_secs(1)).ok().filter(|r| r["code"] == 0)?;
    let value = ask["result"].get(key)?.clone();
    setting.insert(key.into(), value);
    serde_json::to_string(&v).ok()
}

/// Between the steps of a stack start or a plan the camera is free: tell `freestar-alpaca` to keep off it for a little longer.
pub(crate) fn hold_alpaca(hub: &crate::events::Hub, alpaca: &Path) {
    if [&hub.initializing, &hub.goto_running, &hub.plan_running, &hub.polar_running].iter().any(|f| f.load(Ordering::SeqCst)) {
        let _ = call(alpaca, "hold", &json!({}), Duration::from_secs(1));
    }
}

/// The answers to a camera-taking request while an Alpaca client is exposing: busy, before anything stops the view or waits on the
/// camera. None lets it go on, as it does when the daemon does not answer.
pub(crate) fn alpaca_busy(alpaca: &Path, items: &[(PathBuf, Value)], prelude: &[(PathBuf, Value)]) -> Option<Vec<String>> {
    let takes = !prelude.is_empty() || items.iter().any(|(_, r)| matches!(r["method"].as_str(), Some("iscope_start_view" | "start_polar_align" | "set_view_plan" | "set_wheel_position" | "move_focuser")));
    if !takes || call(alpaca, "get_setting", &json!({}), Duration::from_secs(1)).ok()?["result"]["exposing"] != true {
        return None;
    }
    Some(items.iter().filter_map(|(_, r)| crate::goto::answer(r, json!({"code": 268, "error": "operation is in progress"}))).flatten().collect())
}

/// The line to deliver in place of stock's `get_device_state` reply under the hand-over, whose `focuser` member stock cannot fill: it has
/// no focuser. None for any other line, or while `freestar-optics` does not answer.
pub(crate) fn focuser_line(line: &str, optics: &Path) -> Option<String> {
    let mut v: Value = serde_json::from_str(line.trim_end_matches(['\r', '\n'])).ok()?;
    if v.get("method").and_then(Value::as_str) != Some("get_device_state") || v.get("code").and_then(Value::as_i64) != Some(0) {
        return None;
    }
    let member = v.get_mut("result")?.get_mut("focuser")?;
    let ask = |method: &str| call(optics, method, &json!({}), Duration::from_secs(1)).ok().filter(|r| r["code"] == 0).map(|r| r["result"].clone());
    let state = ask("get_focuser_state")?;
    *member = json!({"state": state["state"], "max_step": state["max_step_range"], "step": ask("get_focuser_position")?});
    serde_json::to_string(&v).ok()
}

/// The line to deliver in place of stock's `get_device_state` reply whose `mount.equ_mode` differs from the guider's (D95). The guider
/// is asked only for such a reply; stock's line stays when it does not say.
pub fn mount_mode_line(line: &str, equatorial: impl FnOnce() -> Option<bool>) -> Option<String> {
    let mut v: Value = serde_json::from_str(line.trim_end_matches(['\r', '\n'])).ok()?;
    if v.get("method").and_then(Value::as_str) != Some("get_device_state") || v.get("code").and_then(Value::as_i64) != Some(0) {
        return None;
    }
    let mode = v.get_mut("result")?.get_mut("mount")?.get_mut("equ_mode")?;
    let ours = Value::Bool(equatorial()?);
    if *mode == ours {
        return None;
    }
    *mode = ours;
    serde_json::to_string(&v).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn device_states_focuser_is_the_optics_daemons() {
        let sock = std::env::temp_dir().join(format!("fs-focuser-line-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Write};
            for c in l.incoming().flatten() {
                let mut line = String::new();
                let _ = BufReader::new(&c).read_line(&mut line);
                let q: Value = serde_json::from_str(line.trim()).unwrap();
                let result = if q["method"] == "get_focuser_state" { json!({"state": "idle", "max_step_range": 2600}) } else { json!(1563) };
                writeln!(&c, "{}", json!({"code": 0, "result": result})).unwrap();
            }
        });
        let line = r#"{"method":"get_device_state","code":0,"id":1,"result":{"focuser":{"state":"close"},"mount":{}}}"#;
        let v: Value = serde_json::from_str(&focuser_line(line, &sock).unwrap()).unwrap();
        assert_eq!(v["result"]["focuser"], json!({"state": "idle", "max_step": 2600, "step": 1563}));
        assert_eq!(focuser_line(r#"{"method":"get_view_state","code":0,"result":{}}"#, &sock), None);
        assert_eq!(focuser_line(line, Path::new("/nonexistent.sock")), None);
    }

    #[test]
    fn a_batch_refused_as_busy_is_answered_as_one_array() {
        let replies = vec![r#"{"id":1}"#.to_string(), r#"{"id":2}"#.to_string()];
        assert_eq!(as_sent(true, replies.clone()), vec![r#"[{"id":1},{"id":2}]"#.to_string()]);
        assert_eq!(as_sent(false, replies.clone()), replies);
    }

    #[test]
    fn the_apps_camera_starts_answer_busy_while_an_alpaca_exposure_runs() {
        let sock = std::env::temp_dir().join(format!("fs-alpaca-busy-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let exposing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let now = exposing.clone();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                writeln!(&c, r#"{{"code":0,"result":{{"alpaca_enable":true,"exposing":{}}}}}"#, now.load(std::sync::atomic::Ordering::SeqCst)).unwrap();
            }
        });
        let item = |m: &str| vec![(PathBuf::from("/x"), json!({"id": 5, "method": m}))];
        for (method, prelude) in [("iscope_start_view", vec![]), ("start_polar_align", vec![]), ("set_view_plan", vec![]), ("iscope_start_stack", item("iscope_stop_view"))] {
            let lines = alpaca_busy(&sock, &item(method), &prelude).unwrap_or_else(|| panic!("{method}"));
            let v: Value = serde_json::from_str(&lines[0]).unwrap();
            assert_eq!((v["id"].clone(), v["method"].clone(), v["code"].clone()), (json!(5), json!(method), json!(268)), "{method}");
        }
        assert_eq!(alpaca_busy(&sock, &item("iscope_stop_view"), &[]), None);
        for method in ["set_wheel_position", "move_focuser"] {
            assert!(alpaca_busy(&sock, &item(method), &[]).is_some(), "{method} would change what is being exposed");
        }
        exposing.store(false, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(alpaca_busy(&sock, &item("iscope_start_view"), &[]), None);
        assert_eq!(alpaca_busy(Path::new("/nonexistent.sock"), &item("iscope_start_view"), &[]), None);
    }

    #[test]
    fn alpaca_is_told_to_hold_off_only_while_the_front_uses_the_camera() {
        let sock = std::env::temp_dir().join(format!("fs-alpaca-hold-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&c).read_line(&mut line).unwrap();
                let v: Value = serde_json::from_str(line.trim()).unwrap();
                tx.send(v["method"].as_str().unwrap().to_string()).unwrap();
                writeln!(&c, r#"{{"code":0}}"#).unwrap();
            }
        });
        let hub = crate::events::Hub::default();
        hold_alpaca(&hub, &sock);
        assert!(rx.try_recv().is_err(), "nothing runs");
        hub.plan_running.store(true, std::sync::atomic::Ordering::SeqCst);
        hold_alpaca(&hub, &sock);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "hold");
    }

    #[test]
    fn stocks_alpaca_switch_is_replaced_by_the_alpaca_daemons() {
        let sock = std::env::temp_dir().join(format!("fs-alpaca-line-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Write};
            for c in l.incoming().flatten() {
                let _ = BufReader::new(&c).read_line(&mut String::new());
                writeln!(&c, r#"{{"code":0,"result":{{"alpaca_enable":true}}}}"#).unwrap();
            }
        });
        for (line, at) in [
            (r#"{"method":"get_setting","code":0,"result":{"alpaca_enable":false}}"#, "/result/alpaca_enable"),
            (r#"{"method":"get_device_state","code":0,"result":{"setting":{"alpaca_enable":false}}}"#, "/result/setting/alpaca_enable"),
        ] {
            let v: Value = serde_json::from_str(&alpaca_line(line, &sock).unwrap()).unwrap();
            assert_eq!(v.pointer(at), Some(&json!(true)));
        }
        // stock leaves it out when it cannot tell; ours can
        let v: Value = serde_json::from_str(&alpaca_line(r#"{"method":"get_setting","code":0,"result":{}}"#, &sock).unwrap()).unwrap();
        assert_eq!(v["result"]["alpaca_enable"], json!(true));
        assert_eq!(alpaca_line(r#"{"method":"get_view_state","code":0,"result":{}}"#, &sock), None);
        assert_eq!(alpaca_line(r#"{"method":"get_setting","code":0,"result":{}}"#, Path::new("/nonexistent.sock")), None);
        assert_eq!(usb_line(r#"{"method":"get_setting","code":0,"result":{}}"#, Path::new("/nonexistent.sock")), None);
    }

    #[test]
    fn stocks_light_pollution_setting_is_replaced_by_the_optics_daemons() {
        let sock = std::env::temp_dir().join(format!("fs-lp-line-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Write};
            for c in l.incoming().flatten() {
                let _ = BufReader::new(&c).read_line(&mut String::new());
                writeln!(&c, r#"{{"code":0,"result":{{"stack_lenhance":true}}}}"#).unwrap();
            }
        });
        for (line, at) in [
            (r#"{"method":"get_setting","code":0,"result":{"stack_lenhance":false}}"#, "/result/stack_lenhance"),
            (r#"{"method":"get_device_state","code":0,"result":{"setting":{"stack_lenhance":false}}}"#, "/result/setting/stack_lenhance"),
        ] {
            let v: Value = serde_json::from_str(&lp_line(line, &sock).unwrap()).unwrap();
            assert_eq!(v.pointer(at), Some(&json!(true)));
        }
        assert_eq!(lp_line(r#"{"method":"get_setting","code":0,"result":{}}"#, &sock), None);
        assert_eq!(lp_line(r#"{"method":"get_setting","code":0,"result":{"stack_lenhance":false}}"#, Path::new("/nonexistent.sock")), None);
    }

    #[test]
    fn device_states_mount_mode_is_the_guiders() {
        let line = r#"{"method":"get_device_state","code":0,"id":1,"result":{"mount":{"equ_mode":false,"close":true}}}"#;
        let got: serde_json::Value = serde_json::from_str(&super::mount_mode_line(line, || Some(true)).expect("changed")).unwrap();
        assert_eq!(got["result"]["mount"], serde_json::json!({"equ_mode": true, "close": true}));
        assert!(super::mount_mode_line(line, || Some(false)).is_none(), "it already says so");
        assert!(super::mount_mode_line(line, || None).is_none(), "a guider that does not say leaves it");
        for other in [r#"{"method":"get_view_state","code":0,"result":{}}"#, r#"{"method":"get_device_state","code":207,"result":{}}"#] {
            assert!(super::mount_mode_line(other, || panic!("the guider is not asked")).is_none());
        }
    }

    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn a_call_that_saves_a_stack_is_waited_for_longer_than_other_calls() {
        // on the unit a save (sharpening, 12 MB, the pictures) takes longer than the ordinary wait, and a timeout is a 207 to the app
        let path = std::env::temp_dir().join(format!("freestar-front-slow-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            for s in listener.incoming().take(3) {
                std::thread::spawn(move || {
                    let mut s = s.unwrap();
                    let mut line = String::new();
                    BufReader::new(&s).read_line(&mut line).unwrap();
                    std::thread::sleep(Duration::from_millis(300));
                    let _ = writeln!(s, "{{\"code\":0}}");
                });
            }
        });
        let short = Duration::from_millis(50);
        for method in ["iscope_stop_stack", "save_stack"] {
            assert_eq!(call(&path, method, &json!({}), short), Ok(json!({"code": 0})), "{method}");
        }
        assert_eq!(call(&path, "get_stack_state", &json!({}), short), Err(BackendError::Timeout));
        std::fs::remove_file(&path).unwrap();
    }
}
