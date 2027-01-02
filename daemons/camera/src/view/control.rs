//! The view methods behind a function the front calls: `iscope_start_view`, `iscope_stop_view`, `get_view_state`.
//! A star view feeds the image socket; a scenery view feeds the video stream.
//!
//! The frame source is a closure that opens the camera stream, so tests run on a fake. A running view has one thread that
//! reads frames, turns them to stock's orientation and broadcasts them.

use super::color::{balance, develop_window, haze, Picture};
use super::encode::{EncodeError, Encoder};
use super::expose::{target, AutoExposure};
use super::focus::{sharpness, Autofocus, Focuser};
use super::photo;
use super::record::Recording;
use super::hub::{Frame, Hub};
use super::manual::Controls;
use super::state::{View, MODE_SCENERY, MODE_SOLAR_SYS, MODE_STAR};
use super::video::VideoHub;
use crate::error::CaptureError;
use crate::frame::{rotate_cw, RawFrame, SENSOR_HEIGHT, SENSOR_WIDTH};
use freestar_events::stack::{auto_focus, AutoFocus};
use freestar_events::view as ev;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::mpsc::{channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Reads the next frame, first changing the exposure (us) and gain when asked; an error ends the view.
pub type Source = Box<dyn FnMut(Option<(u64, u32)>) -> Result<RawFrame, CaptureError> + Send>;
/// Opens the camera stream for a view of the given mode.
pub type Opener = Box<dyn Fn(&str) -> Result<Source, CaptureError> + Send + Sync>;
/// The star view's exposure (stock's).
pub const STAR_EXPOSURE_US: u64 = 500_000;
/// The exposure (us) and sensor gain a `solar_sys` view opens at. Measured on the Moon 2026-12-18 (71 percent lit, 27 degrees up, lowest gain):
/// 10 ms clipped 6 percent of the frame, 5 ms clipped 1 percent, 2 ms peaked at 51000 of 65535, 1 ms at 15000, 0.5 ms was dark. 3 ms was the hold until
/// 2026-12-22, when it clipped a 98 percent Moon to white; 1 ms showed its detail (99th percentile about 25000). Stock's own value in this mode has not been read (its Moon view is an RTSP video with auto exposure).
pub const SOLAR_START: (u64, u32) = (1_000, 0);
/// How long `save_frame` waits for a frame of `exposure_ms`: three at the new exposure go by before the one taken (D81).
fn frame_wait(exposure_ms: Option<u64>) -> std::time::Duration {
    std::time::Duration::from_millis(20_000 + 4 * exposure_ms.unwrap_or(0))
}
/// Degrees C from the camera's temperature chip.
pub type Thermometer = Box<dyn Fn() -> Option<f64> + Send + Sync>;
/// Makes an encoder for a picture of the given width and height.
pub type EncoderFactory = Box<dyn Fn(u32, u32) -> Result<Box<dyn Encoder>, EncodeError> + Send + Sync>;

/// The scenery stream's size at zoom 0 (portrait) and its pace. Stock streams 1080 x 1920 at 30 a second; the hardware encoder
/// (`hd`) can do that, but x264 cannot on this unit, so without it the stream is 720 x 1280 at ten a second.
const SCENERY_HD: (u32, u32) = (1080, 1920);
const SCENERY_SD: (u32, u32) = (720, 1280);

/// How often a scenery picture is made.
fn picture_every(hd: bool) -> Duration {
    Duration::from_millis(if hd { 33 } else { 100 })
}

/// The shortest time between the camera's frames in a scenery view, a little under the picture pace so that a frame that comes a
/// hair early is not skipped.
pub fn camera_period_us(hd: bool) -> u64 {
    if hd {
        30_000
    } else {
        90_000
    }
}
/// The sensor black pedestal in a 16-bit frame (`sensor::BLACK_DEFAULT` x 16).
const BLACK: u16 = 480;
/// The exposure (us) and gain a scenery view starts from.
pub const SCENERY_START: (u64, u32) = (20_000, 28);

pub struct ViewService {
    hub: Arc<Hub>,
    view: Arc<Mutex<View>>,
    open: Opener,
    video: Arc<VideoHub>,
    encoder: Arc<EncoderFactory>,
    /// The encoder can make the stock-size stream (see `SCENERY_HD`).
    hd: bool,
    clock: Instant,
    worker: Mutex<Option<(Arc<AtomicBool>, std::thread::JoinHandle<()>)>>,
    focuser: Option<Arc<dyn Focuser>>,
    focus: Arc<AtomicU8>,
    /// Events with no request to ride on (a camera failure); `poll_events` hands them out once.
    pending: Arc<Mutex<Vec<Value>>>,
    /// Where the running view is noted, so that a restarted service starts it again (see `resume`).
    resume: Option<std::path::PathBuf>,
    album: Option<std::path::PathBuf>,
    zoom: Option<ZoomSetting>,
    look: Option<LookSetting>,
    /// The zoom step of a scenery view: the stored setting at its start, then what the app asks for.
    roi: Arc<AtomicU32>,
    wanted: Arc<Mutex<Wanted>>,
    controls: Arc<Mutex<Controls>>,
    thermometer: Option<Thermometer>,
    /// The zoom the app last chose, which stock would remember but cannot be told.
    chosen_zoom: Mutex<Option<u32>>,
    /// Where `save_frame` writes, for the stacking daemon to solve. Never taken from a request.
    frame_file: Option<std::path::PathBuf>,
    frame_ask: Arc<FrameAsk>,
    /// The exposure (us) a `save_frame` asked for, until the star view's loop gives it to the camera.
    solve_exposure: Arc<Mutex<Option<(u64, bool)>>>,
    /// The sensor gain the star view runs at, for the exposure changes that `save_frame` makes.
    star_gain: u32,
}

/// A star view's frame being asked for: the frames still to pass over, then whether it was written.
#[derive(Default)]
struct FrameAsk {
    state: Mutex<Option<Ask>>,
    done: std::sync::Condvar,
}

enum Ask {
    Wanted(u32),
    Done(bool),
}

impl ViewService {
    pub fn new(hub: Arc<Hub>, open: Opener, video: Arc<VideoHub>, encoder: EncoderFactory) -> ViewService {
        let view = Arc::new(Mutex::new(View::default()));
        ViewService {
            hub,
            view,
            open,
            video,
            encoder: Arc::new(encoder),
            hd: false,
            album: None,
            resume: None,
            zoom: None,
            look: None,
            roi: Arc::default(),
            wanted: Arc::default(),
            controls: Arc::default(),
            thermometer: None,
            chosen_zoom: Mutex::new(None),
            frame_file: None,
            frame_ask: Arc::default(),
            solve_exposure: Arc::default(),
            star_gain: 0,
            clock: Instant::now(),
            worker: Mutex::new(None),
            focuser: None,
            focus: Arc::default(),
            pending: Arc::default(),
        }
    }

    /// The encoder is the hardware one: the stream at zoom 0 is stock's 1080 x 1920 at 30 a second.
    pub fn with_hd(mut self, hd: bool) -> ViewService {
        self.hd = hd;
        self
    }

    /// Gives the scenery view a focuser for `start_auto_focuse` (without one, that method answers 207).
    pub fn with_focuser(mut self, focuser: Box<dyn Focuser>) -> ViewService {
        self.focuser = Some(focuser.into());
        self
    }

    /// Reads the camera's temperature chip, for `get_control_value` (without one, that method answers 207).
    pub fn with_thermometer(mut self, thermometer: Thermometer) -> ViewService {
        self.thermometer = Some(thermometer);
        self
    }

    /// Where `save_frame` writes a star view's frame (without one, that method answers 207).
    pub fn with_frame_file(mut self, file: std::path::PathBuf) -> ViewService {
        self.frame_file = Some(file);
        self
    }

    /// The sensor gain the star view runs at (what `save_frame` keeps when it changes the exposure).
    pub fn with_star_gain(mut self, gain: u32) -> ViewService {
        self.star_gain = gain;
        self
    }

    /// Writes a frame whose exposure began after this call: the one in flight may have seen the mount moving. With `exposure_ms` the
    /// frame is taken at that exposure (stock solves a goto on 2 s frames; the view's 0.5 s ones show a handful of stars in haze or
    /// moonlight), and the view goes back to its own exposure after.
    fn save_frame(&self, params: &Value) -> Result<Value, i64> {
        let asked_ms = params["exposure_ms"].as_u64().filter(|&ms| (1..=10_000).contains(&ms));
        let star = {
            let v = self.view.lock().unwrap();
            v.is_working() && (v.mode() == MODE_STAR || v.mode() == MODE_SOLAR_SYS)
        };
        if !star || self.frame_file.is_none() {
            return Err(207);
        }
        let mut state = self.frame_ask.state.lock().unwrap();
        // a new exposure reaches the sensor one or two frames late, so those frames (taken at the old one) are let go by
        let skip = if asked_ms.is_some() { 3 } else { 1 };
        // `stars`: a frame to solve, so at the star view's gain even in a Moon view, whose own shows none
        *self.solve_exposure.lock().unwrap() = asked_ms.map(|ms| (ms * 1000, params["stars"] == true));
        *state = Some(Ask::Wanted(skip));
        let (mut state, _) = self.frame_ask.done.wait_timeout_while(state, frame_wait(asked_ms), |s| matches!(s, Some(Ask::Wanted(_)))).unwrap();
        match state.take() {
            Some(Ask::Done(true)) => Ok(json!({"exposure_ms": asked_ms.unwrap_or(STAR_EXPOSURE_US / 1000)})),
            _ => Err(207),
        }
    }

    /// A file, cleared by a reboot, that holds the running view's mode while there is one.
    pub fn with_resume(mut self, file: std::path::PathBuf) -> ViewService {
        self.resume = Some(file);
        self
    }

    /// Starts the view that was running when the service last went, so the app's picture comes back and it is told (D49). Once for
    /// each start from a client: the note is taken away first, so a view that takes the service down is not started for ever.
    pub fn resume(&self) {
        let Some(file) = &self.resume else { return };
        let Some(params) = std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return };
        let _ = std::fs::remove_file(file);
        match self.start(&params) {
            Ok(events) => self.pending.lock().unwrap().extend(events),
            Err((why, code)) => eprintln!("freestar-viewd: the view was not started again: {why} ({code})"),
        }
    }

    /// Notes the view a client started (its mode and the Moon view's target, nothing else), or takes the note away.
    fn note(&self, params: Option<&Value>) {
        let Some(file) = &self.resume else { return };
        match params {
            Some(p) => {
                let mut kept = json!({});
                for key in ["mode", "target_type"] {
                    if let Some(v) = p.get(key).filter(|v| v.is_string()) {
                        kept[key] = v.clone();
                    }
                }
                let _ = std::fs::write(file, kept.to_string());
            }
            None => {
                let _ = std::fs::remove_file(file);
            }
        }
    }

    /// Where `save_image` and recordings go (without one, they answer 207).
    pub fn with_album(mut self, album: std::path::PathBuf) -> ViewService {
        self.album = Some(album);
        self
    }

    /// Reads the zoom setting stock has stored (`rtsp_roi_index`), which the app shows when it opens the view.
    pub fn with_zoom(mut self, setting: ZoomSetting) -> ViewService {
        self.zoom = Some(setting);
        self
    }

    /// Reads the stack look stock keeps (`stack` brightness, contrast, saturation, dbe_enable), which stock's stop of a view tells the app.
    pub fn with_look(mut self, look: LookSetting) -> ViewService {
        self.look = Some(look);
        self
    }

    fn solar_working(&self) -> bool {
        let v = self.view.lock().unwrap();
        v.is_working() && v.mode() == MODE_SOLAR_SYS
    }

    /// A scenery or a `solar_sys` view: both are the RTSP picture stream, which a photo and a recording are taken from.
    fn video_working(&self) -> bool {
        self.scenery_working() || self.solar_working()
    }

    fn scenery_working(&self) -> bool {
        let v = self.view.lock().unwrap();
        v.is_working() && v.mode() == MODE_SCENERY
    }

    /// The camera's temperature, when that is the control asked for: the app sends `{"name": ...}`, others `[name]`.
    fn temperature(&self, params: &Value) -> Option<f64> {
        let name = params.get("name").or_else(|| params.get(0))?;
        self.thermometer.as_ref().filter(|_| name == "temperature").and_then(|t| t())
    }

    /// The settings only a view can apply, which the front brings here: the zoom (stock refuses to store it without a view of
    /// its own), the brightness and the manual exposure.
    fn set_setting(&self, params: &Value) -> Result<(Value, Vec<Value>), i64> {
        let scenery = self.scenery_working();
        if !scenery && !self.solar_working() {
            return Err(207);
        }
        // the zoom is the picture stream's; a solar view has none
        if let Some(z) = params.get("rtsp_roi_index").and_then(Value::as_u64).filter(|_| scenery) {
            if z > 2 {
                return Err(207);
            }
            self.roi.store(z as u32, Ordering::SeqCst);
            *self.chosen_zoom.lock().unwrap() = Some(z as u32);
            return Ok((json!(0), vec![]));
        }
        let mut controls = self.controls.lock().unwrap();
        let done = controls.set(params)?;
        self.view.lock().unwrap().set_manual(controls.manual);
        Ok(done)
    }

    fn save_image(&self) -> Result<Vec<Value>, i64> {
        if !self.video_working() || self.album.is_none() {
            return Err(207);
        }
        self.wanted.lock().unwrap().photo = true;
        Ok(vec![ev::save_image("working", 0, None)])
    }

    fn start_record(&self, params: &Value) -> Result<Vec<Value>, i64> {
        let Some(album) = self.album.as_ref().filter(|_| self.video_working() && params.get("raw") != Some(&json!(true))) else {
            return Err(207);
        };
        let _ = std::fs::create_dir_all(album);
        let (free, used_percent) = photo::disk(album).ok_or(207i64)?;
        if free < photo::RESERVE {
            return Err(207);
        }
        let mut wanted = self.wanted.lock().unwrap();
        if wanted.record {
            return Err(203);
        }
        wanted.record = true;
        Ok(vec![ev::disk_space(used_percent), ev::avi_record("working", 0, Some(0), false, None)])
    }

    /// The events a focus request causes now; the view's thread does the sweep.
    fn start_focus(&self) -> Result<Vec<Value>, i64> {
        let (focusable, roi) = {
            let v = self.view.lock().unwrap();
            (v.is_working() && v.mode() == MODE_SCENERY, v.roi())
        };
        if !focusable || self.focuser.is_none() {
            return Err(207);
        }
        self.focus.compare_exchange(FOCUS_IDLE, FOCUS_WANTED, Ordering::SeqCst, Ordering::SeqCst).map_err(|_| 203i64)?;
        self.view.lock().unwrap().focus_start(self.now_ms(), focus_center(roi));
        Ok(vec![
            auto_focus(&AutoFocus { state: "working", route: Some(json!(["View"])), lapse_ms: Some(0), center_xy: Some(focus_center(roi)), ..Default::default() }),
            auto_focus(&AutoFocus { state: "start", ..Default::default() }),
        ])
    }

    fn now_ms(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    /// Answers one method: the reply object, with the events it caused under `events` for the caller to broadcast.
    pub fn call(&self, method: &str, params: &Value, id: u64) -> Value {
        let (result, code, events): (Value, i64, Vec<Value>) = match method {
            "iscope_start_view" => match self.start(params) {
                Ok(ev) => {
                    self.note(Some(params));
                    (json!(0), 0, ev)
                }
                Err((_, code)) => (Value::Null, code, vec![]),
            },
            // a named stage stops that stage alone (spec, READ) and the view runs none of its own: only no stage, or one that is no string, stops it all
            "iscope_stop_view" if params.get("stage").is_some_and(Value::is_string) => (json!(0), 0, vec![]),
            "iscope_stop_view" => {
                self.note(None);
                (json!(0), 0, self.stop_with_look())
            }
            "start_auto_focuse" => match self.start_focus() {
                Ok(ev) => (json!(0), 0, ev),
                Err(code) => (Value::Null, code, vec![]),
            },
            "stop_auto_focuse" => {
                // a sweep that has not begun is simply dropped; a running one is canceled by the view's thread
                let _ = self.focus.compare_exchange(FOCUS_RUNNING, FOCUS_STOPPING, Ordering::SeqCst, Ordering::SeqCst);
                let _ = self.focus.compare_exchange(FOCUS_WANTED, FOCUS_IDLE, Ordering::SeqCst, Ordering::SeqCst);
                (json!(0), 0, vec![])
            }
            "save_frame" => match self.save_frame(params) {
                Ok(v) => (v, 0, vec![]),
                Err(code) => (Value::Null, code, vec![]),
            },
            "save_image" => match self.save_image() {
                Ok(ev) => (json!(0), 0, ev),
                Err(code) => (Value::Null, code, vec![]),
            },
            "start_record_avi" => match self.start_record(params) {
                Ok(ev) => (json!(0), 0, ev),
                Err(code) => (Value::Null, code, vec![]),
            },
            "stop_record_avi" => {
                self.wanted.lock().unwrap().record = false;
                (json!(0), 0, vec![])
            }
            // stock has no camera to answer this from while the camera is handed over
            "get_control_value" => match self.temperature(params) {
                Some(value) => (json!({"name": "temperature", "type": "number", "value": value}), 0, vec![]),
                None => (Value::Null, 207, vec![]),
            },
            "set_setting" => match self.set_setting(params) {
                Ok((result, ev)) => (result, 0, ev),
                Err(code) => (Value::Null, code, vec![]),
            },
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
            MODE_SOLAR_SYS => MODE_SOLAR_SYS,
            _ => return Err(("unsupported_mode", 207)),
        };
        let (working, running) = {
            let v = self.view.lock().unwrap();
            (v.is_working(), v.mode())
        };
        // A target asks for a goto, which nothing here does yet: refused, so the app does not show a goto that never moves.
        // [-1, -1] is "where the scope already points".
        if params.get("target_ra_dec").is_some_and(|t| *t != json!([-1.0, -1.0]) && *t != json!([-1, -1])) {
            return Err(("goto_unsupported", 207));
        }
        // stock answers success to a start of the view that is already running
        if working && running == mode {
            return Ok(vec![]);
        }
        let mut events = if working { self.stop() } else { vec![] };
        let chosen = *self.chosen_zoom.lock().unwrap();
        // the Moon view has no zoom (stock's is at index 0)
        let roi = if mode == MODE_SOLAR_SYS { 0 } else { chosen.or_else(|| self.zoom.as_ref().and_then(|z| z())).map_or(0, |z| z.min(2)) };
        self.roi.store(roi, Ordering::SeqCst);
        let encoder = match mode {
            MODE_SCENERY | MODE_SOLAR_SYS => Some((self.encoder)(stream_size(roi, self.hd).0, stream_size(roi, self.hd).1).map_err(|_| ("encoder_unavailable", 207))?),
            _ => None,
        };
        let source = (self.open)(mode).map_err(|_| ("camera_unavailable", 207))?;
        let started = {
            let mut v = self.view.lock().unwrap();
            match mode {
                MODE_SCENERY => v.start_scenery(self.now_ms(), roi, SCENERY_START.0 as f64 / 1000.0),
                MODE_SOLAR_SYS => v.start_solar_sys(self.now_ms(), params.get("target_type").and_then(Value::as_str).unwrap_or("moon"), roi, SOLAR_START.0 as f64 / 1000.0),
                _ => v.start(self.now_ms()),
            }
        };
        events.extend(started.ok_or(("already_working", 203))?);
        let stop = Arc::new(AtomicBool::new(false));
        self.focus.store(FOCUS_IDLE, Ordering::SeqCst);
        *self.wanted.lock().unwrap() = Wanted::default();
        *self.controls.lock().unwrap() = if mode == MODE_SOLAR_SYS { Controls { now: SOLAR_START, ..Controls::default() } } else { Controls::default() };
        let worker = Worker {
            flag: stop.clone(),
            view: self.view.clone(),
            pending: self.pending.clone(),
            video: self.video.clone(),
            clock: self.clock,
            focuser: self.focuser.clone(),
            focus: self.focus.clone(),
            album: self.album.clone(),
            roi: self.roi.clone(),
            wanted: self.wanted.clone(),
            controls: self.controls.clone(),
            encoders: self.encoder.clone(),
            hd: self.hd,
            frame_file: self.frame_file.clone(),
            frame_ask: self.frame_ask.clone(),
            solve_exposure: self.solve_exposure.clone(),
            star_gain: self.star_gain,
        };
        let hub = self.hub.clone();
        let handle = std::thread::spawn(move || match encoder {
            Some(encoder) => worker.scenery(source, encoder, roi),
            None => worker.star(source, &hub),
        });
        *self.worker.lock().unwrap() = Some((stop, handle));
        Ok(events)
    }

    /// Stock tells the app the stack look between the two `View` cancels of a running view's stop; an idle stop has no events.
    fn stop_with_look(&self) -> Vec<Value> {
        let mut events = self.stop();
        if events.len() > 1 {
            if let Some(stack) = self.look.as_ref().and_then(|f| f()) {
                events.insert(events.len() - 1, ev::setting_stack(&stack));
            }
        }
        events
    }

    fn stop(&self) -> Vec<Value> {
        let worker = self.worker.lock().unwrap().take();
        if let Some((flag, handle)) = worker {
            flag.store(true, Ordering::SeqCst);
            let _ = handle.join();
        }
        self.video.clear();
        self.hub.clear();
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
    focuser: Option<Arc<dyn Focuser>>,
    focus: Arc<AtomicU8>,
    album: Option<std::path::PathBuf>,
    roi: Arc<AtomicU32>,
    wanted: Arc<Mutex<Wanted>>,
    controls: Arc<Mutex<Controls>>,
    encoders: Arc<EncoderFactory>,
    hd: bool,
    frame_file: Option<std::path::PathBuf>,
    frame_ask: Arc<FrameAsk>,
    solve_exposure: Arc<Mutex<Option<(u64, bool)>>>,
    star_gain: u32,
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
            // a `save_frame` waiting for a frame will not get one: end its wait now, not after 20 s (review R16)
            let mut ask = self.frame_ask.state.lock().unwrap();
            if matches!(*ask, Some(Ask::Wanted(_))) {
                *ask = Some(Ask::Done(false));
                self.frame_ask.done.notify_all();
            }
        }
    }

    /// The exposure change a `save_frame` makes: its asked exposure at the view's gain, then (once its frame is saved) the view's own
    /// numbers again. `long` remembers that the asked exposure is on the camera.
    fn frame_change(&self, long: &mut bool, own: (u64, u32)) -> Option<(u64, u32)> {
        let asked = self.solve_exposure.lock().unwrap().take();
        let waiting = matches!(*self.frame_ask.state.lock().unwrap(), Some(Ask::Wanted(_)));
        if let Some((us, stars)) = asked {
            *long = true;
            Some((us, if stars { self.star_gain } else { own.1 }))
        } else if *long && !waiting {
            *long = false;
            Some(own)
        } else {
            None
        }
    }

    fn star(&self, mut source: Source, hub: &Hub) {
        // whether a `save_frame` has put a longer exposure on the camera, to be taken off again once its frame is saved
        let mut long = false;
        while !self.flag.load(Ordering::SeqCst) {
            // an exposure a `save_frame` asked for, or the view's own again after it; else the app's exposure or gain for a solar_sys view
            let own = (STAR_EXPOSURE_US, self.star_gain);
            let change = self.frame_change(&mut long, own).or_else(|| {
                let mut c = self.controls.lock().unwrap();
                std::mem::take(&mut c.change).then_some(c.now)
            });
            let Ok(raw) = source(change) else {
                hub.clear();
                return self.failed();
            };
            self.hand_over(&raw);
            let turned = rotate_cw(&raw);
            hub.broadcast(Arc::new(Frame { width: turned.width as u16, height: turned.height as u16, words: turned.data.into_vec() }));
            self.view.lock().unwrap().frame(self.now_ms());
        }
    }

    /// Writes the frame `save_frame` waits for: LE u16 width and height, then the words as the sensor gave them, beside the file
    /// and renamed.
    fn hand_over(&self, raw: &RawFrame) {
        let mut state = self.frame_ask.state.lock().unwrap();
        match *state {
            Some(Ask::Wanted(0)) => {}
            Some(Ask::Wanted(n)) => return *state = Some(Ask::Wanted(n - 1)),
            _ => return,
        }
        let Some(file) = &self.frame_file else { return };
        let mut out = Vec::with_capacity(4 + raw.data.len() * 2);
        out.extend_from_slice(&(raw.width as u16).to_le_bytes());
        out.extend_from_slice(&(raw.height as u16).to_le_bytes());
        out.extend(raw.data.iter().flat_map(|w| w.to_le_bytes()));
        let part = file.with_extension("part");
        let written = std::fs::write(&part, out).and_then(|()| std::fs::rename(&part, file)).is_ok();
        *state = Some(Ask::Done(written));
        self.frame_ask.done.notify_all();
    }

    /// The two `FocuserMove` events stock sends for each step of a sweep: working where the focuser was, complete where it went
    /// (a step takes about 1.5 ms).
    fn moved(&self, from: i64, to: i64) {
        let mut pending = self.pending.lock().unwrap();
        for (state, at, lapse) in [("working", from, 0), ("complete", to, (to - from).unsigned_abs() * 3 / 2)] {
            pending.push(ev::focuser_move(state, lapse, at));
        }
    }


    /// Ends a running sweep and reports how; an end other than complete puts the focuser back.
    fn end_focus(&self, running: &mut Option<(Autofocus, Instant)>, state: &'static str, error: Option<&str>) {
        let (Some(focuser), Some((af, began))) = (&self.focuser, running.take()) else { return };
        let lapse_ms = began.elapsed().as_millis() as u64;
        let center_xy = focus_center(self.view.lock().unwrap().roi());
        if state != "complete" {
            let _ = focuser.move_to(af.origin());
        }
        self.view.lock().unwrap().focus_end(self.now_ms(), state);
        self.pending.lock().unwrap().push(auto_focus(&AutoFocus {
            state,
            route: Some(json!(["View"])),
            lapse_ms: Some(lapse_ms),
            center_xy: Some(center_xy),
            error,
            code: error.map(|_| 207),
            ..Default::default()
        }));
        self.focus.store(FOCUS_IDLE, Ordering::SeqCst);
    }

    /// One picture's worth of focusing: starts, steps, cancels or ends the sweep, as asked.
    fn focusing(&self, running: &mut Option<(Autofocus, Instant)>, picture: &Picture) {
        let Some(focuser) = &self.focuser else { return };
        match self.focus.load(Ordering::SeqCst) {
            FOCUS_WANTED => {
                self.focus.store(FOCUS_RUNNING, Ordering::SeqCst);
                match focuser.position() {
                    Some(at) => *running = Some((Autofocus::new(at), Instant::now())),
                    None => {
                        self.view.lock().unwrap().focus_end(self.now_ms(), "fail");
                        self.pending.lock().unwrap().push(auto_focus(&AutoFocus { state: "fail", route: Some(json!(["View"])), error: Some("focuser"), code: Some(207), ..Default::default() }));
                        self.focus.store(FOCUS_IDLE, Ordering::SeqCst);
                    }
                }
            }
            FOCUS_STOPPING => {
                self.end_focus(running, "cancel", None);
                self.focus.store(FOCUS_IDLE, Ordering::SeqCst);
            }
            _ => {
                let Some((af, began)) = running.as_mut() else { return };
                let now = began.elapsed().as_millis() as u64;
                let turn = af.step(sharpness(&picture.i420[..(picture.width * picture.height) as usize], picture.width as usize, picture.height as usize), now);
                if turn.point.is_some() {
                    self.pending.lock().unwrap().push(auto_focus(&AutoFocus { state: "working", result: Some(curve_of(af.points())), ..Default::default() }));
                }
                if let Some(to) = turn.go {
                    let from = focuser.position();
                    if !focuser.move_to(to) {
                        return self.end_focus(running, "fail", Some("focuser"));
                    }
                    self.moved(from.unwrap_or(to), to);
                }
                match turn.end {
                    Some(Ok(_)) => self.end_focus(running, "complete", None),
                    Some(Err(error)) => self.end_focus(running, "fail", Some(error)),
                    None => {}
                }
            }
        }
    }

    /// The scenery view until it is stopped: the stream is made anew whenever the zoom setting changes.
    fn scenery(&self, mut source: Source, mut encoder: Box<dyn Encoder>, mut roi: u32) {
        let mut state = Scene::default();
        while let Some(next) = self.stream(&mut source, encoder, roi, &mut state) {
            roi = next;
            // the clients see their stream end and ask for the new one
            self.video.clear();
            let mut events = self.view.lock().unwrap().zoom(self.now_ms(), roi);
            if !events.is_empty() {
                // as stock, between the new view and its stream
                events.insert(events.len() - 1, ev::setting_rtsp_roi(u64::from(roi)));
            }
            encoder = match (self.encoders)(stream_size(roi, self.hd).0, stream_size(roi, self.hd).1) {
                Ok(e) => e,
                Err(_) => {
                    self.failed();
                    break;
                }
            };
            self.pending.lock().unwrap().extend(events);
        }
        // a sweep cut short by the view ending: the focuser goes back and the app is told
        self.end_focus(&mut state.sweep, "cancel", None);
    }

    /// Ten pictures a second from the newest frames, at one zoom; the next zoom when that is why it ended. The encoder has a
    /// thread of its own, so capture and color work run beside it; at most one picture waits for it, and the two buffers go round.
    fn stream(&self, source: &mut Source, mut encoder: Box<dyn Encoder>, roi: u32, scene: &mut Scene) -> Option<u32> {
        let (to_encoder, pictures) = sync_channel::<(Vec<u8>, u64)>(1);
        let (give_back, spare) = channel::<Vec<u8>>();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let mut last = 0;
                for (i420, pts_ms) in pictures {
                    // a new player waits for a picture it can start from, and the encoder counts pictures, not seconds:
                    // one a second whatever the exposure
                    let key = pts_ms >= last + 1000;
                    let Ok(unit) = encoder.encode(&i420, pts_ms, key) else { break };
                    if unit.key {
                        last = pts_ms;
                    }
                    self.video.publish(unit);
                    self.view.lock().unwrap().frame(self.now_ms());
                    let _ = give_back.send(i420);
                }
                // dropping `pictures` here is how the capture side learns that the encoder gave up
            });
            let mut picture = Picture::default();
            let mut recording = None;
            let started = Instant::now();
            let mut due = started;
            let mut next = None;
            // where a picture's time goes, in milliseconds, summed over 100 pictures and then logged: frame (waiting for the camera and
            // reading it), color, the rest, and handing the picture to the encoder
            let (mut spent, mut counted, mut mark) = ([0f64; 4], 0, Instant::now());
            while !self.flag.load(Ordering::SeqCst) {
                // a Moon view can be asked for a frame to find the disc in: a short exposure, then its own again
                let own = self.controls.lock().unwrap().now;
                let forced = if self.view.lock().unwrap().mode() == MODE_SOLAR_SYS { self.frame_change(&mut scene.long, own) } else { None };
                let Ok(raw) = source(forced.or(scene.change.take())) else {
                    self.failed();
                    break;
                };
                self.hand_over(&raw);
                spent[0] += mark.elapsed().as_secs_f64() * 1e3;
                mark = Instant::now();
                let now = Instant::now();
                // a little early is on time: the camera paces the frames too
                if now + Duration::from_millis(15) < due {
                    continue;
                }
                due = (due + picture_every(self.hd)).max(now);
                next = Some(self.roi.load(Ordering::SeqCst)).filter(|&z| z != roi);
                if next.is_some() {
                    break;
                }
                if let Ok(buffer) = spare.try_recv() {
                    picture.i420 = buffer;
                }
                // the veil follows the scene gently, so that it does not flicker. A focus sweep takes each picture's own instead, and holds the
                // white balance, so that a picture's sharpness does not depend on the pictures before it (a veil held from a blurred
                // picture would clip the sharp ones)
                let held = scene.sweep.is_some();
                let veil = haze(&raw, BLACK);
                let levels = scene.levels.filter(|_| !held).map_or(veil, |last| std::array::from_fn(|k| ((u32::from(last[k]) * 4 + u32::from(veil[k])) / 5) as u16));
                scene.levels = Some(levels);
                develop_window(&raw, levels, scene.white_balance, window(roi), stream_size(roi, self.hd), &mut picture);
                spent[1] += mark.elapsed().as_secs_f64() * 1e3;
                mark = Instant::now();
                if !held {
                    scene.white_balance = balance(scene.white_balance, picture.channels);
                }
                scene.change = self.expose(scene, picture.mean_luma, scene.sweep.is_some());
                self.focusing(&mut scene.sweep, &picture);
                if let Some((exposure_us, _)) = scene.change {
                    self.view.lock().unwrap().set_exposure(exposure_us as f64 / 1000.0);
                }
                self.requests(scope, &mut recording, &raw, levels, scene.white_balance, roi, &picture);
                let pts_ms = started.elapsed().as_millis() as u64;
                spent[2] += mark.elapsed().as_secs_f64() * 1e3;
                mark = Instant::now();
                if to_encoder.send((std::mem::take(&mut picture.i420), pts_ms)).is_err() {
                    self.failed();
                    break;
                }
                spent[3] += mark.elapsed().as_secs_f64() * 1e3;
                mark = Instant::now();
                counted += 1;
                if counted == 100 {
                    let each = spent.map(|t| t / 100.0);
                    eprintln!("freestar-viewd: a picture takes {:.1} ms: frame {:.1}, color {:.1}, other {:.1}, encoder hand-off {:.1}", each.iter().sum::<f64>(), each[0], each[1], each[2], each[3]);
                    (spent, counted) = ([0.0; 4], 0);
                }
            }
            drop(to_encoder);
            // a stop or a change of size ends a recording, and keeps it
            self.finish_recording(recording.take());
            self.wanted.lock().unwrap().record = false;
            next
        })
    }

    /// The exposure and gain to change to after a picture: the app's while manual, else the automatic ones, which hold still
    /// while focusing so that the pictures can be compared.
    fn expose(&self, scene: &mut Scene, mean_luma: u8, focusing: bool) -> Option<(u64, u32)> {
        let mut controls = self.controls.lock().unwrap();
        if controls.manual {
            // the automatic exposure carries on from here when the app gives it back
            scene.exposure = AutoExposure::new(controls.now.0, controls.now.1);
            return std::mem::take(&mut controls.change).then_some(controls.now);
        }
        if focusing {
            return None;
        }
        // the Moon's exposure holds still unless the app changes it: auto exposure on a bright disc over a black sky would climb until the
        // disc clipped (its mean is low whatever the disc does)
        if self.view.lock().unwrap().mode() == MODE_SOLAR_SYS {
            return None;
        }
        scene.exposure.target = target(controls.brightness);
        let change = scene.exposure.update(mean_luma);
        controls.now = change.unwrap_or(controls.now);
        change
    }

    /// Takes the photo and starts or ends the recording that the app has asked for.
    #[allow(clippy::too_many_arguments)]
    fn requests<'scope, 'env>(&'env self, scope: &'scope std::thread::Scope<'scope, 'env>, recording: &mut Option<Running>, raw: &RawFrame, levels: [u16; 3], white_balance: (f32, f32), roi: u32, picture: &Picture) {
        let Some(album) = &self.album else { return };
        // a writer that gave up is reported at once, so the app does not go on showing a recording
        if recording.as_ref().is_some_and(|r| r.0.ended()) {
            self.finish_recording(recording.take());
            self.wanted.lock().unwrap().record = false;
        }
        let (photo_wanted, record_wanted) = {
            let mut w = self.wanted.lock().unwrap();
            (std::mem::take(&mut w.photo), w.record)
        };
        if photo_wanted {
            // on a thread of its own: developing, encoding and writing a full-size picture took 0.73 s on the unit, and the stream
            // stood still that long when the loop did it
            let (raw, album) = (raw.clone(), album.clone());
            scope.spawn(move || {
                let began = Instant::now();
                // at the sensor's own size, which the stream may be under
                let mut full = Picture::default();
                develop_window(&raw, levels, white_balance, window(roi), window(roi), &mut full);
                let name = photo::save(&album, &full, &photo::stamp());
                let event = ev::save_image(if name.is_some() { "complete" } else { "fail" }, began.elapsed().as_millis() as u64, name.as_deref());
                self.pending.lock().unwrap().push(event);
            });
        }
        if record_wanted && recording.is_none() {
            match photo::free_name(album, photo::VIDEO_DIR, &photo::stamp(), "mp4") {
                Some(name) => {
                    let _ = photo::thumbnail(album, &name, picture);
                    *recording = Some((Recording::start(album.join(&name), &self.video, stream_size(roi, self.hd)), name, Instant::now()));
                }
                None => {
                    self.wanted.lock().unwrap().record = false;
                    self.pending.lock().unwrap().push(ev::avi_record("fail", 0, None, false, None));
                }
            }
        } else if !record_wanted {
            self.finish_recording(recording.take());
        }
    }

    fn finish_recording(&self, recording: Option<Running>) {
        let Some((recording, name, began)) = recording else { return };
        let summary = recording.finish();
        // a recording that was not kept leaves no picture of itself behind
        if !summary.saved {
            if let (Some(album), Some(stem)) = (&self.album, name.rsplit_once('.').map(|s| s.0)) {
                let _ = std::fs::remove_file(album.join(format!("{stem}_thn.jpg")));
            }
        }
        let event = ev::avi_record("cancel", began.elapsed().as_millis() as u64, Some(summary.frames), summary.saved, Some((summary.duration_sec, &name)));
        self.pending.lock().unwrap().push(event);
    }
}

