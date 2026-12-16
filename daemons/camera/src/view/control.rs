//! The view methods behind a function the front calls: `iscope_start_view`, `iscope_stop_view`, `get_view_state`.
//! A star view feeds the image socket; a scenery view feeds the video stream.
//!
//! The frame source is a closure that opens the camera stream, so tests run on a fake. A running view has one thread that
//! reads frames, turns them to stock's orientation and broadcasts them.

use super::colour::{balance, develop, Picture};
use super::encode::{EncodeError, Encoder};
use super::expose::AutoExposure;
use super::hub::{Frame, Hub};
use super::state::{View, MODE_SCENERY, MODE_STAR};
use super::video::VideoHub;
use crate::error::CaptureError;
use crate::frame::{rotate_cw, RawFrame};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Reads the next frame, first changing the exposure (us) and gain when asked; an error ends the view.
pub type Source = Box<dyn FnMut(Option<(u64, u32)>) -> Result<RawFrame, CaptureError> + Send>;
/// Opens the camera stream for a view of the given mode.
pub type Opener = Box<dyn Fn(&str) -> Result<Source, CaptureError> + Send + Sync>;
/// Makes an encoder for a picture of the given width and height.
pub type EncoderFactory = Box<dyn Fn(u32, u32) -> Result<Box<dyn Encoder>, EncodeError> + Send + Sync>;

/// The scenery stream's size (portrait) and pace. Full size (1080x1920) does not fit ten pictures a second on this unit.
const SCENERY: (u32, u32) = (720, 1280);
const PICTURE_EVERY: Duration = Duration::from_millis(100);
/// The sensor black pedestal in a 16-bit frame (`sensor::BLACK_DEFAULT` x 16).
const BLACK: u16 = 480;
/// The exposure (us) and gain a scenery view starts from.
pub const SCENERY_START: (u64, u32) = (20_000, 28);

pub struct ViewService {
    hub: Arc<Hub>,
    view: Arc<Mutex<View>>,
    open: Opener,
    video: Arc<VideoHub>,
    encoder: EncoderFactory,
    clock: Instant,
    worker: Mutex<Option<(Arc<AtomicBool>, std::thread::JoinHandle<()>)>>,
    /// Events with no request to ride on (a camera failure); `poll_events` hands them out once.
    pending: Arc<Mutex<Vec<Value>>>,
}

