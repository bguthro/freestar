//! The live stack service: starts a stack from the camera's frames, grows it, saves the sub-frames and the stack in the album.
//!
//! Methods (`call`): `iscope_start_stack {restart, target_name, exposure_ms, ra_dec (of date, as stock gives it; the solver gets it as J2000), register}`, `iscope_stop_stack`,
//! `get_stack_info`, `get_stack_state` (the `Stack` object of the view state, and the `target_name`), `save_stack`, `compose_mosaic`, `clear_stack`, and `poll_events`
//! (the events since the last poll). The front maps stock's names onto these at the switch-over.

use crate::calib::{self, Enabled, Kind};
use crate::calibrate::{flat_gain, master, Mosaic};
use crate::darks;
use crate::debayer::Method;
use crate::error::StackError;
use crate::fits::{to_bytes_with, write_new, Meta, Sky};
use crate::live::{LiveStack, Outcome};
use crate::metrics::{reason_label, StackMetrics};
use crate::debayer::Rgb;
use crate::register::Pose;
use freestar_camera::error::CaptureError;
use freestar_camera::fits::{to_bytes as sub_bytes, Meta as SubMeta};
use freestar_camera::frame::{rotate_cw, RawFrame};
use freestar_solver::extract::{Detections, Quality};

/// How many stars the one extraction of a stacked frame looks for: the quality gate takes all of them, the solver and the registration the brightest
/// `live::STARS`. (The stars are cut by brightness after they are all found, so the first 60 of 100 are the 60 of a search for 60.)
const STACK_STARS: usize = 100;
use freestar_solver::fits::{Frame, Header};
use freestar_events::stack as ev;
use freestar_events::stack::{auto_focus, AutoFocus};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Reads the next camera frame (sensor orientation); an error ends the stack.
pub type Source = Box<dyn FnMut() -> Result<RawFrame, CaptureError> + Send>;
/// Opens the camera stream at (exposure in microseconds, stock gain).
pub type Opener = Box<dyn Fn(u64, u32) -> Result<Source, CaptureError> + Send + Sync>;
/// Gives a frame's pose from its pixels and the pointing hint, or the reason it did not solve.
/// Solves a frame given its stars (found once for everything that wants them) and the hint.
pub type Solve = Box<dyn FnMut(&Frame, &Detections, Option<(f64, f64)>) -> Result<Pose, &'static str> + Send>;

const DEFAULT_EXPOSURE_MS: u64 = 10_000;
const STOCK_GAIN: u32 = 80;
/// The filter in a frame's file name, as stock names it.
/// The sweep's points as stock's focus graph has them (what the app draws).
fn curve_of(points: &[(i64, f64)]) -> Value {
    let (x0, x1) = points.iter().fold((i64::MAX, i64::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
    let (y0, y1) = points.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
    json!({"x_scale": [x0 - 10, x1 + 10], "y_scale": [y0 - 5.0, y1 + 5.0], "points": points, "status_flag": 1})
}

fn filter_name(lp: bool) -> &'static str {
    if lp { "LP" } else { "IRCUT" }
}
const KAPPA: f32 = 3.5;

/// A bias or flat master is the median of this many frames.
const CALIB_FRAMES: usize = 9;
/// A hot-pixel map is made from the median of this many darks.
const HPC_FRAMES: usize = 5;
/// The exposure of a bias when the request gives none, and the first trial of a flat's.
const BIAS_EXPOSURE_US: u64 = 1_000;
const FLAT_FIRST_US: u64 = 10_000;
/// The exposures a flat's trials may reach, and how many trials there are.
const FLAT_EXPOSURE_US: (u64, u64) = (200, 5_000_000);
const FLAT_TRIES: usize = 6;
/// The mean ADU a frame must have when the request gives no window (the flat's is the spec's).
const FLAT_WINDOW: (u64, u64) = (10_000, 40_000);
const BIAS_WINDOW: (u64, u64) = (0, 4_096);

/// How long a frame may take to arrive after its exposure ends.
const READOUT: Duration = Duration::from_millis(500);
const STEP_LIMIT: Duration = Duration::from_secs(30);

/// The state shared with the worker.
struct Shared {
    /// Since when the mount has been still (in the future while it moves): a frame whose exposure began before this has trails.
    still_since: Option<Instant>,
    /// The mount moves reported, ever: whoever follows the drift starts a new stretch at each.
    moves: u64,
    live: LiveStack,
    working: bool,
    started: Option<Instant>,
    target: String,
    /// The stamp of the first frame of this stack, for the stack file's name.
    first_stamp: String,
    events: Vec<Value>,
    /// What the worker is doing: `stack`, `dark` or `exposure`.
    job: &'static str,
    /// Cuts the camera connection (set with `with_camera_cancel`): a dark, exposure or focus run lets go of it when it ends.
    release: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The camera failed under the running stack: `working` is false and the state reads `fail` until the next start.
    failed: bool,
    /// The master dark in use by the stack: its name relative to the album.
    dark_name: Option<String>,
    /// The flat in use by the stack: its file name.
    flat_name: Option<String>,
    /// The filter the stack began under, for its file name.
    filter: &'static str,
    /// The exposure the stack in `live` was taken at: frames of another exposure cannot join it.
    exposure_ms: u64,
}

/// Runs `add` with the state locked, leaving a copy of the state for the readers meanwhile.
fn while_adding<T>(shared: &Mutex<Shared>, seen: &Mutex<Option<Value>>, add: impl FnOnce(&mut Shared) -> T) -> T {
    let mut s = shared.lock().unwrap();
    *seen.lock().unwrap() = Some(StackService::stack_json(&s));
    let out = add(&mut s);
    *seen.lock().unwrap() = None;
    out
}

/// Bytes free on the partition holding a directory, or `None` when unknown.
type FreeSpace = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

/// Opens the focuser for one auto-focus run.
/// Where an auto-focus sweep is centered: stock's factory focus position, or None when it is not known.
pub type FocusCenter = Arc<dyn Fn() -> Option<i64> + Send + Sync>;

pub type FocuserOpener = Arc<dyn Fn() -> Result<Box<dyn crate::focus::Focuser + Send>, &'static str> + Send + Sync>;

/// An auto-focus sweep: 9 positions, `FOCUS_STEP` apart, centered on the factory focus when it is known, else on where the focuser is (clipped to its travel), 500 ms frames as stock's focus uses (a sparse field gets one longer repeat).
const FOCUS_RANGE: i64 = 160;
const FOCUS_STEP: i64 = 40;
const FOCUS_EXPOSURE_MS: u64 = 500;
/// The frames of the one repeat of a sweep that found too few stars: a sparse field has 1 to 4 in the short ones (D94).
const FOCUS_SPARSE_EXPOSURE_MS: u64 = 2_000;
/// Frames to drop after a focuser move: the camera's three capture buffers and the one stuck mid-write in the socket were all taken
/// before it, and one more for margin.
const FOCUS_STALE_FRAMES: usize = 5;

/// Where the mount points, degrees of date, if it can say.
/// The frame count of a continuous capture, if the app has asked for one.
type CaptureMode = Arc<dyn Fn() -> Option<u32> + Send + Sync>;
/// How good a frame is (see `freestar_solver::extract::frame_quality`); a frame judged poor is left out of the stack.
type Measure = Arc<dyn Fn(&Detections) -> Quality + Send + Sync>;

/// The app's two stack flags: `all` is stock's `save_discrete_frame` (every frame is saved, failed ones too), `ok` is
/// `save_discrete_ok_frame` (the frames that stacked are saved).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SaveFlags {
    pub all: bool,
    pub ok: bool,
}

impl SaveFlags {
    /// Whether a frame goes to the album. Flags that could not be read (`None`) keep every frame.
    fn keep(flags: Option<SaveFlags>, stacked: bool) -> bool {
        flags.is_none_or(|f| f.all || (stacked && f.ok))
    }
}

type MountHint = Arc<dyn Fn() -> Option<(f64, f64)> + Send + Sync>;

pub struct StackService {
    album: PathBuf,
    open: Arc<Opener>,
    solve: Arc<Mutex<Solve>>,
    /// Searches the whole sky, for a goto whose mount does not know where it points (`solve_frame` with `wide`).
    wide: Option<Arc<Mutex<Solve>>>,
    shared: Arc<Mutex<Shared>>,
    /// The stack state as it was before the frame now being added: the state is locked for the seconds that takes.
    seen: Arc<Mutex<Option<Value>>>,
    worker: Mutex<Option<(Arc<AtomicBool>, std::thread::JoinHandle<()>)>>,
    /// Held by a stack worker while it processes a frame: a stop waits for that, never for the exposure in flight.
    busy: Arc<Mutex<()>>,
    /// Where the mount points (degrees, of date), for a start that carries no `ra_dec`.
    mount_hint: Option<MountHint>,
    /// The frame count of the app's continuous capture (stock's `stack.capt_num` while `stack.cont_capt` is on); None: stack until stopped.
    capture_mode: Option<CaptureMode>,
    /// Judges each frame before it is solved; None: no quality gate.
    measure: Option<Measure>,
    /// The app's flags for which frames are saved, read once when a stack starts; None: every frame is saved.
    save_flags: Option<Arc<dyn Fn() -> Option<SaveFlags> + Send + Sync>>,
    /// Where the view daemon leaves the frame `solve_frame` solves.
    solve_file: Option<PathBuf>,
    /// Where the picture the app is shown is kept, for the view daemon to send.
    preview: Option<PathBuf>,
    /// Bumped when the preview is removed, so a render that started before never brings it back.
    preview_made_for: Arc<Mutex<u64>>,
    /// A stop is saving its stack: the preview holds between its passes.
    saving: Arc<AtomicBool>,
    /// The app's background-gradient removal (stock's `stack.dbe_enable`), for that picture only.
    dbe: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// The app's light-pollution filter (stock's `stack_lenhance`), for the frames' names.
    lp_filter: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// The app's stack exposure in ms (stock's `exp_ms.stack_l`), for a start that names none.
    stack_exposure: Option<Arc<dyn Fn() -> Option<u64> + Send + Sync>>,
    /// Cuts the connection to the camera daemon, so an exposure in flight is given up and a stop does not wait for it.
    camera_cancel: Option<Arc<dyn Fn() + Send + Sync>>,
    temperature: Arc<dyn Fn() -> Option<f64> + Send + Sync>,
    free_space: FreeSpace,
    focuser: Option<FocuserOpener>,
    focus_center: Option<FocusCenter>,
    metrics: Arc<StackMetrics>,
    tracer: Option<Arc<freestar_telemetry::Tracer>>,
}