/// A recording, its name in the album and when it began.
type Running = (Recording, String, Instant);

/// What the app has asked the view's thread to do.
#[derive(Default)]
struct Wanted {
    photo: bool,
    record: bool,
}

/// What carries over from one zoom's stream to the next.
struct Scene {
    white_balance: (f32, f32),
    exposure: AutoExposure,
    change: Option<(u64, u32)>,
    levels: Option<[u16; 3]>,
    sweep: Option<(Autofocus, Instant)>,
    /// A frame asked for by `save_frame` has its exposure on the camera.
    long: bool,
}

impl Default for Scene {
    fn default() -> Scene {
        Scene { white_balance: (1.8, 1.6), exposure: AutoExposure::new(SCENERY_START.0, SCENERY_START.1), change: None, levels: None, sweep: None, long: false }
    }
}

/// The stream's size at each zoom, and the center of the turned sensor it shows: stock's zooms are plain crops.
fn stream_size(roi: u32, hd: bool) -> (u32, u32) {
    match roi {
        0 if hd => SCENERY_HD,
        0 => SCENERY_SD,
        z => ZOOMED[z as usize - 1],
    }
}

fn window(roi: u32) -> (u32, u32) {
    match roi {
        0 => (SENSOR_HEIGHT, SENSOR_WIDTH),
        z => ZOOMED[z as usize - 1],
    }
}

