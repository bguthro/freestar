//! The view methods behind a function the front calls: `iscope_start_view`, `iscope_stop_view`, `get_view_state`.
//!
//! The frame source is a closure that opens the camera stream, so tests run on a fake. A running view has one thread that
//! reads frames, turns them to stock's orientation and broadcasts them.

use super::hub::{Frame, Hub};
use super::state::{View, MODE_STAR};
use crate::error::CaptureError;
use crate::frame::{rotate_cw, RawFrame};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Reads the next frame; an error ends the view.
pub type Source = Box<dyn FnMut() -> Result<RawFrame, CaptureError> + Send>;
/// Opens the camera stream for a view.
pub type Opener = Box<dyn Fn() -> Result<Source, CaptureError> + Send + Sync>;

pub struct ViewService {
    hub: Arc<Hub>,
    view: Arc<Mutex<View>>,
    open: Opener,
    clock: Instant,
    worker: Mutex<Option<(Arc<AtomicBool>, std::thread::JoinHandle<()>)>>,
    /// Events with no request to ride on (a camera failure); `poll_events` hands them out once.
    pending: Arc<Mutex<Vec<Value>>>,
}

impl ViewService {
    pub fn new(hub: Arc<Hub>, open: Opener) -> ViewService {
        ViewService { hub, view: Arc::new(Mutex::new(View::default())), open, clock: Instant::now(), worker: Mutex::new(None), pending: Arc::default() }
    }

    fn now_ms(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    /// Answers one method: the reply object, with the events it caused under `events` for the caller to broadcast.
    pub fn call(&self, method: &str, params: &Value, id: u64) -> Value {
        let (result, code, events): (Value, i64, Vec<Value>) = match method {
            "iscope_start_view" => match self.start(params) {
                Ok(ev) => (json!(0), 0, ev),
                Err((_, code)) => (Value::Null, code, vec![]),
            },
            "iscope_stop_view" => (json!(0), 0, self.stop()),
            "poll_events" => (json!(std::mem::take(&mut *self.pending.lock().unwrap())), 0, vec![]),
            "get_view_state" => (self.view.lock().unwrap().json(self.now_ms()), 0, vec![]),
            _ => (Value::Null, 103, vec![]),
        };
        let mut r = json!({"jsonrpc": "2.0", "method": method, "code": code, "id": id, "events": events});
        if code == 0 {
            r["result"] = result;
        } else {
            r["error"] = json!(match code {
                103 => "method not found",
                _ => "fail to operate",
            });
        }
        r
    }

    fn start(&self, params: &Value) -> Result<Vec<Value>, (&'static str, i64)> {
        let mode = params.get("mode").and_then(Value::as_str).unwrap_or(MODE_STAR);
        if mode != MODE_STAR {
            return Err(("unsupported_mode", 207));
        }
        let mut guard = self.view.lock().unwrap();
        // stock answers success to a start of the view that is already running
        if guard.is_working() {
            return Ok(vec![]);
        }
        let mut source = (self.open)().map_err(|_| ("camera_unavailable", 207))?;
        let events = guard.start(self.now_ms()).ok_or(("already_working", 203))?;
        drop(guard);
        let stop = Arc::new(AtomicBool::new(false));
        let (hub, view, flag, pending) = (self.hub.clone(), self.view.clone(), stop.clone(), self.pending.clone());
        let clock = self.clock;
        let handle = std::thread::spawn(move || {
            while !flag.load(Ordering::SeqCst) {
                let Ok(raw) = source() else {
                    if !flag.load(Ordering::SeqCst) {
                        let events = view.lock().unwrap().fail(clock.elapsed().as_millis() as u64);
                        pending.lock().unwrap().extend(events);
                    }
                    break;
                };
                let turned = rotate_cw(&raw);
                hub.broadcast(Arc::new(Frame { width: turned.width as u16, height: turned.height as u16, words: turned.data }));
                view.lock().unwrap().frame(clock.elapsed().as_millis() as u64);
            }
        });
        *self.worker.lock().unwrap() = Some((stop, handle));
        Ok(events)
    }

    fn stop(&self) -> Vec<Value> {
        let worker = self.worker.lock().unwrap().take();
        if let Some((flag, handle)) = worker {
            flag.store(true, Ordering::SeqCst);
            let _ = handle.join();
        }
        self.view.lock().unwrap().stop(self.now_ms())
    }

    /// Stops a running view (for shutdown).
    pub fn shutdown(&self) {
        self.stop();
    }
}

/// Serves the control socket: one JSON request line per connection (`{"id","method","params"}`), one JSON reply line.
#[cfg(unix)]
pub fn serve_control(listener: &std::os::unix::net::UnixListener, svc: &ViewService, stop: &AtomicBool) {
    use std::io::{BufRead, BufReader, Read, Write};
    let _ = listener.set_nonblocking(true);
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((mut s, _)) => {
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                let mut line = String::new();
                let ok = s.try_clone().ok().map(|c| BufReader::new(c.take(4096)).read_line(&mut line).is_ok()).unwrap_or(false);
                let reply = match serde_json::from_str::<Value>(line.trim()) {
                    Ok(v) if ok => {
                        let method = v.get("method").and_then(Value::as_str).unwrap_or("");
                        svc.call(method, v.get("params").unwrap_or(&Value::Null), v.get("id").and_then(Value::as_u64).unwrap_or(0))
                    }
                    _ => json!({"jsonrpc": "2.0", "error": "bad request", "code": 100}),
                };
                let _ = writeln!(s, "{reply}");
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{SENSOR_HEIGHT, SENSOR_WIDTH};

    fn fake_open() -> Opener {
        Box::new(|| {
            let mut n = 0u16;
            let source: Source = Box::new(move || {
                n += 1;
                std::thread::sleep(std::time::Duration::from_millis(5));
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![n; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize] })
            });
            Ok(source)
        })
    }