/// `YYYYMMDD-HHMMSS` in UTC.
fn stamp(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn valid_target(t: &str) -> bool {
    // the name is a folder in the album and goes in the FITS OBJECT card, so it may not climb out of the album or name a hidden or odd file;
    // everything else the app can send ("NGC 7000", "Barnard's Galaxy", "Heart (IC 1805)") is kept as written
    !t.is_empty() && t.len() <= 64 && t.trim() == t && !t.starts_with('.') && !t.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
}

/// The camera frame as the solver and stacker read it: stock's orientation (GRBG, 1080 by 1920), with the header the solver needs.
fn solver_frame(raw: &RawFrame, exposure_s: f64, gain: u32, hint: Option<(f64, f64)>) -> Frame {
    let turned = rotate_cw(raw);
    Frame {
        width: turned.width as usize,
        height: turned.height as usize,
        pixels: turned.data.into_vec(),
        header: Header {
            bayer: Some("GRBG".into()),
            ra_deg: hint.map(|h| h.0),
            dec_deg: hint.map(|h| h.1),
            focal_mm: Some(250.0),
            pixel_um: Some(2.9),
            exptime_s: Some(exposure_s),
            gain: Some(gain),
            date_obs: None,
        },
    }
}

/// The SoC's thermal zone, in C: a metric only. It runs about 15 C above the sensor and does not track it.
fn soc_temperature() -> Option<f64> {
    let t = std::fs::read_to_string("/sys/class/thermal/thermal_zone0/temp").ok()?;
    Some(t.trim().parse::<f64>().ok()? / 1000.0)
}

/// True while the stock imager, which owns the IMU, is running.
fn stock_imager_running() -> bool {
    std::fs::read_dir("/proc").into_iter().flatten().flatten().any(|e| std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim() == "zwoair_imager"))
}

/// The sensor temperature, in C, as stock reads it (what its dark masters are named by). While the stock imager runs (it owns the IMU, and
/// switching the IIO buffer off under it is not safe) it is asked for `get_sensor_temperature` on its loopback port; otherwise it is read from
/// the IMU. None when neither works: never a stand-in.
fn sensor_temperature() -> Option<f64> {
    if stock_imager_running() {
        return crate::stocktemp::ask(std::net::SocketAddr::from(([127, 0, 0, 1], 4700)), std::time::Duration::from_secs(2));
    }
    let dir = crate::imu::find(Path::new("/sys/bus/iio/devices"))?;
    crate::imu::temperature(&crate::imu::Dir(dir))
}

impl StackService {
    /// Reads the app's continuous-capture setting at each start: Some(n) stacks n frames and stops, in stock's events; None stacks until stopped.
    pub fn with_capture_mode(mut self, f: impl Fn() -> Option<u32> + Send + Sync + 'static) -> StackService {
        self.capture_mode = Some(Arc::new(f));
        self
    }

    /// Where the view daemon leaves a frame for `solve_frame`.
    pub fn with_solve_file(mut self, path: PathBuf) -> StackService {
        self.solve_file = Some(path);
        self
    }

    /// Solves the frame the view daemon left (and removes it), hinted by where it was meant to point: degrees of date in and out,
    /// RA in hours, as the mount speaks.
    fn solve_saved(&self, params: &Value) -> Result<Value, i64> {
        let (ra, dec) = params.get("ra").and_then(Value::as_f64).zip(params.get("dec").and_then(Value::as_f64)).ok_or(207i64)?;
        let exposure_s = params.get("exposure_ms").and_then(Value::as_u64).unwrap_or(0) as f64 / 1000.0;
        let (width, height, data) = self.take_saved_frame(251)?;
        let raw = RawFrame { width: u32::from(width), height: u32::from(height), data: data.into() };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        let hint = Some(crate::epoch::to_j2000(ra * 15.0, dec, now));
        let frame = solver_frame(&raw, exposure_s, STOCK_GAIN, hint);
        let solver = if params.get("wide").and_then(Value::as_bool) == Some(true) { self.wide.as_ref().ok_or(251i64)? } else { &self.solve };
        let det = Detections::new(&frame, STACK_STARS);
        let pose = (solver.lock().unwrap())(&frame, &det, hint).map_err(|why| {
            // the reason and the star count only (no position): a goto's `solve failed` says nothing about which it was
            eprintln!("freestar-stackd: solve_frame failed: {why}, {} stars", det.stars(STACK_STARS).len());
            251i64
        })?;
        let (ra, dec) = crate::epoch::of_date(pose.ra_deg, pose.dec_deg, now);
        // the roll too: polar alignment needs how the frame is turned, not only where it points
        Ok(json!({"ra": ra / 15.0, "dec": dec, "roll": crate::epoch::roll_of_date(pose.ra_deg, pose.dec_deg, pose.roll_deg, now)}))
    }

    /// Reads and removes the frame the view daemon left (width, height, then the pixels, all LE u16); `code` is the answer when there is none.
    fn take_saved_frame(&self, code: i64) -> Result<(u16, u16, Vec<u16>), i64> {
        let file = self.solve_file.as_ref().ok_or(code)?;
        let bytes = std::fs::read(file).map_err(|_| code)?;
        let _ = std::fs::remove_file(file);
        let words: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let [width, height, data @ ..] = words.as_slice() else { return Err(code) };
        if data.len() != usize::from(*width) * usize::from(*height) || data.is_empty() {
            return Err(code);
        }
        Ok((*width, *height, data.to_vec()))
    }

    /// Where the Moon's bright disc is in the frame the view daemon left, for the front's Moon centering.
    fn find_disc(&self) -> Result<Value, i64> {
        let (width, height, data) = self.take_saved_frame(207)?;
        Ok(match crate::disc::find(&data, usize::from(width), usize::from(height)) {
            Some(d) => json!({"found": true, "cx": d.cx, "cy": d.cy, "area": d.area, "touches_edge": d.touches_edge, "width": width, "height": height}),
            None => json!({"found": false}),
        })
    }

    /// The solver a `solve_frame` with `wide: true` uses (without one such a request answers 251).
    pub fn with_wide_solve(mut self, solve: Solve) -> StackService {
        self.wide = Some(Arc::new(Mutex::new(solve)));
        self
    }

    /// Writes the stack so far to `path` after each stacked frame: width and height as LE u16, then width x height x RGB LE u16.
    pub fn with_preview(mut self, path: PathBuf) -> StackService {
        self.preview = Some(path);
        self
    }

    /// Reads the app's DBE setting at each start: true removes the background gradient from the picture it is shown.
    pub fn with_camera_cancel(mut self, f: impl Fn() + Send + Sync + 'static) -> StackService {
        let f: Arc<dyn Fn() + Send + Sync> = Arc::new(f);
        self.shared.lock().unwrap().release = Some(f.clone());
        self.camera_cancel = Some(f);
        self
    }

    pub fn with_lp_filter(mut self, f: impl Fn() -> bool + Send + Sync + 'static) -> StackService {
        self.lp_filter = Some(Arc::new(f));
        self
    }

    pub fn with_stack_exposure(mut self, f: impl Fn() -> Option<u64> + Send + Sync + 'static) -> StackService {
        self.stack_exposure = Some(Arc::new(f));
        self
    }

    fn exposure_of(&self, params: &Value) -> u64 {
        let named = params.get("exposure_ms").and_then(Value::as_u64);
        named.or_else(|| self.stack_exposure.as_ref().and_then(|f| f()).filter(|ms| (1..=600_000).contains(ms))).unwrap_or(DEFAULT_EXPOSURE_MS)
    }