/// Stock's 2x and 4x: the sizes it streams and the center crops they are.
const ZOOMED: [(u32, u32); 2] = [(536, 960), (264, 480)];
/// Reads `rtsp_roi_index`; `None` when it cannot be told.
pub type ZoomSetting = Box<dyn Fn() -> Option<u32> + Send + Sync>;
/// The stack look as stock stores it, or None when it cannot be read.
pub type LookSetting = Box<dyn Fn() -> Option<Value> + Send + Sync>;

const FOCUS_IDLE: u8 = 0;
const FOCUS_WANTED: u8 = 1;
const FOCUS_RUNNING: u8 = 2;
const FOCUS_STOPPING: u8 = 3;
/// The middle of the scenery picture, where focus is judged.
/// The middle of the picture the app shows (and of the photo, 1080 x 1920 at zoom 0), as stock sends it: the app draws its focus box there.
fn focus_center(roi: u32) -> [u32; 2] {
    let (w, h) = if roi == 0 { (1080, 1920) } else { ZOOMED[roi as usize - 1] };
    [w / 2, h / 2]
}

/// The measured points as stock's focus graph has them.
fn curve_of(points: &[(i64, f64)]) -> Value {
    let (x0, x1) = points.iter().fold((i64::MAX, i64::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
    let (y0, y1) = points.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
    json!({"x_scale": [x0 - 10, x1 + 10], "y_scale": [y0 - 5.0, y1 + 5.0], "points": points, "status_flag": 1})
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
    use crate::view::focus::Focuser;
    use crate::view::video::AccessUnit;
    use crate::frame::{SENSOR_HEIGHT, SENSOR_WIDTH};

    fn fake_open() -> Opener {
        Box::new(|_| {
            let mut n = 0u16;
            let source: Source = Box::new(move |_| {
                n += 1;
                std::thread::sleep(std::time::Duration::from_millis(5));
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![n; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
            });
            Ok(source)
        })
    }

    struct Fake(u32, u32);

    impl Encoder for Fake {
        fn encode(&mut self, i420: &[u8], pts_ms: u64, _key: bool) -> Result<AccessUnit, EncodeError> {
            check_size(self.0, self.1, i420)?;
            Ok(AccessUnit { data: vec![0, 0, 0, 1, 0x67, 0x64, 0, 0x2a, 1, 0, 0, 0, 1, 0x68, 0xee, 1, 0, 0, 1, 0x65, 1], key: true, pts_ms })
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
    fn a_view_running_when_the_service_went_is_started_again_once_and_a_stopped_one_is_not() {
        // D49: a restarted view service left the app's picture frozen, with no event
        let file = std::env::temp_dir().join(format!("fs-view-resume-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let boot = || service(Arc::new(Hub::default()), fake_open()).with_resume(file.clone());
        let mode = |svc: &ViewService| svc.call("get_view_state", &json!({}), 1)["result"]["View"]["mode"].clone();

        boot().call("iscope_start_view", &json!({"mode": "scenery", "target_ra_dec": [-1, -1]}), 1);
        assert!(!std::fs::read_to_string(&file).unwrap().contains("target_ra_dec"), "the mode only, no coordinates");
        let second = boot();
        second.resume();
        assert_eq!(mode(&second), "scenery");
        assert!(second.call("poll_events", &json!({}), 2)["result"].as_array().unwrap().iter().any(|e| e["Event"] == "View" && e["state"] == "working"), "the app is told");
        second.shutdown();

        // once: a view that takes the service down does not do so for ever
        let third = boot();
        third.resume();
        assert_eq!(mode(&third), Value::Null, "no view");

        let fourth = boot();
        fourth.call("iscope_start_view", &json!({"mode": "star"}), 1);
        fourth.call("iscope_stop_view", &json!({}), 2);
        let fifth = boot();
        fifth.resume();
        assert_eq!(mode(&fifth), Value::Null, "a stopped view stays stopped");
    }

    /// Polls until an event satisfies `done`; all the events seen.
    fn until(svc: &ViewService, done: impl Fn(&Value) -> bool) -> Vec<Value> {
        let (mut events, t) = (vec![], Instant::now());
        loop {
            events.extend(svc.call("poll_events", &json!({}), 9)["result"].as_array().unwrap().clone());
            if events.iter().any(&done) {
                return events;
            }
            assert!(t.elapsed().as_secs() < 60, "{events:?}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    fn album(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("freestar-viewalbum-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// The size of every encoder the service asks its factory for while a scenery view runs a moment.
    fn sizes_asked(svc_for: impl FnOnce(EncoderFactory) -> ViewService) -> Vec<(u32, u32)> {
        let sizes = Arc::new(Mutex::new(vec![]));
        let seen = sizes.clone();
        let svc = svc_for(Box::new(move |w, h| {
            seen.lock().unwrap().push((w, h));
            Ok(Box::new(Fake(w, h)))
        }));
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        let t = Instant::now();
        while sizes.lock().unwrap().is_empty() {
            assert!(t.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        svc.call("iscope_stop_view", &json!({}), 2);
        let asked = sizes.lock().unwrap().clone();
        asked
    }

    #[test]
    fn save_frame_waits_long_enough_for_the_longest_exposure_it_takes() {
        // four frames of 10 s can go by before the one asked for is written
        assert!(frame_wait(Some(10_000)) > std::time::Duration::from_secs(40));
        assert_eq!(frame_wait(None), std::time::Duration::from_secs(20));
    }

    #[test]
    fn a_hardware_encoder_that_opens_gives_a_full_size_stream_at_zoom_0_and_a_30_a_second_pace() {
        let asked = sizes_asked(|f| ViewService::new(Arc::new(Hub::default()), fake_open(), Arc::new(VideoHub::default()), f).with_hd(true));
        assert_eq!(asked, [(1080, 1920)]);
        assert_eq!(stream_size(0, true), (1080, 1920));
        assert_eq!((picture_every(true), camera_period_us(true)), (Duration::from_millis(33), 30_000));
    }

    #[test]
    fn one_that_does_not_open_falls_back_to_720_x_1280_at_90_ms() {
        let asked = sizes_asked(|f| ViewService::new(Arc::new(Hub::default()), fake_open(), Arc::new(VideoHub::default()), f));
        assert_eq!(asked, [(720, 1280)]);
        assert_eq!(stream_size(0, false), (720, 1280));
        assert_eq!((picture_every(false), camera_period_us(false)), (Duration::from_millis(100), 90_000));
    }

    #[test]
    fn the_zoomed_streams_keep_stocks_sizes_either_way() {
        for hd in [true, false] {
            assert_eq!((stream_size(1, hd), stream_size(2, hd)), ((536, 960), (264, 480)), "hd {hd}");
        }
    }

    #[test]
    fn a_zoom_request_restarts_the_stream_at_the_small_size() {
        let (sizes, zoom) = (Arc::new(Mutex::new(vec![])), Arc::new(std::sync::atomic::AtomicU32::new(0)));
        let (seen, setting) = (sizes.clone(), zoom.clone());
        let factory: EncoderFactory = Box::new(move |w, h| {
            seen.lock().unwrap().push((w, h));
            Ok(Box::new(Fake(w, h)))
        });
        let svc = ViewService::new(Arc::new(Hub::default()), fake_open(), Arc::new(VideoHub::default()), factory)
            .with_zoom(Box::new(move || Some(setting.load(Ordering::SeqCst))));
        let ask = |z: u64| svc.call("set_setting", &json!({"rtsp_roi_index": z}), 4)["code"].clone();
        assert_eq!(ask(1), 207, "no view to zoom");
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        assert_eq!(ask(3), 207, "there are three steps");
        assert_eq!(ask(1), 0);
        let events = until(&svc, |e| e["Event"] == "RTSP" && e["state"] == "working" && e["roi_index"] == 1);
        let seen: Vec<String> = events.iter().map(|e| format!("{} {} {}", e["Event"], e["state"], e["roi_index"]).replace('"', "")).collect();
        assert_eq!(seen, ["RTSP cancel 0", "View working null", "Setting null null", "RTSP working 1"]);
        assert_eq!(events[2]["rtsp_roi_index"], 1);
        let t = Instant::now();
        while sizes.lock().unwrap().len() < 2 {
            assert!(t.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(*sizes.lock().unwrap(), [(720, 1280), (536, 960)]);
        assert_eq!(svc.call("get_view_state", &json!({}), 2)["result"]["View"]["RTSP"]["roi_index"], 1);
        // the app's 4x
        assert_eq!(ask(2), 0);
        until(&svc, |e| e["Event"] == "RTSP" && e["state"] == "working" && e["roi_index"] == 2);
        let t = Instant::now();
        while sizes.lock().unwrap().len() < 3 {
            assert!(t.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(sizes.lock().unwrap()[2], (264, 480));
        // stock's stored zoom cannot change while it has no camera, so a new view keeps the one chosen here
        svc.call("iscope_stop_view", &json!({}), 5);
        zoom.store(0, Ordering::SeqCst);
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 6);
        assert_eq!(svc.call("get_view_state", &json!({}), 7)["result"]["View"]["RTSP"]["roi_index"], 2);
        svc.shutdown();
    }

    /// The width and height in a JPEG's start-of-frame segment.
    fn jpeg_size(path: &std::path::Path) -> (u16, u16) {
        let d = std::fs::read(path).unwrap();
        let at = d.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
        (u16::from_be_bytes([d[at + 7], d[at + 8]]), u16::from_be_bytes([d[at + 5], d[at + 6]]))
    }

    #[test]
    fn a_photo_is_saved_at_full_resolution_and_announced_as_stock_does() {
        let a = album("photo");
        let svc = service(Arc::new(Hub::default()), fake_open()).with_album(a.clone());
        assert_eq!(svc.call("save_image", &json!({}), 1)["code"], 207, "no view, nothing to photograph");
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 2);
        let r = svc.call("save_image", &json!({}), 3);
        assert_eq!((r["code"].clone(), r["events"][0]["Event"].clone(), r["events"][0]["state"].clone()), (json!(0), json!("SaveImage"), json!("working")), "{r}");
        let done = until(&svc, |e| e["Event"] == "SaveImage" && e["state"] == "complete");
        let name = done.last().unwrap()["fullname"].as_str().unwrap().to_string();
        assert!(name.starts_with("MyWorks/Scenery_photo/") && name.ends_with("-Scenery.jpg"), "{name}");
        assert_eq!(jpeg_size(&a.join(&name)), (1080, 1920), "the sensor's size, not the stream's");
        svc.shutdown();
        let _ = std::fs::remove_dir_all(a);
    }

    #[test]
    fn a_slow_photo_does_not_hold_up_the_stream() {
        // on the unit a photo took 0.73 s of the stream loop (develop, encode, write): the picture stood still that long
        let a = album("slowphoto");
        let video = Arc::new(VideoHub::default());
        let svc = ViewService::new(Arc::new(Hub::default()), fake_open(), video.clone(), encoders()).with_album(a.clone());
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        let units = video.subscribe();
        assert!(units.recv_timeout(std::time::Duration::from_secs(4)).is_ok(), "no stream");
        photo::SAVE_DELAY_MS.store(1500, Ordering::SeqCst);
        svc.call("save_image", &json!({}), 2);
        // The longest gap between pictures in the next 1.2 s: held up by the photo it would be about 1.5 s, and a busy machine only
        // thins the pictures (counting them failed under load).
        let t = std::time::Instant::now();
        let mut last = t;
        let mut longest = std::time::Duration::ZERO;
        while t.elapsed() < std::time::Duration::from_millis(1200) {
            if units.recv_timeout(std::time::Duration::from_millis(100)).is_ok() {
                longest = longest.max(last.elapsed());
                last = std::time::Instant::now();
            }
        }
        longest = longest.max(last.elapsed());
        photo::SAVE_DELAY_MS.store(0, Ordering::SeqCst);
        assert!(longest < std::time::Duration::from_millis(1000), "{longest:?} without a picture after the request: the photo held the stream up");
        let done = until(&svc, |e| e["Event"] == "SaveImage" && e["state"] == "complete");
        assert!(done.last().unwrap()["fullname"].is_string());
        svc.shutdown();
        let _ = std::fs::remove_dir_all(a);
    }

    #[test]
    fn a_recording_is_saved_and_reported_as_stock_does_and_a_view_stop_finishes_it() {
        let a = album("video");
        let svc = service(Arc::new(Hub::default()), fake_open()).with_album(a.clone());
        assert_eq!(svc.call("start_record_avi", &json!({"raw": false}), 1)["code"], 207, "no view");
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 2);
        assert_eq!(svc.call("start_record_avi", &json!({"raw": true}), 3)["code"], 207, "raw video is not built");
        let r = svc.call("start_record_avi", &json!({"raw": false}), 4);
        assert_eq!(r["code"], 0, "{r}");
        assert_eq!(r["events"][0]["Event"], "DiskSpace");
        assert!(r["events"][0]["used_percent"].is_u64());
        assert_eq!((r["events"][1]["Event"].clone(), r["events"][1]["state"].clone(), r["events"][1]["note"].clone()), (json!("AviRecord"), json!("working"), json!("mp4 record")));
        assert_eq!(svc.call("start_record_avi", &json!({"raw": false}), 5)["code"], 203, "one at a time");
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert_eq!(svc.call("stop_record_avi", &json!({}), 6)["code"], 0);
        let ended = |e: &Value| e["Event"] == "AviRecord" && e["state"] == "cancel";
        let last = until(&svc, ended).pop().unwrap();
        assert!(last["saved_frames"].as_u64().unwrap() > 3 && last["file_saved"] == true && last["duration_sec"].as_f64().unwrap() > 0.5, "{last}");
        let name = last["name"].as_str().unwrap();
        assert!(name.starts_with("MyWorks/Scenery_video/") && name.ends_with("-Scenery.mp4"), "{name}");
        assert!(a.join(name).exists() && a.join(name.replace(".mp4", "_thn.jpg")).exists());
        // stopping the view ends a second one and keeps it
        svc.call("start_record_avi", &json!({"raw": false}), 7);
        std::thread::sleep(std::time::Duration::from_millis(1000));
        svc.call("iscope_stop_view", &json!({}), 8);
        let last = until(&svc, ended).pop().unwrap();
        assert_eq!(last["file_saved"], true, "{last}");
        svc.shutdown();
        let _ = std::fs::remove_dir_all(a);
    }

    #[test]
    fn a_recording_that_is_not_kept_leaves_no_thumbnail() {
        let a = album("nothumb");
        let svc = service(Arc::new(Hub::default()), fake_open()).with_album(a.clone());
        let name = "MyWorks/Scenery_video/short-Scenery.mp4".to_string();
        std::fs::create_dir_all(a.join("MyWorks/Scenery_video")).unwrap();
        let thumb = a.join("MyWorks/Scenery_video/short-Scenery_thn.jpg");
        std::fs::write(&thumb, b"jpeg").unwrap();
        // no picture ever reached it: nothing to save
        let video = Arc::new(VideoHub::default());
        let worker = Worker {
            flag: Arc::new(AtomicBool::new(false)),
            view: svc.view.clone(),
            pending: svc.pending.clone(),
            video: svc.video.clone(),
            clock: svc.clock,
            focuser: None,
            focus: svc.focus.clone(),
            album: Some(a.clone()),
            roi: svc.roi.clone(),
            wanted: svc.wanted.clone(),
            controls: svc.controls.clone(),
            encoders: svc.encoder.clone(),
            hd: false,
            frame_file: None,
            frame_ask: svc.frame_ask.clone(),
            solve_exposure: svc.solve_exposure.clone(),
            star_gain: 0,
        };
        worker.finish_recording(Some((Recording::start(a.join(&name), &video, stream_size(0, false)), name, Instant::now())));
        let ended = svc.pending.lock().unwrap().iter().any(|e| e["Event"] == "AviRecord" && e["file_saved"] == false);
        assert!(ended && !thumb.exists(), "ended {ended}, thumbnail left {}", thumb.exists());
        let _ = std::fs::remove_dir_all(a);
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
        // over several, as one picture held up by a busy machine shortens the gap after it
        let next = || rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        let (_, _, b) = (next(), next(), next());
        assert!(b.pts_ms >= a.pts_ms + 200, "paced to 10 a second: {} {}", a.pts_ms, b.pts_ms);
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
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![BLACK; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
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
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: frame.clone().into() })
            }))
        });
        let video = Arc::new(VideoHub::default());
        let rx = video.subscribe();
        let svc = ViewService::new(Arc::new(Hub::default()), open, video, Box::new(|w, h| Ok(Box::new(Slow(Fake(w, h))))));
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        let first = rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap().pts_ms;
        let tenth = (0..10).fold(0, |_, _| rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap().pts_ms);
        svc.shutdown();
        // one after the other would be at least 6000 ms; the debug build also spends over 1000 ms on color
        assert!(tenth - first < 5500, "{} ms for ten pictures", tenth - first);
    }

    /// A focuser and a camera that sees it: stripes whose contrast peaks at position 1900.
    #[derive(Clone)]
    struct Bench(Arc<Mutex<i64>>);

    impl Focuser for Bench {
        fn position(&self) -> Option<i64> {
            Some(*self.0.lock().unwrap())
        }
        fn move_to(&self, position: i64) -> bool {
            *self.0.lock().unwrap() = position;
            true
        }
    }

    fn bench(start: i64) -> (ViewService, Bench) {
        paced_bench(start, 5)
    }

    fn paced_bench(start: i64, frame_ms: u64) -> (ViewService, Bench) {
        let bench = Bench(Arc::new(Mutex::new(start)));
        let seen = bench.clone();
        let open: Opener = Box::new(move |_| {
            let seen = seen.clone();
            Ok(Box::new(move |_| {
                std::thread::sleep(std::time::Duration::from_millis(frame_ms));
                let at = seen.position().unwrap();
                let swing = (6000.0 / (1.0 + ((at - 1900) as f64 / 80.0).powi(2))) as u16;
                let data = (0..SENSOR_WIDTH * SENSOR_HEIGHT).map(|i| if (i / SENSOR_WIDTH / 8).is_multiple_of(2) { 12_000 - swing } else { 12_000 + swing });
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: data.collect::<Vec<u16>>().into() })
            }))
        });
        (service(Arc::new(Hub::default()), open).with_focuser(Box::new(bench.clone())), bench)
    }

    /// Polls until an `AutoFocus` event of an ending state arrives; all the events seen.
    fn until_focus_ends(svc: &ViewService) -> Vec<Value> {
        let (mut events, t) = (vec![], Instant::now());
        loop {
            events.extend(svc.call("poll_events", &json!({}), 9)["result"].as_array().unwrap().clone());
            if events.iter().any(|e: &Value| e["Event"] == "AutoFocus" && ["complete", "fail", "cancel"].contains(&e["state"].as_str().unwrap())) {
                return events;
            }
            assert!(t.elapsed().as_secs() < 120, "focus never ended");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    #[test]
    fn autofocus_in_scenery_finds_the_sharpest_position_and_reports_as_stock_does() {
        let (svc, bench) = bench(1298);
        assert_eq!(svc.call("start_auto_focuse", &json!({}), 1)["code"], 207, "no view, nothing to focus on");
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 2);
        // as a person does: the picture's color and exposure have settled before the tap
        std::thread::sleep(std::time::Duration::from_secs(3));
        let r = svc.call("start_auto_focuse", &json!({}), 3);
        assert_eq!(r["code"], 0, "{r}");
        let first = &r["events"][0];
        assert_eq!((first["Event"].clone(), first["state"].clone(), first["center_xy"].clone(), first["route"].clone()),
            (json!("AutoFocus"), json!("working"), json!([540, 960]), json!(["View"])));
        assert_eq!(r["events"][1]["state"], "start");
        assert_eq!(svc.call("start_auto_focuse", &json!({}), 4)["code"], 203, "one at a time");
        let events = until_focus_ends(&svc);
        let last = events.last().unwrap();
        assert_eq!((last["state"].clone(), last["route"].clone()), (json!("complete"), json!(["View"])), "{last}");
        assert_eq!(last["center_xy"], json!([540, 960]), "the middle of the 1080 x 1920 picture, as stock sends it");
        let held = svc.call("get_view_state", &json!({}), 5)["result"]["View"]["AutoFocus"].clone();
        assert_eq!((held["state"].clone(), held["center_xy"].clone()), (json!("complete"), json!([540, 960])), "the state keeps the box, as stock's does");
        // each step of the sweep is a FocuserMove pair, as stock sends: working at where it was, complete at where it went
        let moves: Vec<_> = events.iter().filter(|e| e["Event"] == "FocuserMove").collect();
        assert!(moves.len() >= 8 && moves.len() % 2 == 0, "{}", moves.len());
        assert_eq!((moves[0]["state"].clone(), moves[1]["state"].clone(), moves[0]["route"].clone()), (json!("working"), json!("complete"), json!(["View", "AutoFocus"])));
        assert_eq!(moves[0]["lapse_ms"], 0);
        assert_ne!(moves[0]["position"], moves[1]["position"], "from and to");
        let points = events.iter().rev().find_map(|e| e["result"]["points"].as_array()).unwrap();
        assert!(points.len() >= 5);
        assert!((bench.position().unwrap() - 1900).abs() <= 20, "{} {points:?}", bench.position().unwrap());
        svc.shutdown();
    }

    #[test]
    fn a_focus_position_reads_the_same_whatever_pictures_came_before() {
        // D89: a slow machine makes few pictures in the settle time, and the black level still followed the pictures before the move
        let (svc, _bench) = paced_bench(1298, 900);
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        std::thread::sleep(std::time::Duration::from_secs(3));
        svc.call("start_auto_focuse", &json!({}), 2);
        let t = Instant::now();
        let points = loop {
            let events = svc.call("poll_events", &json!({}), 3)["result"].as_array().unwrap().clone();
            if let Some(p) = events.iter().rev().find_map(|e| e["result"]["points"].as_array().filter(|p| p.len() >= 2).cloned()) {
                break p;
            }
            assert!(t.elapsed().as_secs() < 60, "too few points");
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        svc.shutdown();
        // from the near end of the travel the first climbing step stays at 1300, so it is measured twice
        let mut seen: Vec<(i64, f64)> = vec![];
        let mut twice = 0;
        for p in &points {
            let (at, v) = (p[0].as_i64().unwrap(), p[1].as_f64().unwrap());
            if let Some(&(_, first)) = seen.iter().find(|s| s.0 == at) {
                twice += 1;
                assert!((v - first).abs() <= first * 0.01, "{at}: {first} then {v} in {points:?}");
            }
            seen.push((at, v));
        }
        assert!(twice > 0, "no position measured twice: {points:?}");
    }

    #[test]
    fn the_focus_center_is_the_middle_of_the_picture_at_the_current_zoom() {
        let (svc, _bench) = bench(1500);
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert_eq!(svc.call("set_setting", &json!({"rtsp_roi_index": 2}), 2)["code"], 0);
        std::thread::sleep(std::time::Duration::from_secs(2));
        let r = svc.call("start_auto_focuse", &json!({}), 3);
        assert_eq!(r["events"][0]["center_xy"], json!([132, 240]), "{r}");
        svc.shutdown();
    }

    #[test]
    fn autofocus_can_be_stopped_and_the_focus_goes_back() {
        let (svc, bench) = bench(1500);
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        svc.call("start_auto_focuse", &json!({}), 2);
        let t = Instant::now();
        while bench.position() == Some(1500) {
            assert!(t.elapsed().as_secs() < 30, "never moved");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(svc.call("stop_auto_focuse", &json!({}), 3)["code"], 0);
        assert_eq!(until_focus_ends(&svc).last().unwrap()["state"], "cancel");
        assert_eq!(bench.position(), Some(1500));
        svc.shutdown();
    }

    #[test]
    fn manual_exposure_and_gain_reach_the_camera_and_brightness_is_reported() {
        let asked: Arc<Mutex<Vec<(u64, u32)>>> = Arc::default();
        let seen = asked.clone();
        let open: Opener = Box::new(move |_| {
            let seen = seen.clone();
            Ok(Box::new(move |change: Option<(u64, u32)>| {
                seen.lock().unwrap().extend(change);
                std::thread::sleep(std::time::Duration::from_millis(5));
                let data = vec![8_000; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize];
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: data.into() })
            }))
        });
        let svc = service(Arc::new(Hub::default()), open);
        let set = |p: Value| svc.call("set_setting", &p, 1);
        let manual = || svc.call("get_view_state", &json!({}), 2)["result"]["View"]["manual_exp"].clone();
        let reaches = |want: (u64, u32)| {
            let t = Instant::now();
            while asked.lock().unwrap().last() != Some(&want) {
                assert!(t.elapsed().as_secs() < 30, "never asked for {want:?}: {:?}", asked.lock().unwrap().last());
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        assert_eq!(set(json!({"manual_exp": true}))["code"], 207, "no view");
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 3);
        let r = set(json!({"ae_bri_percent": 33.25}));
        assert_eq!((r["code"].clone(), r["events"][0].clone()), (json!(0), json!({"Event": "Setting", "wide_cam": false, "ae_bri_percent": 33.25})));
        assert_eq!(set(json!({"isp_gain": 100}))["code"], 207, "not while automatic");

        let r = set(json!({"manual_exp": true}));
        assert!(r["result"]["isp_exp_ms"].as_f64().unwrap() > 0.0 && r["result"]["isp_gain"].is_number(), "{r}");
        assert_eq!(manual(), true);
        // stock's ends: 0.03 to 1000 ms, and gain 0 to 400 in tenths of a dB
        assert_eq!(set(json!({"isp_exp_ms": 1000}))["code"], 0);
        assert_eq!(set(json!({"isp_gain": 400}))["code"], 0);
        reaches((1_000_000, 135));
        set(json!({"isp_exp_ms": 0.03}));
        set(json!({"isp_gain": 0}));
        reaches((30, 1));
        assert_eq!(set(json!({"manual_exp": false}))["code"], 0);
        assert_eq!(manual(), false);

        set(json!({"manual_exp": true}));
        svc.call("iscope_stop_view", &json!({}), 4);
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 5);
        assert_eq!(manual(), false, "a new view starts automatic");
        svc.shutdown();
    }

    /// Says whether each picture was asked for as one to start from.
    struct Keys(Arc<Mutex<Vec<bool>>>);

    impl Encoder for Keys {
        fn encode(&mut self, _: &[u8], pts_ms: u64, key: bool) -> Result<super::super::video::AccessUnit, EncodeError> {
            self.0.lock().unwrap().push(key);
            Ok(super::super::video::AccessUnit { data: vec![0], key, pts_ms })
        }
    }

    #[test]
    fn slow_pictures_are_each_one_a_new_player_can_start_from() {
        let keys: Arc<Mutex<Vec<bool>>> = Arc::default();
        let seen = keys.clone();
        let open: Opener = Box::new(|_| {
            Ok(Box::new(|_| {
                std::thread::sleep(std::time::Duration::from_millis(1100));
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![8_000; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
            }))
        });
        let encoder: EncoderFactory = Box::new(move |_, _| Ok(Box::new(Keys(seen.clone())) as Box<dyn Encoder>));
        let svc = ViewService::new(Arc::new(Hub::default()), open, Arc::new(VideoHub::default()), encoder);
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        let t = Instant::now();
        while keys.lock().unwrap().len() < 3 {
            assert!(t.elapsed().as_secs() < 60, "no pictures");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        svc.shutdown();
        assert!(keys.lock().unwrap()[1..].iter().all(|&k| k), "{:?}", keys.lock().unwrap());
    }

    #[test]
    fn the_temperature_is_reported_as_stock_does_with_or_without_a_view() {
        let svc = service(Arc::new(Hub::default()), fake_open()).with_thermometer(Box::new(|| Some(18.25)));
        for params in [json!({"name": "temperature"}), json!(["temperature"])] {
            let r = svc.call("get_control_value", &params, 1);
            assert_eq!((r["code"].clone(), r["result"].clone()), (json!(0), json!({"name": "temperature", "type": "number", "value": 18.25})));
        }
        assert_eq!(svc.call("get_control_value", &json!(["gain"]), 2)["code"], 207);
        let none = service(Arc::new(Hub::default()), fake_open());
        assert_eq!(none.call("get_control_value", &json!(["temperature"]), 3)["code"], 207, "no chip");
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

    /// Stock's stop of a running star view tells the app the stack look it keeps (seen on the unit, 2026-12-21): `Setting` between the two
    /// `View` cancels. An idle stop has no `Setting`, and a look that cannot be read leaves the event out.
    #[test]
    fn stopping_a_running_view_sends_the_stack_look_between_the_cancels() {
        let look = json!({"brightness": 0.5, "contrast": 0.0, "saturation": 0.25, "dbe_enable": true});
        let given = look.clone();
        let svc = service(Arc::new(Hub::default()), fake_open()).with_look(Box::new(move || Some(given.clone())));
        assert_eq!(names(&svc.call("iscope_stop_view", &json!({}), 1)), ["View cancel none"], "an idle stop has no look to tell");
        svc.call("iscope_start_view", &json!({"mode": "star"}), 2);
        let r = svc.call("iscope_stop_view", &json!({}), 3);
        assert_eq!(names(&r), ["ContinuousExposure cancel null", "View cancel star", "Setting null null", "View cancel none"]);
        let setting = &r["events"][2];
        assert_eq!((setting["wide_cam"].clone(), setting["stack"].clone()), (json!(false), look));
        let svc = service(Arc::new(Hub::default()), fake_open()).with_look(Box::new(|| None));
        svc.call("iscope_start_view", &json!({"mode": "star"}), 4);
        assert_eq!(names(&svc.call("iscope_stop_view", &json!({}), 5)), ["ContinuousExposure cancel null", "View cancel star", "View cancel none"]);
    }

    /// The spec (`iscope_stop_view`, READ): a `stage` string stops that one stage, an unknown or idle name is no error, and only a missing or
    /// non-string stage stops the whole view. We run no stage of our own, so a named stage changes nothing.
    #[test]
    fn a_stop_naming_a_stage_leaves_the_view_running() {
        let svc = service(Arc::new(Hub::default()), fake_open());
        svc.call("iscope_start_view", &json!({"mode": "star"}), 1);
        for (i, stage) in ["AutoExp", "DarkLibrary", "NoSuchStage", ""].into_iter().enumerate() {
            let r = svc.call("iscope_stop_view", &json!({"stage": stage}), 10 + i as u64);
            assert_eq!((r["code"].clone(), r["result"].clone(), r["events"].clone()), (json!(0), json!(0), json!([])), "{stage:?}");
            assert_eq!(svc.call("get_view_state", &json!({}), 20)["result"]["View"]["state"], "working", "{stage:?} must not stop the view");
        }
        // a stage that is not a string is no stage: the whole view stops
        let r = svc.call("iscope_stop_view", &json!({"stage": 5}), 30);
        assert_eq!(r["events"].as_array().unwrap().len(), 3);
        assert_eq!(svc.call("get_view_state", &json!({}), 31)["result"]["View"]["state"], "cancel");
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
        assert!(hub.latest().is_none(), "a stopped view has no current picture for get_current_img");
    }

    #[test]
    fn a_solar_sys_start_answers_0_opens_the_source_in_that_mode_and_streams_video() {
        let modes = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = modes.clone();
        let open: Opener = Box::new(move |mode| {
            seen.lock().unwrap().push(mode.to_string());
            fake_open()(mode)
        });
        let video = Arc::new(VideoHub::default());
        let rx = video.subscribe();
        let svc = ViewService::new(Arc::new(Hub::default()), open, video, encoders());
        let r = svc.call("iscope_start_view", &json!({"mode": "solar_sys", "target_type": "moon"}), 1);
        assert_eq!(r["code"], 0);
        // stock's Moon view is the RTSP picture stream (2026-12-18: 1080 x 1920 H.264, port 4554), not 4800 frames
        assert_eq!(names(&r), vec!["View working solar_sys", "RTSP working null"]);
        assert_eq!(*modes.lock().unwrap(), vec!["solar_sys"]);
        assert!(rx.recv_timeout(std::time::Duration::from_secs(10)).is_ok(), "pictures flow");
        let state = svc.call("get_view_state", &json!({}), 2)["result"]["View"].clone();
        assert_eq!((state["mode"].clone(), state["stage"].clone(), state["target_type"].clone()), (json!("solar_sys"), json!("RTSP"), json!("moon")));
        assert_eq!(svc.call("iscope_stop_view", &json!({}), 3)["code"], 0);
    }

    #[test]
    fn a_solar_sys_view_keeps_its_exposure_on_a_bright_disc_until_the_app_changes_it() {
        // a scenery view would lengthen or shorten the exposure to bring the mean to its target; the Moon's stays where it began
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let open: Opener = Box::new(move |_| {
            let seen = seen.clone();
            Ok(Box::new(move |set| {
                seen.lock().unwrap().extend(set);
                std::thread::sleep(std::time::Duration::from_millis(20));
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![BLACK; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
            }))
        });
        let video = Arc::new(VideoHub::default());
        let rx = video.subscribe();
        let svc = ViewService::new(Arc::new(Hub::default()), open, video, encoders());
        svc.call("iscope_start_view", &json!({"mode": "solar_sys", "target_type": "moon"}), 1);
        for _ in 0..8 {
            rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        }
        assert!(asked.lock().unwrap().is_empty(), "an all-black frame would drive auto exposure up: {:?}", asked.lock().unwrap());
        // the app's own exposure still reaches the camera
        svc.call("set_setting", &json!({"manual_exp": true}), 2);
        assert_eq!(svc.call("set_setting", &json!({"isp_exp_ms": 2.0}), 3)["code"], 0);
        let t = Instant::now();
        while !asked.lock().unwrap().iter().any(|c| c.0 == 2000) && t.elapsed() < std::time::Duration::from_secs(5) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(asked.lock().unwrap().iter().any(|c| c.0 == 2000), "{:?}", asked.lock().unwrap());
        svc.shutdown();
    }

    /// An opener whose source records every exposure change it is given.
    fn recording_open(changes: Arc<Mutex<Vec<(u64, u32)>>>) -> Opener {
        Box::new(move |_| {
            let changes = changes.clone();
            let source: Source = Box::new(move |change| {
                if let Some(c) = change {
                    changes.lock().unwrap().push(c);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![1; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
            });
            Ok(source)
        })
    }

    fn wait_for(changes: &Arc<Mutex<Vec<(u64, u32)>>>, want: (u64, u32)) -> bool {
        let t = std::time::Instant::now();
        while t.elapsed() < std::time::Duration::from_secs(5) {
            if changes.lock().unwrap().contains(&want) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn a_solar_sys_view_takes_the_apps_manual_exposure_and_gain() {
        let changes = Arc::new(Mutex::new(Vec::new()));
        let svc = service(Arc::new(Hub::default()), recording_open(changes.clone()));
        svc.call("iscope_start_view", &json!({"mode": "solar_sys", "target_type": "moon"}), 1);
        // turning it on answers with what is in use: the fixed start
        let on = svc.call("set_setting", &json!({"manual_exp": true}), 2);
        assert_eq!(on["code"], 0);
        assert_eq!(on["result"]["isp_exp_ms"], SOLAR_START.0 as f64 / 1000.0);
        assert_eq!(svc.call("set_setting", &json!({"isp_exp_ms": 2.0}), 3)["code"], 0);
        assert!(wait_for(&changes, (2000, SOLAR_START.1)), "the exposure reached the source: {:?}", changes.lock().unwrap());
        assert_eq!(svc.call("set_setting", &json!({"isp_gain": 140.0}), 4)["code"], 0);
        assert!(wait_for(&changes, (2000, 48)), "the gain reached the source: {:?}", changes.lock().unwrap());
        svc.call("iscope_stop_view", &json!({}), 5);
    }

    #[test]
    fn a_new_solar_sys_view_starts_again_at_the_fixed_exposure() {
        let changes = Arc::new(Mutex::new(Vec::new()));
        let svc = service(Arc::new(Hub::default()), recording_open(changes.clone()));
        svc.call("iscope_start_view", &json!({"mode": "solar_sys"}), 1);
        svc.call("set_setting", &json!({"manual_exp": true}), 2);
        svc.call("set_setting", &json!({"isp_exp_ms": 3.0}), 3);
        svc.call("iscope_stop_view", &json!({}), 4);
        svc.call("iscope_start_view", &json!({"mode": "solar_sys"}), 5);
        let on = svc.call("set_setting", &json!({"manual_exp": true}), 6);
        assert_eq!(on["result"]["isp_exp_ms"], SOLAR_START.0 as f64 / 1000.0);
        svc.call("iscope_stop_view", &json!({}), 7);
    }

    #[test]
    fn a_star_view_still_refuses_settings() {
        let svc = service(Arc::new(Hub::default()), fake_open());
        svc.call("iscope_start_view", &json!({"mode": "star"}), 1);
        assert_eq!(svc.call("set_setting", &json!({"manual_exp": true}), 2)["code"], 207);
        svc.call("iscope_stop_view", &json!({}), 3);
    }

    #[test]
    fn a_solar_sys_start_with_a_target_is_still_refused_here() {
        let svc = service(Arc::new(Hub::default()), fake_open());
        let r = svc.call("iscope_start_view", &json!({"mode": "solar_sys", "target_ra_dec": [5.5, -5.4]}), 1);
        assert_eq!(r["code"], 207);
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
                Ok(RawFrame { width: 1920, height: 1080, data: vec![500; 1920 * 1080].into() })
            }))
        });
        let hub = Arc::new(Hub::default());
        let svc = service(hub.clone(), open);
        assert_eq!(svc.call("iscope_start_view", &json!({}), 1)["code"], 0);
        let t = Instant::now();
        while svc.call("get_view_state", &json!({}), 2)["result"]["View"]["state"] != "fail" {
            assert!(t.elapsed().as_secs() < 20, "the view never failed");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // the state flips a moment before the events are queued: wait for them (a loaded machine showed the gap)
        let mut ev = json!([]);
        while ev.as_array().unwrap().is_empty() {
            assert!(t.elapsed().as_secs() < 20, "the view failed but sent no event");
            ev = svc.call("poll_events", &json!({}), 3)["result"].clone();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(ev.as_array().unwrap().iter().map(|e| e["state"].clone()).collect::<Vec<_>>(), vec![json!("fail"), json!("fail")]);
        assert!(hub.latest().is_none(), "a failed view has no current picture either");
        assert_eq!(svc.call("poll_events", &json!({}), 4)["result"], json!([]));
        assert_eq!(svc.call("iscope_start_view", &json!({}), 5)["code"], 0, "a failed view can be started again");
        svc.shutdown();
    }

    #[test]
    fn a_start_with_a_target_is_refused_because_nothing_here_slews() {
        let svc = service(Arc::new(Hub::default()), fake_open());
        let goto = json!({"mode": "star", "target_ra_dec": [5.5, -5.4], "target_name": "M42"});
        assert_eq!(svc.call("iscope_start_view", &goto, 1)["code"], 207);
        // -1, -1 is the client's way to say "where the scope already points"
        assert_eq!(svc.call("iscope_start_view", &json!({"mode": "star", "target_ra_dec": [-1.0, -1.0]}), 2)["code"], 0);
        // and it is refused while a view runs too, not answered as that view's start
        assert_eq!(svc.call("iscope_start_view", &goto, 3)["code"], 207);
        svc.call("iscope_stop_view", &json!({}), 4);
    }

    #[test]
    fn a_recording_that_ends_by_itself_is_reported_and_another_can_start() {
        let a = album("selfend");
        let video = Arc::new(VideoHub::default());
        let svc = ViewService::new(Arc::new(Hub::default()), fake_open(), video.clone(), encoders()).with_album(a.clone());
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        svc.call("start_record_avi", &json!({"raw": false}), 2);
        std::thread::sleep(std::time::Duration::from_millis(1000));
        // the writer loses its pictures, as it gives up when the disk fills
        video.clear();
        until(&svc, |e| e["Event"] == "AviRecord" && e["state"] == "cancel");
        assert_eq!(svc.call("start_record_avi", &json!({"raw": false}), 3)["code"], 0);
        svc.shutdown();
        let _ = std::fs::remove_dir_all(a);
    }

    #[test]
    fn a_focus_sweep_outlives_a_zoom_change() {
        let (svc, _) = bench(1500);
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        svc.call("start_auto_focuse", &json!({}), 2);
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert_eq!(svc.call("set_setting", &json!({"rtsp_roi_index": 1}), 3)["code"], 0);
        let events = until_focus_ends(&svc);
        assert!(events.iter().any(|e| e["Event"] == "AutoFocus" && e["state"] == "complete"), "{events:?}");
        svc.shutdown();
    }

    #[test]
    fn stopping_the_view_cancels_a_focus_sweep_and_puts_the_focuser_back() {
        let (svc, bench) = bench(1500);
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        svc.call("start_auto_focuse", &json!({}), 2);
        let t = Instant::now();
        while bench.position() == Some(1500) {
            assert!(t.elapsed().as_secs() < 60, "the sweep never moved");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        svc.call("iscope_stop_view", &json!({}), 3);
        let events = until_focus_ends(&svc);
        assert!(events.iter().any(|e| e["Event"] == "AutoFocus" && e["state"] == "cancel"), "{events:?}");
        assert_eq!(bench.position(), Some(1500));
        svc.shutdown();
    }

    #[test]
    fn the_zoom_chosen_is_kept_for_the_next_view() {
        let svc = service(Arc::new(Hub::default()), fake_open());
        svc.call("iscope_start_view", &json!({"mode": "scenery"}), 1);
        svc.call("set_setting", &json!({"rtsp_roi_index": 1}), 2);
        svc.call("iscope_stop_view", &json!({}), 3);
        let r = svc.call("iscope_start_view", &json!({"mode": "scenery"}), 4);
        assert_eq!(r["events"][1]["roi_index"], 1, "{r}");
        svc.shutdown();
    }

    #[test]
    fn save_frame_writes_a_frame_exposed_after_the_request() {
        let file = std::env::temp_dir().join(format!("freestar-solveraw-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let made = Arc::new(AtomicU32::new(0));
        let count = made.clone();
        let open: Opener = Box::new(move |_| {
            let count = count.clone();
            Ok(Box::new(move |_| {
                // counted as the exposure starts: a count made at its end lags by the time it takes to build the frame
                let n = count.fetch_add(1, Ordering::SeqCst) + 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![n as u16; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
            }))
        });
        let svc = service(Arc::new(Hub::default()), open).with_frame_file(file.clone());
        assert_eq!(svc.call("save_frame", &json!({}), 1)["code"], 207, "no view");
        svc.call("iscope_start_view", &json!({"mode": "star"}), 2);
        // ask just as an exposure starts, so that one is surely in flight
        let seen = made.load(Ordering::SeqCst);
        let t = Instant::now();
        while made.load(Ordering::SeqCst) == seen {
            assert!(t.elapsed().as_secs() < 60, "no frames");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let before = made.load(Ordering::SeqCst);
        let r = svc.call("save_frame", &json!({}), 3);
        assert_eq!((r["code"].clone(), r["result"]["exposure_ms"].clone()), (json!(0), json!(500)), "{r}");
        let b = std::fs::read(&file).unwrap();
        let word = |i: usize| u16::from_le_bytes([b[i * 2], b[i * 2 + 1]]);
        assert_eq!((u32::from(word(0)), u32::from(word(1))), (SENSOR_WIDTH, SENSOR_HEIGHT));
        assert_eq!(b.len(), 4 + (SENSOR_WIDTH * SENSOR_HEIGHT) as usize * 2);
        assert!(u32::from(word(2)) > before, "frame {} had started when asked ({before})", word(2));
        svc.shutdown();
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_camera_that_fails_while_save_frame_waits_ends_the_wait_at_once() {
        // review R16: the wait for the frame ran its full 20 s, and the control socket serves one request at a time, so the stop that came
        // meanwhile queued behind it
        let file = std::env::temp_dir().join(format!("freestar-failwait-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let dead = Arc::new(AtomicBool::new(false));
        let d = dead.clone();
        let open: Opener = Box::new(move |_| {
            let d = d.clone();
            Ok(Box::new(move |_| {
                std::thread::sleep(std::time::Duration::from_millis(20));
                if d.load(Ordering::SeqCst) {
                    return Err(CaptureError::NoNode);
                }
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![500; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
            }))
        });
        let svc = service(Arc::new(Hub::default()), open).with_frame_file(file.clone());
        svc.call("iscope_start_view", &json!({"mode": "star"}), 1);
        std::thread::sleep(std::time::Duration::from_millis(150));
        dead.store(true, Ordering::SeqCst);
        let t = Instant::now();
        let r = svc.call("save_frame", &json!({}), 2);
        assert_eq!(r["code"], 207, "{r}");
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "the wait for a frame outlived the camera: {:?}", t.elapsed());
        svc.shutdown();
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn save_frame_works_in_a_moon_view_at_the_views_gain_and_puts_its_exposure_back() {
        let file = std::env::temp_dir().join(format!("freestar-solarframe-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let changes = Arc::new(Mutex::new(Vec::new()));
        let svc = service(Arc::new(Hub::default()), recording_open(changes.clone())).with_frame_file(file.clone()).with_star_gain(80);
        svc.call("iscope_start_view", &json!({"mode": "solar_sys", "target_type": "moon"}), 1);
        std::thread::sleep(std::time::Duration::from_millis(100));
        // an exposure that is not the view's own, so that the change and the way back can be told apart
        let r = svc.call("save_frame", &json!({"exposure_ms": 2}), 2);
        assert_eq!((r["code"].clone(), r["result"]["exposure_ms"].clone()), (json!(0), json!(2)), "{r}");
        assert!(file.exists());
        // the Moon is taken at the view's own gain (the lowest), not the star view's 80, and the view's own exposure comes back
        assert!(wait_for(&changes, SOLAR_START));
        let seen = changes.lock().unwrap().clone();
        assert_eq!((seen.first(), seen.last()), (Some(&(2_000, SOLAR_START.1)), Some(&SOLAR_START)), "{seen:?}");
        // a frame of stars in a Moon view takes the star view's gain: at the Moon's own none would show
        assert_eq!(svc.call("save_frame", &json!({"exposure_ms": 2000, "stars": true}), 4)["code"], 0);
        let seen = changes.lock().unwrap().clone();
        assert!(seen.contains(&(2_000_000, 80)), "{seen:?}");
        svc.call("iscope_stop_view", &json!({}), 3);
        svc.shutdown();
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn save_frame_with_an_exposure_takes_that_exposure_once_and_puts_the_view_back() {
        let file = std::env::temp_dir().join(format!("freestar-solveexp-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let changes: Arc<Mutex<Vec<(u64, u32)>>> = Arc::default();
        let log = changes.clone();
        let open: Opener = Box::new(move |_| {
            let log = log.clone();
            let mut exposure_us = STAR_EXPOSURE_US;
            Ok(Box::new(move |change| {
                if let Some(c) = change {
                    log.lock().unwrap().push(c);
                    exposure_us = c.0;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
                // each pixel says what exposure (ms) the frame had, so the saved frame shows which setting it was taken at
                Ok(RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![(exposure_us / 1000) as u16; (SENSOR_WIDTH * SENSOR_HEIGHT) as usize].into() })
            }))
        });
        let svc = service(Arc::new(Hub::default()), open).with_frame_file(file.clone()).with_star_gain(80);
        svc.call("iscope_start_view", &json!({"mode": "star"}), 2);
        std::thread::sleep(std::time::Duration::from_millis(100));
        let word = |file: &std::path::Path| {
            let b = std::fs::read(file).unwrap();
            u16::from_le_bytes([b[4], b[5]])
        };
        // no exposure asked: the view's own, and the camera is not touched
        let r = svc.call("save_frame", &json!({}), 3);
        assert_eq!((r["code"].clone(), r["result"]["exposure_ms"].clone()), (json!(0), json!(500)), "{r}");
        assert_eq!(word(&file), 500);
        assert!(changes.lock().unwrap().is_empty(), "{:?}", changes.lock().unwrap());
        // an exposure asked (stock solves a goto on 2 s frames): the frame saved was taken at it
        let r = svc.call("save_frame", &json!({"exposure_ms": 2000}), 4);
        assert_eq!((r["code"].clone(), r["result"]["exposure_ms"].clone()), (json!(0), json!(2000)), "{r}");
        assert_eq!(word(&file), 2000, "the saved frame was not taken at the asked exposure");
        assert_eq!(changes.lock().unwrap().first(), Some(&(2_000_000, 80)));
        // and the view goes back to its own exposure
        let t = Instant::now();
        while changes.lock().unwrap().last() != Some(&(STAR_EXPOSURE_US, 80)) && t.elapsed() < std::time::Duration::from_secs(2) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(changes.lock().unwrap().last(), Some(&(STAR_EXPOSURE_US, 80)), "{:?}", changes.lock().unwrap());
        svc.shutdown();
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_camera_that_will_not_open_is_an_error_and_leaves_no_view() {
        let svc = service(Arc::new(Hub::default()), Box::new(|_| Err(CaptureError::NoNode)));
        assert_eq!(svc.call("iscope_start_view", &json!({}), 1)["code"], 207);
        assert_eq!(svc.call("get_view_state", &json!({}), 2)["result"], json!({}));
    }
}