    #[test]
    fn start_streams_frames_in_stocks_orientation_and_stop_ends_it() {
        let hub = Arc::new(Hub::default());
        let rx = hub.subscribe();
        let svc = ViewService::new(hub.clone(), fake_open());
        let r = svc.call("iscope_start_view", &json!({"mode": "star"}), 7);
        assert_eq!((r["code"].as_i64(), r["result"].as_i64(), r["id"].as_u64()), (Some(0), Some(0), Some(7)));
        assert_eq!(r["events"].as_array().unwrap().len(), 2);
        let f = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!((f.width, f.height), (1080, 1920), "the sensor frame is turned to stock's portrait shape");
        assert_eq!(svc.call("get_view_state", &json!({}), 8)["result"]["View"]["state"], "working");
        let r = svc.call("iscope_stop_view", &json!({}), 9);
        assert_eq!(r["events"].as_array().unwrap().len(), 3);
        assert_eq!(svc.call("get_view_state", &json!({}), 10)["result"]["View"]["state"], "cancel");
        let _ = rx.try_iter().count(); // frames queued before the stop
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(rx.try_iter().count(), 0, "no frames after the stop");
    }

    #[test]
    fn a_second_start_unknown_modes_and_unknown_methods_are_refused() {
        let svc = ViewService::new(Arc::new(Hub::default()), fake_open());
        assert_eq!(svc.call("iscope_start_view", &json!({"mode": "moon"}), 1)["code"], 207);
        assert_eq!(svc.call("iscope_start_view", &json!({"mode": "star"}), 2)["code"], 0);
        // stock answers success to a start of the view that is already running
        let again = svc.call("iscope_start_view", &json!({"mode": "star"}), 3);
        assert_eq!((again["code"].clone(), again["events"].clone()), (json!(0), json!([])), "{again}");
        assert_eq!(svc.call("nope", &json!({}), 4)["code"], 103);
        svc.shutdown();
    }

    #[test]
    fn a_camera_that_dies_mid_view_fails_the_view_and_the_event_is_polled_once() {
        let open: Opener = Box::new(move || {
            let mut left = 2;
            Ok(Box::new(move || {
                if left == 0 {
                    return Err(CaptureError::NoNode);
                }
                left -= 1;
                Ok(RawFrame { width: 1920, height: 1080, data: vec![500; 1920 * 1080] })
            }))
        });
        let svc = ViewService::new(Arc::new(Hub::default()), open);
        assert_eq!(svc.call("iscope_start_view", &json!({}), 1)["code"], 0);
        let t = Instant::now();
        while svc.call("get_view_state", &json!({}), 2)["result"]["View"]["state"] != "fail" {
            assert!(t.elapsed().as_secs() < 20, "the view never failed");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let ev = svc.call("poll_events", &json!({}), 3)["result"].clone();
        assert_eq!(ev.as_array().unwrap().iter().map(|e| e["state"].clone()).collect::<Vec<_>>(), vec![json!("fail"), json!("fail")]);
        assert_eq!(svc.call("poll_events", &json!({}), 4)["result"], json!([]));
        assert_eq!(svc.call("iscope_start_view", &json!({}), 5)["code"], 0, "a failed view can be started again");
        svc.shutdown();
    }

    #[test]
    fn a_camera_that_will_not_open_is_an_error_and_leaves_no_view() {
        let svc = ViewService::new(Arc::new(Hub::default()), Box::new(|| Err(CaptureError::NoNode)));
        assert_eq!(svc.call("iscope_start_view", &json!({}), 1)["code"], 207);
        assert_eq!(svc.call("get_view_state", &json!({}), 2)["result"], json!({}));
    }
}