    fn filter(&self) -> &'static str {
        filter_name(self.lp_filter.as_ref().is_some_and(|f| f()))
    }

    pub fn with_quality(mut self, f: impl Fn(&Detections) -> Quality + Send + Sync + 'static) -> StackService {
        self.measure = Some(Arc::new(f));
        self
    }

    pub fn with_save_flags(mut self, f: impl Fn() -> Option<SaveFlags> + Send + Sync + 'static) -> StackService {
        self.save_flags = Some(Arc::new(f));
        self
    }

    pub fn with_dbe(mut self, f: impl Fn() -> bool + Send + Sync + 'static) -> StackService {
        self.dbe = Some(Arc::new(f));
        self
    }

    fn drop_preview(&self) {
        if let Some(path) = &self.preview {
            let mut made_for = self.preview_made_for.lock().unwrap();
            *made_for += 1;
            let _ = std::fs::remove_file(path);
        }
    }

    /// Gives a start with no `ra_dec` the position the mount reports (degrees of date), as the hint; None from it means no hint.
    pub fn with_mount_hint(mut self, f: impl Fn() -> Option<(f64, f64)> + Send + Sync + 'static) -> StackService {
        self.mount_hint = Some(Arc::new(f));
        self
    }

    /// Replaces where the temperature comes from (the tests').
    pub fn with_temperature(mut self, f: impl Fn() -> Option<f64> + Send + Sync + 'static) -> StackService {
        self.temperature = Arc::new(f);
        self
    }

    /// Centers auto-focus sweeps on this position (stock's factory focus); None from it means center on where the focuser is.
    pub fn with_focus_center(mut self, center: impl Fn() -> Option<i64> + Send + Sync + 'static) -> StackService {
        self.focus_center = Some(Arc::new(center));
        self
    }

    /// Gives the service a focuser to drive for `start_auto_focuse` (without one, that method answers 207).
    pub fn with_focuser(mut self, open: impl Fn() -> Result<Box<dyn crate::focus::Focuser + Send>, &'static str> + Send + Sync + 'static) -> StackService {
        self.focuser = Some(Arc::new(open));
        self
    }

    /// Replaces how free space on the album's partition is read (the tests').
    pub fn with_free_space(mut self, f: impl Fn(&Path) -> Option<u64> + Send + Sync + 'static) -> StackService {
        self.free_space = Arc::new(f);
        self
    }

    /// Exports a trace per frame (and per dark run) through `tracer`.
    pub fn with_tracer(mut self, tracer: Arc<freestar_telemetry::Tracer>) -> StackService {
        self.tracer = Some(tracer);
        self
    }

    /// Records this service's metrics in `registry` (otherwise they go to a private registry nobody reads).
    pub fn with_metrics(mut self, registry: Arc<freestar_telemetry::Registry>) -> StackService {
        self.metrics = Arc::new(StackMetrics::new(&registry));
        self
    }

    pub fn new(album: PathBuf, open: Opener, solve: Solve) -> StackService {
        let shared = Shared {
            live: LiveStack::new(KAPPA, Method::Bilinear, None),
            working: false,
            still_since: None,
            moves: 0,
            started: None,
            target: "Unknown".into(),
            first_stamp: String::new(),
            events: vec![],
            job: "stack",
            release: None,
            failed: false,
            dark_name: None,
            flat_name: None,
            filter: "",
            exposure_ms: 0,
        };
        StackService { album, open: Arc::new(open), solve: Arc::new(Mutex::new(solve)), wide: None, shared: Arc::new(Mutex::new(shared)), seen: Arc::default(), worker: Mutex::new(None), busy: Arc::new(Mutex::new(())), mount_hint: None, capture_mode: None, measure: None, save_flags: None, preview: None, preview_made_for: Arc::default(), saving: Arc::default(), dbe: None, lp_filter: None, stack_exposure: None, camera_cancel: None, solve_file: None, temperature: Arc::new(sensor_temperature), free_space: Arc::new(crate::subframe::free_bytes), focuser: None, focus_center: None, metrics: Arc::new(StackMetrics::new(&freestar_telemetry::Registry::new())), tracer: None }
    }

    fn stack_json(s: &Shared) -> Value {
        let lapse = s.started.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
        json!({"state": if s.working { "working" } else if s.failed { "fail" } else { "cancel" }, "lapse_ms": lapse, "frame_errcode": 0,
               "stacked_frame": s.live.stacked(), "dropped_frame": s.live.dropped(), "can_annotate": s.live.stacked() > 0,
               "offset": s.live.offset().map(|(x, y)| [x, y]),
               "sky": s.live.drift().map(|ra| json!({"ra": ra, "moves": s.moves, "moving": s.still_since.is_some_and(|t| t > Instant::now())})),
               "dark": s.dark_name, "flat": s.flat_name, "stacking": s.working && s.job == "stack", "target_name": s.target})
    }

    /// Events a poll took that could not be delivered go back before any that came since.
    fn unpoll(&self, mut events: Vec<Value>) {
        let mut s = self.shared.lock().unwrap();
        events.append(&mut s.events);
        s.events = events;
    }

    pub fn call(&self, method: &str, params: &Value, id: u64) -> Value {
        let result: Result<(Value, Vec<Value>), i64> = match method {
            "iscope_start_stack" => self.start(params).map(|e| (json!(0), e)),
            "iscope_stop_stack" => Ok((json!(0), self.stop())),
            "start_create_dark" => self.start_dark(params).map(|e| (json!(0), e)),
            "stop_create_dark" | "stop_exposure" => Ok((json!(0), self.stop_job())),
            "start_single_expose" | "start_exposure" => self.start_single(params).map(|e| (json!(0), e)),
            "start_auto_focuse" => self.start_focus(params).map(|e| (json!(0), e)),
            "stop_auto_focuse" => Ok((json!(0), self.stop_job())),
            "get_dark_files" => Ok((self.dark_files(), vec![])),
            "start_create_calib_frame" => self.start_calib(params).map(|e| (json!(0), e)),
            "start_create_hpc" => self.start_hpc().map(|e| (json!(0), e)),
            // the front's own stop of the run, and the app's `stop_func`
            "stop_create_hpc" => Ok((json!(0), self.stop_hpc())),
            // a bias or flat run has no stop method of its own
            "stop_func" if params.get("name").is_some_and(|n| n == "CreateCalibFrame") => {
                let running = self.shared.lock().unwrap().job == "calib";
                Ok((json!(0), if running { self.stop_job() } else { vec![] }))
            }
            "stop_func" if params.get("name").is_some_and(|n| n == "CreateHPC") => Ok((json!(0), self.stop_hpc())),
            "get_calib_frame" => self.calib_frames(params).map(|v| (v, vec![])),
            "set_calib_frame" => self.set_calib_frame(params).map(|()| (json!(0), vec![])),
            "restore_factory_calib_frame" => self.restore_calib().map(|v| (v, vec![])),
            // for the front's Initialise step: is this a continuous capture, and does the library hold a master for it
            "prepare_stack" => {
                let exposure_ms = self.exposure_of(params);
                let continuous = self.capture_mode.as_ref().and_then(|f| f()).is_some_and(|n| n > 0);
                // with darks switched off (`set_calib_frame`) there is none to make either
                let dark = !Enabled::load(&self.album).dark || darks::pick_readable(&self.album, exposure_ms as f64 / 1000.0, (self.temperature)(), STOCK_GAIN).is_some();
                Ok((json!({"continuous": continuous, "dark": dark, "exposure_ms": exposure_ms}), vec![]))
            }
            "get_job_state" => Ok((json!({"working": self.shared.lock().unwrap().working}), vec![])),
            "solve_frame" => self.solve_saved(params).map(|v| (v, vec![])),
            "get_annotate_result" => self.annotate(params).map(|v| (v, vec![])),
            "find_disc" => self.find_disc().map(|v| (v, vec![])),
            "get_stack_info" => {
                let s = self.shared.lock().unwrap();
                Ok(match s.live.size() {
                    Some((w, h)) if s.live.stacked() > 0 => (json!({"width": w, "height": h}), vec![]),
                    _ => (json!({"width": 0, "height": 0}), vec![]),
                })
            }
            "get_stack_state" => {
                let seen = self.seen.lock().unwrap().clone();
                Ok((seen.unwrap_or_else(|| StackService::stack_json(&self.shared.lock().unwrap())), vec![]))
            }
            "save_stack" => self.save().map(|name| (json!({"file": name}), vec![])),
            // the front asks when a mosaic plan ends; the picture takes seconds, so it is made on a thread and the control loop stays free
            "compose_mosaic" => self.compose_mosaic(params).map(|()| (json!(0), vec![])),
            "clear_stack" => {
                self.stop();
                // after the stop, which waits for a frame in progress, so nothing writes the picture back
                self.drop_preview();
                self.shared.lock().unwrap().live.clear();
                Ok((json!(0), vec![]))
            }
            // the front, around a step of the mount; a step that never reports its end is let go after a while
            "mount_moving" => {
                let now = Instant::now();
                let mut s = self.shared.lock().unwrap();
                s.still_since = Some(if params["moving"] == true { now + STEP_LIMIT } else { now });
                s.moves += u64::from(params["moving"] == true);
                Ok((json!(0), vec![]))
            }
            // (the control loop is serial: a poll that waited for the frame being added would hold up the state read behind it)
            "poll_events" if self.seen.lock().unwrap().is_some() => Ok((json!([]), vec![])),
            "poll_events" => Ok((json!(std::mem::take(&mut self.shared.lock().unwrap().events)), vec![])),
            _ => Err(103),
        };
        let mut r = json!({"jsonrpc": "2.0", "method": method, "id": id});
        match result {
            Ok((v, events)) => {
                r["code"] = json!(0);
                r["result"] = v;
                r["events"] = json!(events);
            }
            Err(code) => {
                r["code"] = json!(code);
                r["error"] = json!(match code {
                    103 => "method not found",
                    105 => "expected string param",
                    106 => "expected bool param",
                    220 => "fail to read file",
                    204 => "out of limit",
                    209 => "invalid value",
                    210 => "not supported",
                    524 => "function conflict",
                    203 => "equipment is moving",
                    259 => "stack is already running",
                    268 => "operation is in progress",
                    206 => "no stack to save",
                    _ => "fail to operate",
                });
            }
        }
        r
    }

    /// `get_annotate_result {file_path}` (or the name alone): the stars and catalog objects in a picture of the album. With no file (the app's live screen
    /// sends `{img_id: 65535}`, the latest) the live stack's picture.
    fn annotate(&self, params: &Value) -> Result<Value, i64> {
        let Some(named) = params.get("file_path").or_else(|| params.get(0)).or_else(|| params.as_str().map(|_| params)) else {
            return self.annotate_live(params);
        };
        let path = std::path::Path::new(named.as_str().filter(|p| !p.is_empty()).ok_or(105)?);
        // the client names the file, so it may only be one inside the album
        if !path.starts_with("MyWorks") || !path.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            return Err(220);
        }
        // the header only: stock's own files have a longer one than ours, and the pixels are not needed
        let mut head = Vec::new();
        std::fs::File::open(self.album.join(path)).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, 10 * 2880), &mut head)).map_err(|_| 220)?;
        crate::annotate::annotate(&head).ok_or(220)
    }

    fn annotate_live(&self, params: &Value) -> Result<Value, i64> {
        let (pose, (width, height)) = {
            let s = self.shared.lock().unwrap();
            s.live.reference().zip(s.live.size()).filter(|_| s.live.stacked() > 0).ok_or(207)?
        };
        let mut reply = crate::annotate::label(&crate::fits::wcs_of(&pose, width, height)).ok_or(207)?;
        if let Some(id) = params.get("img_id") {
            reply["image_id"] = id.clone();
        }
        Ok(reply)
    }

    fn start(&self, params: &Value) -> Result<Vec<Value>, i64> {
        let target = params.get("target_name").and_then(Value::as_str).unwrap_or("Unknown").to_string();
        if !valid_target(&target) {
            return Err(207);
        }
        let exposure_ms = self.exposure_of(params);
        if exposure_ms == 0 || exposure_ms > 600_000 {
            return Err(207);
        }
        // The app's coordinates are of date (stock's); the solver and the catalog are J2000.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        let hint = params
            .get("ra_dec")
            .and_then(Value::as_array)
            .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)))
            // the app sent none: where the mount points (the app's stack start carries no coordinates)
            .or_else(|| self.mount_hint.as_ref().and_then(|f| f()))
            .map(|(ra, dec)| crate::epoch::to_j2000(ra, dec, now));
        let cont: Option<u32> = self.capture_mode.as_ref().and_then(|f| f()).filter(|n| *n > 0);
        let (measure, flags) = (self.measure.clone(), self.save_flags.as_ref().and_then(|f| f()));
        let identity = params.get("register").and_then(Value::as_str) == Some("identity");
        // unix seconds at which the stack ends itself: a plan's, whose front may not live to stop it (D90)
        let until = params.get("until").and_then(Value::as_f64);
        {
            let s = self.shared.lock().unwrap();
            if s.working {
                // the spec: 259 for a second stack start; another job (a dark, a focus) has the camera: 203
                return Err(if s.job == "stack" { 259 } else { 203 });
            }
        }
        // Stock's `restart` true starts a new stack; without it a stopped stack goes on from where it was.
        let restart = params.get("restart").and_then(Value::as_bool).unwrap_or(true);
        let mut source = (self.open)(exposure_ms * 1000, STOCK_GAIN).map_err(|_| 207i64)?;
        let gain = STOCK_GAIN; // headers carry stock gain, as stock files do
        let filter = self.filter();
        // a stop-and-resume at another exposure cannot go on with the old stack (every frame would be refused as a size mismatch, review R21):
        // what it has is saved, and a new one begins
        let other_exposure = {
            let s = self.shared.lock().unwrap();
            !restart && s.target == target && s.live.stacked() > 0 && s.exposure_ms != exposure_ms
        };
        if other_exposure {
            let _ = self.save();
        }
        let hot = crate::hpc::read(&self.album);
        {
            let mut s = self.shared.lock().unwrap();
            s.exposure_ms = exposure_ms;
            if restart || other_exposure || s.target != target {
                self.drop_preview();
                s.live.clear();
                s.first_stamp.clear();
            }
            // loaded on every start, a resumed one too: the filter or the library may have changed since the stop
            {
                let enabled = Enabled::load(&self.album);
                let dark = if enabled.dark && params.get("use_dark").and_then(Value::as_bool).unwrap_or(true) {
                    darks::pick_readable(&self.album, exposure_ms as f64 / 1000.0, (self.temperature)(), gain)
                } else {
                    None
                };
                s.dark_name = dark.as_ref().map(|(e, _)| e.path.file_name().unwrap_or_default().to_string_lossy().to_string());
                let dark = dark.map(|(_, m)| m);
                // the flat of the filter in place
                let kind = Kind::flat(filter == filter_name(true));
                let master = enabled.flat.then(|| calib::read(&self.album, kind)).flatten();
                let bias = master.as_ref().and_then(|m| {
                    enabled.bias.then(|| calib::read(&self.album, Kind::Bias)).flatten().filter(|b| b.width == m.width && b.height == m.height)
                });
                // the pedestal comes off the flat (by the bias, else the dark) and off the frame (by the dark, else the bias); with
                // neither master it cannot, and dividing it would brighten the corners, so the flat is left out
                let flat = master.filter(|_| bias.is_some() || dark.is_some()).and_then(|m| {
                    flat_gain(&m, bias.as_ref().or(dark.as_ref())).map_err(|e| eprintln!("freestar-stackd: flat not used: {}", e.reason())).ok()
                });
                s.flat_name = flat.as_ref().map(|_| format!("{}.fit", kind.name()));
                // the frame's mapped hot pixels are filled from their neighbors, so the master's must be too: a warm one holds them
                // and would cut pits; a master is saved turned, the map is on the sensor's frame
                s.live.set_dark(dark.or(bias.filter(|_| flat.is_some())).map(|mut m| {
                    crate::hpc::repair(&mut m.data, m.width, &crate::hpc::turned(&hot, m.height, m.width));
                    m
                }));
                s.live.set_flat(flat);
                s.filter = filter;
            }
            s.job = "stack";
            s.failed = false;
            s.target = target.clone();
            s.working = true;
            s.started = Some(Instant::now());
        }
        let sub_dir = self.album.join("MyWorks").join(format!("{target}_sub"));
        let (shared, seen, solve, album) = (self.shared.clone(), self.seen.clone(), self.solve.clone(), self.album.clone());
        let (metrics, temperature, tracer, free_space) = (self.metrics.clone(), self.temperature.clone(), self.tracer.clone(), self.free_space.clone());
        let mut soc_read: Option<Instant> = None;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let busy = self.busy.clone();
        let camera_cancel = self.camera_cancel.clone();
        let (preview, preview_made_for) = (self.preview.clone(), self.preview_made_for.clone());
        let saving = self.saving.clone();
        let dbe = self.dbe.as_ref().is_some_and(|f| f());
        let exposure_s = exposure_ms as f64 / 1000.0;
        let handle = std::thread::spawn(move || {
            let pictures = sub_pictures(saving.clone());
            let (mut done_frames, mut died_with_frames, mut expired) = (0u32, false, false);
            // the picture for the app: how long the last one took to make, the one being made behind the stack, and whether a frame went without
            let render_took = Arc::new(AtomicU64::new(0));
            let mut rendering: Option<std::thread::JoinHandle<()>> = None;
            let mut stale = false;
            let render = |made_for: u64, span: Option<freestar_telemetry::Span>| {
                let saving = saving.clone();
                let job = shared.lock().unwrap().live.later();
                let (path, current, took) = (preview.clone(), preview_made_for.clone(), render_took.clone());
                move || {
                    let (_span, began) = (span, Instant::now());
                    if let Some((path, (image, _, _))) = path.zip(job.and_then(|job| job(0.0, dbe, &|| hold_while(&saving)))) {
                        let _ = write_preview(&path, &image, &current, made_for);
                    }
                    took.store(began.elapsed().as_micros() as u64, Ordering::SeqCst);
                }
            };
            while !flag.load(Ordering::SeqCst) {
                if until.is_some_and(|end| SystemTime::now().duration_since(UNIX_EPOCH).is_ok_and(|now| now.as_secs_f64() >= end)) {
                    expired = true;
                    break;
                }
                // the app's countdown to the frame; a normal stack announces later ones as the previous frame arrives, below
                if cont.is_some() || done_frames == 0 {
                    shared.lock().unwrap().events.extend(announce(exposure_ms));
                }
                let waited = Instant::now();
                let mut frame_span = tracer.as_ref().map(|t| t.root("frame"));
                let mut capture_span = frame_span.as_ref().map(|f| f.child("capture"));
                let Ok(raw) = source() else {
                    if !flag.load(Ordering::SeqCst) {
                        if let Some(c) = capture_span.as_mut() {
                            c.error("camera failed");
                        }
                        metrics.failed();
                        let mut s = shared.lock().unwrap();
                        s.working = false;
                        s.failed = true;
                        let lapse = s.started.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
                        let ev = ev::stack_fail_camera(lapse, u64::from(s.live.stacked()), u64::from(s.live.dropped()), s.live.stacked() > 0);
                        s.events.push(ev);
                        died_with_frames = s.live.stacked() > 0;
                    }
                    break;
                };
                // A stop while the exposure ran: its frame is dropped, not stacked. The lock is held while this frame is processed,
                // so a stop waits for that (a moment) and never for the exposure.
                let _frame = busy.lock().unwrap_or_else(|e| e.into_inner());
                if flag.load(Ordering::SeqCst) {
                    break;
                }
                // the mount moved during this exposure (a dither step): not stacked, saved or counted, and the app's countdown starts over
                {
                    let mut s = shared.lock().unwrap();
                    if s.still_since.is_some_and(|t| t.elapsed() < Duration::from_millis(exposure_ms) + READOUT) {
                        s.events.extend(announce(exposure_ms));
                        continue;
                    }
                }
                // The last frame of a continuous capture is in: the camera is not needed again, and its daemon serves one client at a
                // time, waiting on this connection (the stream drops here, but a second handle kept for stop holds it open) until it is
                // cut. The live view starts again when the terminal event is seen, so cut it now, before processing the frame.
                if cont.is_some_and(|n| done_frames + 1 >= n) {
                    if let Some(cancel) = &camera_cancel {
                        cancel();
                    }
                }
                let waited_until = Instant::now();
                metrics.capture(waited.elapsed());
                drop(capture_span);
                {
                    let mut s = shared.lock().unwrap();
                    s.events.push(ev::exposure_page("downloading"));
                    s.events.push(ev::exposure_page("complete"));
                    s.events.push(ev::exposure_run("complete", waited.elapsed().as_millis() as u64, exposure_ms as f64));
                    if cont.is_some() {
                        s.events.push(ev::stack_working_continuous(None, u64::from(done_frames) + 1));
                    } else {
                        // stock announces the next exposure before it reports this frame
                        s.events.extend(announce(exposure_ms));
                    }
                }
                if soc_read.is_none_or(|t| t.elapsed() >= Duration::from_secs(10)) {
                    soc_read = Some(Instant::now());
                    if let Some(c) = soc_temperature() {
                        metrics.soc(c);
                    }
                    if let Some(c) = temperature() {
                        metrics.sensor(c);
                    }
                }
                let when = stamp(SystemTime::now());
                // the mapped hot pixels are filled in; the saved sub-frame stays raw
                let repaired = (!hot.is_empty()).then(|| {
                    let mut data = raw.data.to_vec();
                    crate::hpc::repair(&mut data, raw.width as usize, &hot);
                    RawFrame { width: raw.width, height: raw.height, data: data.into() }
                });
                let frame = solver_frame(repaired.as_ref().unwrap_or(&raw), exposure_s, gain, hint);
                let mut solve_time = Duration::ZERO;
                let stack_span = frame_span.as_ref().map(|f| f.child("stack"));
                // the frame is binned and searched once: the quality gate, the solve and the registration all take their stars from this
                let det = Detections::new(&frame, STACK_STARS);
                let quality = measure.as_ref().map(|m| m(&det));
                let processing = Instant::now();
                let (outcome, add_time) = {
                    let mut solve = solve.lock().unwrap();
                    let began = Instant::now();
                    // the state lock is not held while the frame is solved: a solve can take 30 s, and a state read behind it times out (review R05)
                    let screened = {
                        let mut s = shared.lock().unwrap();
                        if s.first_stamp.is_empty() {
                            s.first_stamp = when.clone();
                        }
                        quality.and_then(|q| s.live.screen(q))
                    };
                    let solved = match screened {
                        Some(_) => None,
                        None if identity => Some(Ok(Pose { ra_deg: 0.0, dec_deg: 0.0, roll_deg: 0.0, scale_arcsec_per_px: 3.6 })),
                        None => {
                            let t = Instant::now();
                            let span = stack_span.as_ref().map(|s| s.child("solve"));
                            let r = solve(&frame, &det, hint);
                            drop(span);
                            solve_time = t.elapsed();
                            Some(r)
                        }
                    };
                    let outcome = match (screened, solved) {
                        (Some(poor), _) => Ok(poor),
                        (None, solved) => while_adding(&shared, &seen, |s| s.live.add_detected(frame, &det, |_| solved.expect("solved unless screened out"))),
                    };
                    (outcome, began.elapsed())
                };
                drop(stack_span);
                // The sub-frame goes to the album by the app's flags (every frame when they are unknown), once it is known whether it stacked.
                if SaveFlags::keep(flags, matches!(outcome, Ok(Outcome::Stacked))) && std::fs::create_dir_all(&sub_dir).is_ok() {
                    let _span = frame_span.as_ref().map(|f| f.child("save_sub"));
                    if let Ok(bytes) = sub_bytes(&raw, &SubMeta { exposure_s, gain, imagetyp: "Light".into(), filter: Some(filter.to_string()).filter(|f| !f.is_empty()), object: Some(target.clone()) }) {
                        // Two frames in one second (short exposures) get a counter on the name; a file is never overwritten,
                        // and a nearly full partition is left alone (the stack still goes on).
                        let head = format!("Light_{target}_{exposure_s:.1}s_{filter}");
                        match crate::subframe::save(&sub_dir, &head, &when, &bytes, &*free_space) {
                            crate::subframe::Saved::Yes(path) => {
                                let _ = pictures.send(path);
                            }
                            crate::subframe::Saved::NoRoom => metrics.unsaved("no_room"),
                            crate::subframe::Saved::Failed => metrics.unsaved("write_failed"),
                        }
                    }
                }
                // Written before the events, which are what make the app ask for it; unless making it takes longer than the exposure leaves
                // (6.4 s of an 8.6 s frame on the unit), when it is made behind the stack and the app gets the one before.
                if preview.is_some() && matches!(outcome, Ok(Outcome::Stacked)) {
                    if rendering.as_ref().is_some_and(|r| !r.is_finished()) {
                        stale = true;
                    } else {
                        stale = false;
                        let made_for = *preview_made_for.lock().unwrap();
                        let draw = render(made_for, frame_span.as_ref().map(|f| f.child("preview")));
                        let last = Duration::from_micros(render_took.load(Ordering::SeqCst));
                        let last_of_a_capture = cont.is_some_and(|n| done_frames + 1 >= n);
                        if !last.is_zero() && !last_of_a_capture && waited_until.elapsed() + last > Duration::from_secs_f64(exposure_s) {
                            rendering = Some(std::thread::spawn(draw));
                        } else {
                            draw();
                        }
                    }
                }
                let mut s = shared.lock().unwrap();
                let (state, dropped_reason) = match outcome {
                    Ok(Outcome::Stacked) => ("working", None),
                    Ok(Outcome::Dropped(r)) => ("working", Some(r)),
                    Err(_) => ("working", Some("size_mismatch")),
                };
                if let Some(f) = frame_span.as_mut() {
                    f.attr_int("exposure_ms", exposure_ms as i64);
                    f.attr_str("result", if dropped_reason.is_none() { "stacked" } else { "dropped" });
                    if let Some(r) = dropped_reason {
                        f.attr_str("reason", reason_label(r));
                    }
                    f.attr_int("frames", i64::from(s.live.stacked()));
                }
                // the first frame in is what every later one is aligned to: logged to judge how much a poor one costs a stack (D06)
                if dropped_reason.is_none() && s.live.stacked() == 1 {
                    if let Some(q) = quality {
                        eprintln!("freestar-stackd: first frame: {} stars, width {:.2}, elongation {:.2}", q.stars, q.width, q.elongation);
                    }
                }
                match dropped_reason {
                    None => metrics.stacked(solve_time, add_time.saturating_sub(solve_time), u64::from(s.live.stacked())),
                    Some(r) => {
                        metrics.dropped(r, solve_time);
                        eprintln!("freestar-stackd: frame dropped: {r} (stacked {}, dropped {})", s.live.stacked(), s.live.dropped());
                    }
                }
                let report = ev::stack_frame_report(
                    state,
                    s.started.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0),
                    if dropped_reason.is_some() { 263 } else { 0 },
                    u64::from(s.live.stacked()),
                    u64::from(s.live.dropped()),
                    s.live.stacked() > 0,
                    dropped_reason,
                );
                if cont.is_none() {
                    s.events.push(report);
                }
                // every stack: a frame_complete per frame
                done_frames += 1;
                // stock's report: a normal stack's has the processing time and no route
                let lapse = cont.is_none().then(|| processing.elapsed().as_millis() as u64);
                let frame_done = ev::stack_frame_complete(u64::from(s.live.stacked()), u64::from(s.live.dropped()), u64::from(done_frames), lapse, dropped_reason.is_some());
                s.events.push(frame_done);
                if let Some(n) = cont {
                    // the continuous capture ends after the nth
                    if done_frames >= n {
                        let end = if s.live.stacked() == 0 {
                            ev::stack_fail_continuous(u64::from(done_frames))
                        } else {
                            ev::stack_complete_continuous(u64::from(done_frames), u64::from(s.live.stacked()), u64::from(s.live.dropped()))
                        };
                        s.events.push(end);
                        s.working = false;
                        break;
                    }
                }
            }
            // nothing else would save this stack: the stop that comes later finds it no longer working (review R02)
            if died_with_frames {
                let _ = save_stack(&shared, &album);
            }
            // saved and reported as a stop would, then the camera is free
            if expired {
                let jpg = save_stack(&shared, &album).ok();
                let mut s = shared.lock().unwrap();
                s.working = false;
                let lapse = s.started.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
                let ended = ev::stack_report("cancel", lapse, -1, u64::from(s.live.stacked()), u64::from(s.live.dropped()), s.live.stacked() > 0, jpg.as_deref());
                s.events.push(ended);
            }
            if let Some(r) = rendering.take() {
                let _ = r.join();
            }
            // the last frames' picture, unless the stack was stopped or replaced
            if stale && !flag.load(Ordering::SeqCst) {
                let made_for = *preview_made_for.lock().unwrap();
                render(made_for, None)();
            }
        });
        self.metrics.stack_started();
        *self.worker.lock().unwrap() = Some((stop, handle));
        if cont.is_some() {
            // the front initializes first (dark, focus, wheel), then asks for the frames
            return Ok(vec![
                ev::stack_working_continuous(Some(0), 0),
                ev::stack_start(),
            ]);
        }
        let s = self.shared.lock().unwrap();
        Ok(vec![
            ev::stack_report("working", 0, -1, u64::from(s.live.stacked()), u64::from(s.live.dropped()), false, None),
            ev::stack_start(),
        ])
    }

    fn stop(&self) -> Vec<Value> {
        if self.shared.lock().unwrap().job != "stack" {
            return vec![];
        }
        let worker = self.worker.lock().unwrap().take();
        if let Some((flag, handle)) = worker {
            // Not joined while it stacks: the camera connection is cut so the exposure in flight is given up, and the worker sees the flag and drops it.
            flag.store(true, Ordering::SeqCst);
            if let Some(cancel) = &self.camera_cancel {
                cancel();
            }
            drop(self.busy.lock().unwrap_or_else(|e| e.into_inner()));
            // A stack that ended by itself (the camera died, or the last frame of a continuous capture) may still be saving, and the
            // process may be about to exit: that save is waited for.
            if !self.shared.lock().unwrap().working {
                let _ = handle.join();
            }
        }
        let was_working = {
            let mut s = self.shared.lock().unwrap();
            std::mem::replace(&mut s.working, false)
        };
        if !was_working {
            return vec![];
        }
        // A stopped stack with frames is saved, as stock's is: the stop event names the file.
        // a preview being made waits: it and the save each want every core, and the stop took a third longer for it (D78)
        self.saving.store(true, Ordering::SeqCst);
        let jpg = self.save().ok();
        self.saving.store(false, Ordering::SeqCst);
        let s = self.shared.lock().unwrap();
        let canceled = ev::stack_report(
            "cancel",
            s.started.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0),
            -1,
            u64::from(s.live.stacked()),
            u64::from(s.live.dropped()),
            s.live.stacked() > 0,
            jpg.as_deref(),
        );
        drop(s);
        // the frame in flight is reported as interrupted, then the stack as canceled, as stock does
        let ended = vec![
            ev::exposure_page_fail("interrupt", 514),
            ev::exposure_cancel(),
            canceled,
        ];
        self.shared.lock().unwrap().events.extend(ended.iter().cloned());
        ended
    }

    /// Writes the stack so far as `MyWorks/<target>/Stacked_<n>_<target>_<exposure>s_<filter>_<first stamp>.fit`; the name, relative to the album.
    fn save(&self) -> Result<String, i64> {
        save_stack(&self.shared, &self.album)
    }

    fn compose_mosaic(&self, params: &Value) -> Result<(), i64> {
        let name = params["name"].as_str().filter(|n| !n.is_empty()).ok_or(207i64)?.to_owned();
        let album = self.album.clone();
        // when the run began, unix seconds: tiles saved before it are an older run's
        let since = params["since"].as_f64().and_then(|s| Duration::try_from_secs_f64(s).ok()).and_then(|d| UNIX_EPOCH.checked_add(d));
        std::thread::Builder::new()
            .name("stackd-mosaic".into())
            .spawn(move || {
                let _guard = freestar_image_filer::imaging::convert_lock();
                match crate::mosaic::compose_album(&album, &name, since) {
                    Ok(saved) => eprintln!("freestar-stackd: mosaic composed: {saved}"),
                    Err(e) => eprintln!("freestar-stackd: mosaic not composed: {e}"),
                }
            })
            .map(|_| ())
            .map_err(|_| 207i64)
    }

    pub fn shutdown(&self) {
        self.stop();
        self.stop_job();
    }
}