impl ViewService {
    pub fn new(hub: Arc<Hub>, open: Opener, video: Arc<VideoHub>, encoder: EncoderFactory) -> ViewService {
        let view = Arc::new(Mutex::new(View::default()));
        ViewService { hub, view, open, video, encoder, clock: Instant::now(), worker: Mutex::new(None), pending: Arc::default() }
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
        let mode = match params.get("mode").and_then(Value::as_str).unwrap_or(MODE_STAR) {
            MODE_STAR => MODE_STAR,
            MODE_SCENERY => MODE_SCENERY,
            _ => return Err(("unsupported_mode", 207)),
        };
        let (working, running) = {
            let v = self.view.lock().unwrap();
            (v.is_working(), v.mode())
        };
        // stock answers success to a start of the view that is already running
        if working && running == mode {
            return Ok(vec![]);
        }
        let mut events = if working { self.stop() } else { vec![] };
        let encoder = match mode {
            MODE_SCENERY => Some((self.encoder)(SCENERY.0, SCENERY.1).map_err(|_| ("encoder_unavailable", 207))?),
            _ => None,
        };
        let source = (self.open)(mode).map_err(|_| ("camera_unavailable", 207))?;
        let started = {
            let mut v = self.view.lock().unwrap();
            match mode {
                MODE_SCENERY => v.start_scenery(self.now_ms(), 0, SCENERY_START.0 as f64 / 1000.0),
                _ => v.start(self.now_ms()),
            }
        };
        events.extend(started.ok_or(("already_working", 203))?);
        let stop = Arc::new(AtomicBool::new(false));
        let worker = Worker { flag: stop.clone(), view: self.view.clone(), pending: self.pending.clone(), video: self.video.clone(), clock: self.clock };
        let hub = self.hub.clone();
        let handle = std::thread::spawn(move || match encoder {
            Some(encoder) => worker.scenery(source, encoder),
            None => worker.star(source, &hub),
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
        self.video.clear();
        self.view.lock().unwrap().stop(self.now_ms())
    }

    /// Stops a running view (for shutdown).
    pub fn shutdown(&self) {
        self.stop();
    }
}

/// What the thread of a running view needs.
struct Worker {
    flag: Arc<AtomicBool>,
    view: Arc<Mutex<View>>,
    pending: Arc<Mutex<Vec<Value>>>,
    video: Arc<VideoHub>,
    clock: Instant,
}

impl Worker {
    fn now_ms(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    /// The camera or the encoder failed: the view fails, unless it was being stopped anyway.
    fn failed(&self) {
        if !self.flag.load(Ordering::SeqCst) {
            let events = self.view.lock().unwrap().fail(self.now_ms());
            self.pending.lock().unwrap().extend(events);
            self.video.clear();
        }
    }

    fn star(&self, mut source: Source, hub: &Hub) {
        while !self.flag.load(Ordering::SeqCst) {
            let Ok(raw) = source(None) else { return self.failed() };
            let turned = rotate_cw(&raw);
            hub.broadcast(Arc::new(Frame { width: turned.width as u16, height: turned.height as u16, words: turned.data }));
            self.view.lock().unwrap().frame(self.now_ms());
        }
    }

    /// Ten pictures a second from the newest frames. The encoder has a thread of its own, so capture and colour work run
    /// beside it; at most one picture waits for it, and the two buffers go round.
    fn scenery(&self, mut source: Source, mut encoder: Box<dyn Encoder>) {
        let (to_encoder, pictures) = sync_channel::<(Vec<u8>, u64)>(1);
        let (give_back, spare) = channel::<Vec<u8>>();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                for (i420, pts_ms) in pictures {
                    let Ok(unit) = encoder.encode(&i420, pts_ms, false) else { break };
                    self.video.publish(unit);
                    self.view.lock().unwrap().frame(self.now_ms());
                    let _ = give_back.send(i420);
                }
                // dropping `pictures` here is how the capture side learns that the encoder gave up
            });
            let mut picture = Picture::default();
            let mut white_balance = (1.8, 1.6);
            let mut exposure = AutoExposure::new(SCENERY_START.0, SCENERY_START.1);
            let mut change = None;
            let started = Instant::now();
            let mut due = started;
            while !self.flag.load(Ordering::SeqCst) {
                let Ok(raw) = source(change.take()) else { return self.failed() };
                let now = Instant::now();
                // a little early is on time: the camera paces the frames too
                if now + Duration::from_millis(15) < due {
                    continue;
                }
                due = (due + PICTURE_EVERY).max(now);
                if let Ok(buffer) = spare.try_recv() {
                    picture.i420 = buffer;
                }
                develop(&raw, BLACK, white_balance, SCENERY, &mut picture);
                white_balance = balance(white_balance, picture.channels);
                change = exposure.update(picture.mean_luma);
                if let Some((exposure_us, _)) = change {
                    self.view.lock().unwrap().set_exposure(exposure_us as f64 / 1000.0);
                }
                let pts_ms = started.elapsed().as_millis() as u64;
                if to_encoder.send((std::mem::take(&mut picture.i420), pts_ms)).is_err() {
                    return self.failed();
                }
            }
            drop(to_encoder);
        })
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
    use crate::view::encode::check_size;
    use crate::view::video::AccessUnit;
    use crate::frame::{SENSOR_HEIGHT, SENSOR_WIDTH};