/// Writes the `.jpg` and `_thn.jpg` stock puts beside each sub-frame, which the app previews from. Behind the stack, held while a stop
/// saves, and at a low priority, one at a time and from the file, so only names queue up; what is queued is still written after the stack ends.
fn sub_pictures(saving: Arc<AtomicBool>) -> std::sync::mpsc::Sender<PathBuf> {
    let (send, queue) = std::sync::mpsc::channel::<PathBuf>();
    std::thread::spawn(move || {
        // on Linux this lowers this thread only
        #[cfg(target_os = "linux")]
        // SAFETY: no memory is involved.
        unsafe {
            libc::nice(10);
        }
        for path in queue {
            // a stop is not kept waiting for a picture nobody is yet looking for
            hold_while(&saving);
            if let Ok(fits) = std::fs::read(&path) {
                write_pictures(&path, &fits);
            }
        }
    });
    send
}

/// The image filer's setting for whether `_thn.jpg` files may be written.
const FILER_CONFIG: &str = "/home/pi/freestar/image-filer.json";

/// The `.jpg` and `_thn.jpg` stock writes beside a stack file, with the image filer's stretch. A failure costs the pictures, not the stack
/// (the filer can still make them from the FITS).
pub fn write_pictures(fits_path: &Path, fits: &[u8]) {
    let _guard = freestar_image_filer::imaging::convert_lock();
    let Ok(image) = freestar_image_filer::fits::read(fits) else { return };
    write_pictures_of(fits_path, &image);
}

/// The same pictures from an image already in hand (the caller holds `convert_lock` if other conversions may run).
pub(crate) fn write_pictures_of(fits_path: &Path, image: &freestar_image_filer::imaging::Image) {
    use freestar_image_filer::{config, imaging};
    let Some(stem) = fits_path.to_str().and_then(|p| p.strip_suffix(".fit")) else { return };
    let thumbnails = config::read(Path::new(FILER_CONFIG)).thumbnails == config::ThumbPolicy::Write;
    let mut sizes = vec![(None, imaging::QUALITY_FULL)];
    if thumbnails {
        sizes.push((Some(imaging::THUMB_LONG_EDGE), imaging::QUALITY_THUMB));
    }
    let written = imaging::to_jpegs(image, &sizes).map_err(|_| ()).and_then(|jpegs| {
        jpegs.iter().zip([".jpg", "_thn.jpg"]).try_for_each(|(jpeg, tail)| std::fs::write(format!("{stem}{tail}"), jpeg).map_err(|_| ()))
    });
    if written.is_err() {
        eprintln!("freestar-stackd: could not write the picture beside a stack file");
    }
}

/// Waits for as long as `busy` is set.
fn hold_while(busy: &AtomicBool) {
    while busy.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The picture for the view daemon: width and height as LE u16, then each pixel's R, G, B as LE u16, scaled as the FITS is (a
/// missing pixel is 0). Written beside and renamed, so a reader never sees half of it.
fn write_preview(path: &Path, image: &Rgb, current: &Mutex<u64>, made_for: u64) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(4 + image.width * image.height * 6);
    out.extend_from_slice(&(image.width as u16).to_le_bytes());
    out.extend_from_slice(&(image.height as u16).to_le_bytes());
    for i in 0..image.width * image.height {
        for plane in &image.planes {
            // a NaN casts to 0
            out.extend_from_slice(&(plane[i].round() as u16).to_le_bytes());
        }
    }
    // two renders can overlap (a stack resumed while the one before is still drawn), so each writes a file of its own
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let part = path.with_extension(format!("part{}", SEQUENCE.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&part, out)?;
    // under the lock, so the picture is not removed between the check and the rename
    let current = current.lock().unwrap();
    if *current == made_for {
        std::fs::rename(part, path)
    } else {
        std::fs::remove_file(part)
    }
}

/// What stock sends as an exposure starts.
fn announce(exposure_ms: u64) -> [Value; 2] {
    [
        ev::exposure_run("working", 0, exposure_ms as f64),
        ev::exposure_page_start(exposure_ms * 1000, u64::from(STOCK_GAIN)),
    ]
}

/// Serves the control socket: one JSON request line per connection (`{"id","method","params"}`), one JSON reply line.
#[cfg(unix)]
/// A dark run's progress: a `DarkLibrary working` event each time the whole percent goes up.
struct Progress<'a> {
    shared: &'a Mutex<Shared>,
    count: u64,
    began: Instant,
    last: Mutex<u64>,
}