    fn fake_open() -> Opener {
        Box::new(|_| {
            let mut n = 0u16;
            let source: Source = Box::new(move |_| {
                n += 1;
                std::thread::sleep(std::time::Duration::from_millis(5));
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![n; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize] })
            });
            Ok(source)
        })
    }

    struct Fake(u32, u32);

    impl Encoder for Fake {
        fn encode(&mut self, i420: &[u8], pts_ms: u64, _key: bool) -> Result<AccessUnit, EncodeError> {
            check_size(self.0, self.1, i420)?;
            Ok(AccessUnit { data: vec![0, 0, 1, 0x65], key: true, pts_ms })
        }
    }

    fn encoders() -> EncoderFactory {
        Box::new(|w, h| Ok(Box::new(Fake(w, h))))
    }

    fn service(hub: Arc<Hub>, open: Opener) -> ViewService {
        ViewService::new(hub, open, Arc::new(VideoHub::default()), encoders())
    }

    fn names(reply: &Value) -> Vec<String> {
        reply["events"].as_array().unwrap().iter().map(|e| format!("{} {} {}", e["Event"], e["state"], e["mode"]).replace('"', "")).collect()
    }

    #[test]
    fn scenery_start_sends_stocks_events_and_encodes_portrait_pictures() {
        let video = Arc::new(VideoHub::default());
        let rx = video.subscribe();
        let svc = ViewService::new(Arc::new(Hub::default()), fake_open(), video, encoders());
        let r = svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        assert_eq!(r["code"], 0, "{r}");
        assert_eq!(names(&r), ["View working scenery", "RTSP working null"]);
        let (view, rtsp) = (&r["events"][0], &r["events"][1]);
        assert_eq!((view["cam_id"].clone(), view["port"].clone(), view["manual_exp"].clone(), view["exp_ms"].clone()), (json!(0), json!(4700), json!(false), json!(20.0)));
        assert_eq!(view["timelapse"], json!({"enable": false, "delay_sec": 1.0, "src_dura_min": -1}));
        assert_eq!((rtsp["port"].clone(), rtsp["roi_index"].clone(), rtsp["route"].clone()), (json!(4554), json!(0), json!(["View"])));
        // the fake encoder refuses any other size than the one it was made for
        let a = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        let b = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert!(b.pts_ms >= a.pts_ms + 80, "paced to 10 a second: {} {}", a.pts_ms, b.pts_ms);
        let state = svc.call("get_view_state", &json!({}), 2)["result"]["View"].clone();
        assert_eq!((state["state"].clone(), state["mode"].clone(), state["stage"].clone()), (json!("working"), json!("scenery"), json!("RTSP")));
        assert_eq!((state["RTSP"]["state"].clone(), state["RTSP"]["port"].clone(), state["RTSP"]["roi_index"].clone()), (json!("working"), json!(4554), json!(0)));
        let r = svc.call("iscope_stop_view", &json!({}), 3);
        assert_eq!(names(&r), ["RTSP cancel null", "View cancel scenery", "View cancel none"]);
        let _ = rx.try_iter().count();
        assert!(rx.recv().is_err(), "the stream's subscribers are closed");
        let state = svc.call("get_view_state", &json!({}), 4)["result"]["View"].clone();
        assert_eq!((state["state"].clone(), state["mode"].clone(), state["RTSP"]["state"].clone()), (json!("cancel"), json!("none"), json!("cancel")));
    }

    #[test]
    fn a_dark_scene_lengthens_the_exposure_and_the_state_says_so() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let open: Opener = Box::new(move |_| {
            let seen = seen.clone();
            Ok(Box::new(move |set| {
                seen.lock().unwrap().extend(set);
                std::thread::sleep(std::time::Duration::from_millis(20));
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![BLACK; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize] })
            }))
        });
        let svc = service(Arc::new(Hub::default()), open);
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        let t = Instant::now();
        while asked.lock().unwrap().is_empty() {
            assert!(t.elapsed().as_secs() < 30, "the exposure never changed");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let (exposure_us, _) = asked.lock().unwrap()[0];
        assert!(exposure_us > 20_000, "{exposure_us}");
        let exp_ms = svc.call("get_view_state", &json!({}), 2)["result"]["View"]["exp_ms"].as_f64().unwrap();
        assert!(exp_ms > 20.0, "{exp_ms}");
        svc.shutdown();
    }

    struct Slow(Fake);

    impl Encoder for Slow {
        fn encode(&mut self, i420: &[u8], pts_ms: u64, key: bool) -> Result<AccessUnit, EncodeError> {
            std::thread::sleep(std::time::Duration::from_millis(300));
            self.0.encode(i420, pts_ms, key)
        }
    }

    #[test]
    fn encoding_runs_beside_the_capture_so_the_two_do_not_add_up() {
        let open: Opener = Box::new(|_| {
            let frame = vec![0u16; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize];
            Ok(Box::new(move |_| {
                std::thread::sleep(std::time::Duration::from_millis(300));
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: frame.clone() })
            }))
        });
        let video = Arc::new(VideoHub::default());
        let rx = video.subscribe();
        let svc = ViewService::new(Arc::new(Hub::default()), open, video, Box::new(|w, h| Ok(Box::new(Slow(Fake(w, h))))));
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        let first = rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap().pts_ms;
        let tenth = (0..10).fold(0, |_, _| rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap().pts_ms);
        svc.shutdown();
        // one after the other would be at least 6000 ms; the debug build also spends over 1000 ms on colour
        assert!(tenth - first < 5500, "{} ms for ten pictures", tenth - first);
    }

    #[test]
    fn switching_modes_stops_one_view_and_starts_the_other() {
        let svc = service(Arc::new(Hub::default()), fake_open());
        svc.call("iscope_start_view", &json!({"mode": "star"}), 1);
        let r = svc.call("iscope_start_view", &json!({"mode": "scenery"}), 2);
        assert_eq!(
            names(&r),
            ["ContinuousExposure cancel null", "View cancel star", "View cancel none", "View working scenery", "RTSP working null"]
        );
        let again = svc.call("iscope_start_view", &json!({"mode": "scenery"}), 3);
        assert_eq!((again["code"].clone(), again["events"].clone()), (json!(0), json!([])));
        let r = svc.call("iscope_start_view", &json!({"mode": "star"}), 4);
        assert_eq!(names(&r)[..3], ["RTSP cancel null", "View cancel scenery", "View cancel none"]);
        svc.shutdown();
    }

    #[test]
    fn an_encoder_that_cannot_start_answers_207_and_frees_the_camera() {
        let opened = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = opened.clone();
        let open: Opener = Box::new(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Err(CaptureError::NoNode)
        });
        let svc = ViewService::new(Arc::new(Hub::default()), open, Arc::new(VideoHub::default()), Box::new(|_, _| Err(EncodeError::Open)));
        assert_eq!(svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1)["code"], 207);
        assert_eq!(opened.load(Ordering::SeqCst), 0, "the camera was never taken");
        assert_eq!(svc.call("get_view_state", &json!({}), 2)["result"], json!({}));
    }

    #[test]
    fn start_streams_frames_in_stocks_orientation_and_stop_ends_it() {
        let hub = Arc::new(Hub::default());
        let rx = hub.subscribe();
        let svc = service(hub.clone(), fake_open());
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
        let svc = service(Arc::new(Hub::default()), fake_open());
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
        let open: Opener = Box::new(move |_| {
            let mut left = 2;
            Ok(Box::new(move |_| {
                if left == 0 {
                    return Err(CaptureError::NoNode);
                }
                left -= 1;
                Ok(RawFrame { width: 1920, height: 1080, data: vec![500; 1920 * 1080] })
            }))
        });
        let svc = service(Arc::new(Hub::default()), open);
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
        let svc = service(Arc::new(Hub::default()), Box::new(|_| Err(CaptureError::NoNode)));
        assert_eq!(svc.call("iscope_start_view", &json!({}), 1)["code"], 207);
        assert_eq!(svc.call("get_view_state", &json!({}), 2)["result"], json!({}));
    }
}