impl Progress<'_> {
    fn report(&self, percent: u64, frames: u64) {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if percent > *last {
            *last = percent;
            let lapse = self.began.elapsed().as_millis() as u64;
            StackService::event(self.shared, |_| ev::dark_library_working(self.count, frames, percent as f64, lapse));
        }
    }
}

pub fn serve_control(listener: &std::os::unix::net::UnixListener, svc: &StackService, stop: &AtomicBool) {
    use std::io::{BufRead, BufReader, Read, Write};
    let _ = listener.set_nonblocking(true);
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((mut s, _)) => {
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                let mut line = String::new();
                let ok = s.try_clone().ok().map(|c| BufReader::new(c.take(4096)).read_line(&mut line).is_ok()).unwrap_or(false);
                // a client that sent its request and left (the front's poll gave up at 8 s while a save held this thread) is not answered: a poll
                // would empty the queue into a closed socket (review R04). Only a poll is skipped; a stop that was sent is still carried out.
                let gone = {
                    let _ = s.set_nonblocking(true);
                    let gone = matches!((&s).read(&mut [0u8; 1]), Ok(0));
                    let _ = s.set_nonblocking(false);
                    gone
                };
                let reply = match serde_json::from_str::<Value>(line.trim()) {
                    Ok(v) if ok && gone && v.get("method").and_then(Value::as_str) == Some("poll_events") => continue,
                    Ok(v) if ok => {
                        let method = v.get("method").and_then(Value::as_str).unwrap_or("");
                        svc.call(method, v.get("params").unwrap_or(&Value::Null), v.get("id").and_then(Value::as_u64).unwrap_or(0))
                    }
                    _ => json!({"jsonrpc": "2.0", "error": "bad request", "code": 100}),
                };
                if writeln!(s, "{reply}").is_err() && reply["method"] == "poll_events" {
                    // nobody read them: back to the front of the queue
                    svc.unpoll(reply["result"].as_array().cloned().unwrap_or_default());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
}

/// Calibration and single exposures: jobs that share the worker slot with the stack (one camera user at a time).
impl StackService {
    fn begin_job(&self, job: &'static str) -> Result<(), i64> {
        let mut s = self.shared.lock().unwrap();
        if s.working {
            // the same dark or focus run again is 268 (stock, seen; the spec for a focus run); another job holding the camera: 203
            return Err(if s.job == job && job != "exposure" { 268 } else { 203 });
        }
        s.working = true;
        s.job = job;
        s.started = Some(Instant::now());
        Ok(())
    }

    fn spawn_job(&self, work: impl FnOnce(&AtomicBool) + Send + 'static) {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::spawn(move || {
            // every job ends by `finish`, which frees the camera in the same step as its last event
            work(&flag);
        });
        *self.worker.lock().unwrap() = Some((stop, handle));
    }

    /// A job's last event (`complete`, `fail` or `cancel`): the camera is free by the time anyone can see it, so a client that starts the
    /// next job on seeing it is never refused with 203.
    fn finish(shared: &Mutex<Shared>, make: impl FnOnce(u64) -> Value) {
        let mut s = shared.lock().unwrap();
        // the stream is cut first: the connection is kept in the daemon's slot, so dropping the source alone leaves it open, and the next
        // camera client waits behind it until a send stalls (20 to 31 s seen on the unit)
        if let Some(release) = &s.release {
            release();
        }
        s.working = false;
        Self::push_event(&mut s, make);
    }

    fn event(shared: &Mutex<Shared>, make: impl FnOnce(u64) -> Value) {
        let mut s = shared.lock().unwrap();
        Self::push_event(&mut s, make);
    }

    /// Queues the event `make` builds from the job's lapse in ms.
    fn push_event(s: &mut Shared, make: impl FnOnce(u64) -> Value) {
        let lapse = s.started.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
        s.events.push(make(lapse));
    }

    /// `start_create_dark {exposure_ms (10000), count (5)}`: the camera must be dark (the wheel closed) when this runs.
    fn start_dark(&self, params: &Value) -> Result<Vec<Value>, i64> {
        let exposure_ms = params.get("exposure_ms").and_then(Value::as_u64).unwrap_or(DEFAULT_EXPOSURE_MS);
        let count = params.get("count").and_then(Value::as_u64).unwrap_or(5);
        if exposure_ms == 0 || exposure_ms > 600_000 || count == 0 || count > 50 {
            return Err(207);
        }
        self.begin_job("dark")?;
        let mut source = match (self.open)(exposure_ms * 1000, STOCK_GAIN) {
            Ok(s) => s,
            Err(_) => {
                self.shared.lock().unwrap().working = false;
                return Err(207);
            }
        };
        let (shared, album, temp) = (self.shared.clone(), self.album.clone(), (self.temperature)());
        let (metrics, tracer) = (self.metrics.clone(), self.tracer.clone());
        let gain = STOCK_GAIN; // headers carry stock gain, as stock files do
        // the first progress event goes in the reply only, so a client is told of it once
        self.spawn_job(move |stop| {
            let mut frames: Vec<Mosaic> = Vec::new();
            let mut run = tracer.as_ref().map(|t| t.root("dark_run"));
            if let Some(r) = run.as_mut() {
                r.attr_int("count", count as i64);
                r.attr_int("exposure_ms", exposure_ms as i64);
            }
            let began = Instant::now();
            let progress = Progress { shared: &shared, count, began, last: Mutex::new(0) };
            // stock reports a percent at a time through the exposures; between frames it is estimated from the clock
            let (taken, over) = (AtomicUsize::new(0), AtomicBool::new(false));
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let total = (count * exposure_ms).max(1) as u128;
                    while !over.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(50));
                        let frames = taken.load(Ordering::SeqCst) as u64;
                        // never as far as the next frame's own mark, and never 100 before it is there
                        let below_next = ((frames + 1) * 100 / count).saturating_sub(1).min(99);
                        progress.report((began.elapsed().as_millis() * 100 / total).min(below_next as u128) as u64, frames);
                    }
                });
            while frames.len() < count as usize && !stop.load(Ordering::SeqCst) {
                let mut capture = run.as_ref().map(|r| r.child("capture"));
                let Ok(raw) = source() else {
                    if let Some(c) = capture.as_mut() {
                        c.error("camera failed");
                    }
                    break;
                };
                drop(capture);
                let t = rotate_cw(&raw);
                frames.push(Mosaic { width: t.width as usize, height: t.height as usize, data: t.data.into_vec() });
                taken.store(frames.len(), Ordering::SeqCst);
                progress.report(frames.len() as u64 * 100 / count, frames.len() as u64);
            }
                over.store(true, Ordering::SeqCst);
            });
            if frames.len() < count as usize {
                let result = if stop.load(Ordering::SeqCst) { "stopped" } else { "failed" };
                if let Some(r) = run.as_mut() {
                    r.attr_str("result", result);
                }
                metrics.dark_run(result);
                Self::finish(&shared, |lapse| ev::dark_library_cancel(lapse, frames.len() as u64));
                return;
            }
            let done = master(&frames).map_err(|e| e.reason()).and_then(|m| {
                if darks::has_light(&m) {
                    return Err(StackError::LightInDark.reason());
                }
                darks::write_master(&album, &m, count as u32, exposure_ms as f64 / 1000.0, gain, temp.unwrap_or(0.0), &stamp(SystemTime::now()))
                    .map_err(|e| e.reason())
            });
            match done {
                Ok(name) => {
                    if let Some(r) = run.as_mut() {
                        r.attr_str("result", "ok");
                    }
                    metrics.dark_run("ok");
                    Self::finish(&shared, |_| ev::dark_library_complete(began.elapsed().as_millis() as u64, &name))
                }
                Err(reason) => {
                    if let Some(r) = run.as_mut() {
                        r.attr_str("result", "failed");
                    }
                    metrics.dark_run("failed");
                    Self::finish(&shared, |lapse| ev::dark_library_fail(lapse, reason))
                }
            }
        });
        Ok(vec![ev::dark_library_working(count, 0, 0.0, 0)])
    }

    fn stop_hpc(&self) -> Vec<Value> {
        let running = self.shared.lock().unwrap().job == "hpc";
        if running { self.stop_job() } else { vec![] }
    }

    /// `start_create_hpc`: `HPC_FRAMES` darks (the camera must be dark, the front closes the wheel), and the hot pixels of their median
    /// as the map that stacks without a dark use.
    fn start_hpc(&self) -> Result<Vec<Value>, i64> {
        self.begin_job("hpc")?;
        let mut source = match (self.open)(DEFAULT_EXPOSURE_MS * 1000, STOCK_GAIN) {
            Ok(s) => s,
            Err(_) => {
                self.shared.lock().unwrap().working = false;
                return Err(207);
            }
        };
        let (shared, album) = (self.shared.clone(), self.album.clone());
        self.spawn_job(move |stop| {
            let made = (|| {
                let (mut frames, mut width) = (Vec::new(), 0);
                while frames.len() < HPC_FRAMES {
                    let raw = source().map_err(|_| (!stop.load(Ordering::SeqCst)).then_some("fail to operate"))?;
                    if stop.load(Ordering::SeqCst) {
                        return Err(None);
                    }
                    // the sensor's own frame, not the turned one: the map is applied to frames as they arrive
                    width = raw.width as usize;
                    frames.push(Mosaic { width, height: raw.height as usize, data: raw.data.to_vec() });
                }
                let m = master(&frames).map_err(|e| Some(e.reason()))?;
                if darks::has_light(&m) {
                    return Err(Some(StackError::LightInDark.reason()));
                }
                let map = crate::hpc::find(&m.data, width);
                crate::hpc::write(&album, &map).map_err(|e| Some(e.reason()))?;
                Ok(map.len() as u64)
            })();
            let (state, num, failure) = match made {
                Ok(n) => ("complete", Some(n), None),
                Err(Some(reason)) => ("fail", None, Some((207, reason))),
                Err(None) => ("cancel", None, None),
            };
            Self::finish(&shared, |lapse| ev::create_hpc(state, lapse, num, failure));
        });
        Ok(vec![ev::create_hpc("working", 0, None, None)])
    }

    /// `start_create_calib_frame`: a bias (`type` `"bias"`; the camera must be dark) or a flat for the filter in place (any other `type`,
    /// or none: the automatic kind; the camera must see an even light). `CALIB_FRAMES` frames, each with its mean inside the ADU window,
    /// and their median as the master, in place of the one before. Without an `exp_us` above 0 the exposure is chosen: `BIAS_EXPOSURE_US`,
    /// or for a flat by trial frames until the mean is inside the window.
    fn start_calib(&self, params: &Value) -> Result<Vec<Value>, i64> {
        let truthy = |v: &Value| v.as_bool().unwrap_or_else(|| v.as_i64().is_some_and(|n| n != 0));
        if params.get("wide_cam").is_some_and(truthy) {
            return Err(210);
        }
        if params.get("customer_library").is_some_and(|c| !(c.is_boolean() || c.is_i64() || c.is_u64())) {
            return Err(106);
        }
        // the exposure and the window are read only with a type (the spec); without one the run is the automatic kind
        let custom = params.get("type").and_then(Value::as_str).is_some();
        let bias = params.get("type").and_then(Value::as_str) == Some("bias");
        let kind = if bias { Kind::Bias } else { Kind::flat(self.lp_filter.as_ref().is_some_and(|f| f())) };
        let given = |k: &str| params.get(k).and_then(Value::as_i64).filter(|_| custom);
        let (low, high) = match (given("adu_min"), given("adu_max")) {
            (Some(a), Some(b)) if 0 <= a && a <= b && b <= 60000 => (a as u64, b as u64),
            (Some(_), Some(_)) => return Err(204),
            _ if bias => BIAS_WINDOW,
            _ => FLAT_WINDOW,
        };
        let fixed = given("exp_us").filter(|e| *e > 0).map(|e| e as u64);
        if fixed.is_some_and(|e| e > 600_000_000) {
            return Err(204);
        }
        let first_us = fixed.unwrap_or(if bias { BIAS_EXPOSURE_US } else { FLAT_FIRST_US });
        self.begin_job("calib")?;
        let source = match (self.open)(first_us, STOCK_GAIN) {
            Ok(s) => s,
            Err(_) => {
                self.shared.lock().unwrap().working = false;
                return Err(207);
            }
        };
        let (shared, album, open) = (self.shared.clone(), self.album.clone(), self.open.clone());
        let release = self.shared.lock().unwrap().release.clone();
        let members = move |exposure_us: u64, adu: u64| custom.then_some((exposure_us, adu, kind.name()));
        self.spawn_job(move |stop| {
            let (mut source, mut exposure_us, mut adu) = (source, first_us, 0u64);
            // a frame and its mean, or how the run ends: a stop is a cancel, a camera that fails otherwise is 207
            let take = |source: &mut Source| -> Result<(Mosaic, u64), Option<(i64, &'static str)>> {
                let raw = source().map_err(|_| (!stop.load(Ordering::SeqCst)).then_some((207, "fail to operate")))?;
                if stop.load(Ordering::SeqCst) {
                    return Err(None);
                }
                let t = rotate_cw(&raw);
                let m = Mosaic { width: t.width as usize, height: t.height as usize, data: t.data.into_vec() };
                let mean = m.data.iter().map(|&v| v as u64).sum::<u64>() / m.data.len().max(1) as u64;
                Ok((m, mean))
            };
            let made = (|| {
                if fixed.is_none() && !bias {
                    for attempt in 0.. {
                        adu = take(&mut source)?.1;
                        if (low..=high).contains(&adu) {
                            break;
                        }
                        // past full scale the mean says nothing of how far past: a large step down; otherwise in proportion
                        let next = if adu >= 55000 { exposure_us / 8 } else { (exposure_us as f64 * ((low + high) / 2) as f64 / adu.max(1) as f64) as u64 };
                        let next = next.clamp(FLAT_EXPOSURE_US.0, FLAT_EXPOSURE_US.1);
                        if attempt + 1 == FLAT_TRIES || next == exposure_us {
                            return Err(Some((204, "out of limit")));
                        }
                        exposure_us = next;
                        // the stream at the old exposure is cut before the next is opened: the camera serves one at a time
                        if let Some(release) = &release {
                            release();
                        }
                        source = open(exposure_us, STOCK_GAIN).map_err(|_| Some((207, "fail to operate")))?;
                    }
                }
                let mut frames = Vec::new();
                while frames.len() < CALIB_FRAMES {
                    let (m, mean) = take(&mut source)?;
                    adu = mean;
                    if !(low..=high).contains(&adu) {
                        return Err(Some((204, "out of limit")));
                    }
                    frames.push(m);
                    Self::event(&shared, |lapse| ev::create_calib_frame("working", lapse, members(exposure_us, adu), None));
                }
                let m = master(&frames).map_err(|_| Some((207, "fail to operate")))?;
                adu = m.data.iter().map(|&v| v as u64).sum::<u64>() / m.data.len().max(1) as u64;
                // a lit scene is no bias, and a flat that no gain map can be made of is no flat
                if (bias && darks::has_light(&m)) || (!bias && flat_gain(&m, None).is_err()) {
                    return Err(Some((204, "out of limit")));
                }
                calib::write(&album, kind, &m, CALIB_FRAMES as u32, exposure_us as f64 / 1e6, STOCK_GAIN).map_err(|_| Some((207, "fail to operate")))?;
                // a master just made is one to use, whatever was switched off before it
                let mut enabled = Enabled::load(&album);
                if bias {
                    enabled.bias = true;
                } else {
                    enabled.flat = true;
                }
                enabled.save(&album).map_err(|_| Some((207, "fail to operate")))?;
                Ok(())
            })();
            let state = match made {
                Ok(()) => "complete",
                Err(Some(_)) => "fail",
                Err(None) => "cancel",
            };
            Self::finish(&shared, |lapse| ev::create_calib_frame(state, lapse, members(exposure_us, adu), made.err().flatten()));
        });
        Ok(vec![ev::create_calib_frame("working", 0, members(first_us, 0), None)])
    }

    /// `get_calib_frame`: the three calibration frames, or one by a selector (a string, or the first of an array), its members then
    /// directly in the result. Bias and flat are our fixed files (the flat of the filter in place); the dark is the last stack's.
    fn calib_frames(&self, params: &Value) -> Result<Value, i64> {
        let selector = match params {
            Value::Null => None,
            Value::String(s) => Some(s.as_str()),
            Value::Array(a) => match a.first() {
                None => None,
                Some(Value::String(s)) => Some(s.as_str()),
                Some(_) => return Err(105),
            },
            _ => return Err(105),
        };
        let enabled = Enabled::load(&self.album);
        let entry = |name: String, enable: bool, size: Option<(usize, usize)>| {
            let (w, h) = size.unwrap_or((0, 0));
            json!({"frame_name": name, "enable": enable, "frame_size": [w, h]})
        };
        let of = |kind: Kind, on: bool| {
            let size = calib::read(&self.album, kind).map(|m| (m.width, m.height));
            entry(if size.is_some() { kind.file() } else { String::new() }, on && size.is_some(), size)
        };
        let frame = |name: &str| -> Option<Value> {
            match name {
                "dark" => {
                    let s = self.shared.lock().unwrap();
                    // with no dark in use stock answers `enable` false (seen on the unit)
                    Some(entry(s.dark_name.clone().unwrap_or_default(), enabled.dark && s.dark_name.is_some(), s.dark_name.as_ref().and(s.live.size())))
                }
                "bias" => Some(of(Kind::Bias, enabled.bias)),
                "flat" => Some(of(Kind::flat(self.lp_filter.as_ref().is_some_and(|f| f())), enabled.flat)),
                _ => None,
            }
        };
        let mut result = match selector {
            Some(name) => frame(name).ok_or(209i64)?,
            None => json!({"dark": frame("dark"), "bias": frame("bias"), "flat": frame("flat")}),
        };
        result["simulate"] = json!(false);
        Ok(result)
    }

    /// `set_calib_frame {type, name, enable}` (or `[type, name, enable]`): switches the dark, the bias or the flat on or off for the
    /// stacks to come. The name is checked but not used: our files have fixed names.
    fn set_calib_frame(&self, params: &Value) -> Result<(), i64> {
        let part = |key: &str, at: usize| params.get(key).or_else(|| params.get(at));
        let kind = part("type", 0).and_then(Value::as_str).ok_or(105i64)?;
        part("name", 1).and_then(Value::as_str).ok_or(105i64)?;
        let enable = match part("enable", 2) {
            Some(Value::Bool(b)) => *b,
            Some(v) if v.is_i64() || v.is_u64() => v.as_i64() != Some(0),
            _ => return Err(106),
        };
        let mut enabled = Enabled::load(&self.album);
        let (flag, file) = match kind {
            "dark" => (&mut enabled.dark, None),
            "bias" => (&mut enabled.bias, Some(Kind::Bias)),
            "flat" => (&mut enabled.flat, Some(Kind::flat(self.lp_filter.as_ref().is_some_and(|f| f())))),
            _ => return Err(209),
        };
        let s = self.shared.lock().unwrap();
        if s.working && s.job == "stack" {
            return Err(259);
        }
        if enable && file.is_some_and(|k| calib::read(&self.album, k).is_none()) {
            return Err(207);
        }
        *flag = enable;
        enabled.save(&self.album).map_err(|_| 207)
    }

    /// `restore_factory_calib_frame`: stock removes the user's bias and flats and loads its factory ones. We have no factory frames, so
    /// ours are removed and the answer is stock's for "no flat left".
    fn restore_calib(&self) -> Result<Value, i64> {
        let s = self.shared.lock().unwrap();
        if s.working {
            return Err(524);
        }
        calib::remove_all(&self.album).map_err(|_| 207)?;
        Ok(json!({"value": 1}))
    }

    /// `start_single_expose {exposure_ms (10000)}`: one frame into `MyWorks/SingleExposure`.
    fn start_single(&self, params: &Value) -> Result<Vec<Value>, i64> {
        let exposure_ms = self.exposure_of(params);
        if exposure_ms == 0 || exposure_ms > 600_000 {
            return Err(207);
        }
        self.begin_job("exposure")?;
        let mut source = match (self.open)(exposure_ms * 1000, STOCK_GAIN) {
            Ok(s) => s,
            Err(_) => {
                self.shared.lock().unwrap().working = false;
                return Err(207);
            }
        };
        let gain = STOCK_GAIN; // headers carry stock gain, as stock files do
        let (shared, dir) = (self.shared.clone(), self.album.join("MyWorks").join("SingleExposure"));
        let exposure_s = exposure_ms as f64 / 1000.0;
        let filter = self.filter();
        Self::event(&shared, |lapse| ev::exposure_single("working", lapse, None));
        self.spawn_job(move |stop| {
            let saved = source().ok().filter(|_| !stop.load(Ordering::SeqCst)).and_then(|raw| {
                let bytes = sub_bytes(&raw, &SubMeta { exposure_s, gain, imagetyp: "Light".into(), filter: Some(filter.to_string()).filter(|f| !f.is_empty()), object: None }).ok()?;
                std::fs::create_dir_all(&dir).ok()?;
                let name = format!("Light_{exposure_s:.1}s_{filter}_{}.fit", stamp(SystemTime::now()));
                freestar_camera::fits::write_new(&dir.join(&name), &bytes).ok()?;
                Some(format!("MyWorks/SingleExposure/{name}"))
            });
            match saved {
                Some(name) => Self::finish(&shared, |lapse| ev::exposure_single("complete", lapse, Some(&name))),
                None => Self::finish(&shared, |lapse| ev::exposure_single("cancel", lapse, None)),
            }
        });
        Ok(vec![ev::exposure_reply("working")])
    }

    /// `start_auto_focuse` (no parameters, as the app sends it): sweeps the focuser around where it is, takes a frame at each position,
    /// fits the star size, and leaves the focuser at the sharpest position. `AutoFocus` events: `working`, then `complete` (with
    /// `position`), `fail` (with `error`: `no star is detected` and code 279, `no_minimum`, `focuser` or `camera`) or `cancel`; the focus goes back to where it
    /// was on any of the last three.
    fn start_focus(&self, params: &Value) -> Result<Vec<Value>, i64> {
        // where the app files the events, and without it the app shows no "Autofocusing": stock's star view says ["View"] (recorded 2027-01-01);
        // the front passes stock's other one when the sweep is inside a capture's Initialise
        let route = Some(params.get("route").filter(|r| r.is_array()).cloned().unwrap_or_else(|| json!(["View"])));
        let open_focuser = self.focuser.clone().ok_or(207i64)?;
        self.begin_job("focus")?;
        let release = |s: &Self| s.shared.lock().unwrap().working = false;
        let open = self.open.clone();
        let mut source = match open(FOCUS_EXPOSURE_MS * 1000, STOCK_GAIN) {
            Ok(s) => Some(s),
            Err(_) => {
                release(self);
                return Err(207);
            }
        };
        let mut focuser = match open_focuser() {
            Ok(f) => f,
            Err(_) => {
                release(self);
                return Err(207);
            }
        };
        let center_of = self.focus_center.clone();
        let shared = self.shared.clone();
        // stock's opening pair; they go in the reply only, so a client is told once
        let first = auto_focus(&AutoFocus { state: "working", route: route.clone(), lapse_ms: Some(0), ..Default::default() });
        let began = Instant::now();
        self.spawn_job(move |stop| {
            use crate::focus::{sweep, FocusError, Focuser};
            use crate::focuser::{MAX_POSITION, MIN_POSITION};
            let outcome = match focuser.position() {
                Err(_) => Err(FocusError::Focuser("focuser")),
                Ok(origin) => {
                    let center = center_of.and_then(|f| f()).unwrap_or(origin);
                    let mut exposure_ms = FOCUS_EXPOSURE_MS;
                    loop {
                        // the stream stays open across moves, so the first frames out were taken before this one
                        let grab = || {
                            let source = source.as_mut().ok_or("camera")?;
                            for _ in 0..FOCUS_STALE_FRAMES {
                                source().map_err(|_| "camera")?;
                            }
                            source().map(|raw| solver_frame(&raw, exposure_ms as f64 / 1000.0, STOCK_GAIN, None)).map_err(|_| "camera")
                        };
                        // stock's graph: the curve so far, after every sample
                        let mut measured = 0;
                        let graph = |points: &[(i64, f64)]| {
                            measured = points.len();
                            Self::event(&shared, |lapse| auto_focus(&AutoFocus { state: "working", route: route.clone(), lapse_ms: Some(lapse), result: Some(curve_of(points)), ..Default::default() }))
                        };
                        let swept = sweep(&mut focuser, grab, (center - FOCUS_RANGE).max(MIN_POSITION), (center + FOCUS_RANGE).min(MAX_POSITION), FOCUS_STEP, || {
                            stop.load(Ordering::SeqCst)
                        }, graph);
                        // no minimum with positions skipped is the same sparse field: what measured was all on one side
                        let sparse = match swept {
                            Err(FocusError::NoStars(_)) => true,
                            Err(FocusError::NoMinimum) => measured < (2 * FOCUS_RANGE / FOCUS_STEP + 1) as usize,
                            _ => false,
                        };
                        if !sparse || exposure_ms != FOCUS_EXPOSURE_MS {
                            break swept;
                        }
                        exposure_ms = FOCUS_SPARSE_EXPOSURE_MS;
                        drop(source.take()); // the camera takes one stream at a time
                        source = match open(exposure_ms * 1000, STOCK_GAIN) {
                            Ok(s) => Some(s),
                            Err(_) => break Err(FocusError::Focuser("camera")),
                        };
                    }
                }
            };
            match outcome {
                Ok(r) => Self::finish(&shared, |lapse| {
                    auto_focus(&AutoFocus { state: "complete", route: route.clone(), lapse_ms: Some(lapse), position: Some(r.best), samples: Some(r.samples.clone()), ..Default::default() })
                }),
                Err(FocusError::Stopped) => {
                    Self::finish(&shared, |lapse| auto_focus(&AutoFocus { state: "cancel", route: route.clone(), lapse_ms: Some(lapse), ..Default::default() }))
                }
                Err(FocusError::NoStars(p)) => {
                    let lapse = began.elapsed().as_millis() as u64;
                    Self::finish(&shared, |_| {
                        auto_focus(&AutoFocus { state: "fail", route: route.clone(), lapse_ms: Some(lapse), error: Some("no star is detected"), code: Some(279), position: Some(p), ..Default::default() })
                    })
                }
                Err(FocusError::NoMinimum) => Self::finish(&shared, |lapse| {
                    auto_focus(&AutoFocus { state: "fail", route: route.clone(), lapse_ms: Some(lapse), error: Some("no_minimum"), ..Default::default() })
                }),
                Err(FocusError::Focuser(e)) => {
                    let error = if e == "camera" { "camera" } else { "focuser" };
                    Self::finish(&shared, |lapse| {
                        auto_focus(&AutoFocus { state: "fail", route: route.clone(), lapse_ms: Some(lapse), error: Some(error), detail: Some(e), ..Default::default() })
                    });
                }
            }
        });
        Ok(vec![first, auto_focus(&AutoFocus { state: "start", ..Default::default() })])
    }

    /// Stops a dark run or a single exposure; the worker reports its own `cancel`.
    fn stop_job(&self) -> Vec<Value> {
        let worker = self.worker.lock().unwrap().take();
        if let Some((flag, handle)) = worker {
            if self.shared.lock().unwrap().job != "stack" {
                flag.store(true, Ordering::SeqCst);
                // the frame wait ends at once instead of after the exposure in flight (6.8 s of a 10 s one)
                if let Some(cancel) = &self.camera_cancel {
                    cancel();
                }
                let _ = handle.join();
            } else {
                *self.worker.lock().unwrap() = Some((flag, handle));
            }
        }
        vec![]
    }

    /// Stock's `get_dark_files`: one entry per exposure folder, with the master count.
    fn dark_files(&self) -> Value {
        let all = darks::list(&self.album);
        let mut folders: Vec<Value> = Vec::new();
        let mut seen: Vec<f64> = Vec::new();
        for e in &all {
            if !seen.contains(&e.exposure_s) {
                seen.push(e.exposure_s);
                let n = all.iter().filter(|x| x.exposure_s == e.exposure_s).count();
                folders.push(json!({"name": darks::folder_for(e.exposure_s), "thn": "", "count": n, "type": 0, "exposure_sec": e.exposure_s}));
            }
        }
        json!({"path": darks::DIR, "list_type": "folder", "list": [{"group_name": "", "files": folders}]})
    }
}

/// Writes the stack so far as `MyWorks/<target>/Stacked_<n>_<target>_<exposure>s_<filter>_<first stamp>.fit` (the name relative to the album).
fn save_stack(shared: &Mutex<Shared>, album: &Path) -> Result<String, i64> {
    let (snapshot, target, first, filter, pose) = {
        let s = shared.lock().unwrap();
        (s.live.snapshot(0.0, true), s.target.clone(), s.first_stamp.clone(), s.filter, s.live.reference())
    };
    let (image, meta, _) = snapshot.ok_or(206i64)?;
    let dir = album.join("MyWorks").join(&target);
    std::fs::create_dir_all(&dir).map_err(|_| 208i64)?;
    let name = format!("Stacked_{}_{target}_{:.1}s_{filter}_{first}.fit", meta.stack_count, meta.exposure_s);
    let fits = to_bytes_with(&image, &Meta { ..meta }, &Sky { pose, object: Some(target.clone()), filter: Some(filter).filter(|f| !f.is_empty()).map(str::to_string) });
    match write_new(&dir.join(&name), &fits) {
        Ok(()) => write_pictures(&dir.join(&name), &fits),
        // The same stack saved twice with no new frame in between: the earlier file stands.
        Err(StackError::Exists) => {}
        Err(_) => return Err(208),
    }
    Ok(format!("MyWorks/{target}/{name}"))
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn sub_frame_pictures_wait_while_a_stop_saves() {
        let dir = std::env::temp_dir().join(format!("freestar-subpic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (fits, jpg) = (dir.join("a.fit"), dir.join("a.jpg"));
        let image = Rgb { width: 64, height: 64, planes: [vec![100.0; 4096], vec![200.0; 4096], vec![300.0; 4096]] };
        std::fs::write(&fits, to_bytes_with(&image, &Meta { exposure_s: 1.0, gain: 80, stack_count: 1 }, &Sky { pose: None, object: None, filter: None })).unwrap();
        let saving = Arc::new(AtomicBool::new(true));
        sub_pictures(saving.clone()).send(fits).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert!(!jpg.exists(), "made while the stop saves");
        saving.store(false, Ordering::SeqCst);
        let end = Instant::now() + Duration::from_secs(5);
        while !jpg.exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(jpg.exists(), "and afterwards");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_picture_made_for_a_stack_since_removed_is_not_published() {
        let dir = std::env::temp_dir().join(format!("freestar-preview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("stacked.rgb");
        let image = Rgb { width: 1, height: 1, planes: [vec![1.0], vec![2.0], vec![3.0]] };
        let current = Mutex::new(1);
        write_preview(&path, &image, &current, 0).unwrap();
        assert!(!path.exists(), "made before the removal");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing left beside it");
        write_preview(&path, &image, &current, 1).unwrap();
        assert!(path.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}


#[cfg(test)]
mod busy_state_tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// Seen on the unit (2026-12-27): adding a frame held the state for 2 s, the front gave up on `get_stack_state` after 1 s and told
    /// the app no stack was running.
    #[test]
    fn the_state_and_the_events_are_answered_while_a_frame_is_added() {
        let svc = Arc::new(StackService::new(std::env::temp_dir(), Box::new(|_, _| unreachable!("nothing is captured")), Box::new(|_, _, _| Err("no solver"))));
        let (inside, is_inside) = channel::<()>();
        let (done, is_done) = channel::<()>();
        let (shared, seen) = (svc.shared.clone(), svc.seen.clone());
        let add = std::thread::spawn(move || {
            while_adding(&shared, &seen, |_| {
                inside.send(()).unwrap();
                let _ = is_done.recv_timeout(Duration::from_secs(10));
            })
        });
        is_inside.recv().unwrap();
        let (reply, got) = channel();
        let asked = svc.clone();
        std::thread::spawn(move || {
            let _ = reply.send((asked.call("get_stack_state", &json!({}), 1), asked.call("poll_events", &json!({}), 2)));
        });
        let (state, events) = got.recv_timeout(Duration::from_secs(2)).expect("answered while the frame is added");
        assert_eq!((state["result"]["state"].clone(), state["result"]["stacked_frame"].clone()), (json!("cancel"), json!(0)));
        assert_eq!(events["result"], json!([]));
        done.send(()).unwrap();
        add.join().unwrap();
        assert!(svc.seen.lock().unwrap().is_none(), "and afterwards from the state itself");
    }
}
