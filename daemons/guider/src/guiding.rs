//! The guiding workflow (spec `guider/guiding.md` R23 to R34a), driven by a simulated guide star.
//!
//! The stock guider has no real frame input (`docs/validation/guider-frame-source.md`), so v1 moves a deterministic model star
//! whose position responds to the pulses the engine sends. There is no image processing. Frames come from a thread that ticks every
//! `SimCfg::frame` (or from `Engine::step` when that is zero, which is how the tests drive it); the engine's clock is virtual:
//! `SimCfg::frame_secs` seconds per frame, so settle times are deterministic.
//!
//! The guide algorithms keep the spec's names, ranges and substitutes (R34, R34a); their control laws are reimplemented from
//! behaviour and are approximations (no PHD2 code is used, see `docs/research/phd2-reuse.md`).

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use crate::protocol;
use crate::server::{Failure, Hub};

/// Pulse directions the mount understands.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dir {
    East,
    West,
    North,
    South,
}

/// The simulated star and the clock.
#[derive(Clone, Debug)]
pub struct SimCfg {
    /// Real time between frames; zero means the caller drives `Engine::step`.
    pub frame: Duration,
    /// Virtual seconds per frame.
    pub frame_secs: f64,
    /// Arcseconds per guide-camera pixel.
    pub scale: f64,
    /// Where the star starts.
    pub start: (f64, f64),
    /// Star drift per frame in pixels (x is the RA axis, y the Dec axis).
    pub drift: (f64, f64),
    /// Pixels the star moves per millisecond of an east (x) or north (y) pulse.
    pub rate: (f64, f64),
    /// Absolute frame numbers on which the star is not seen.
    pub lost: Vec<u64>,
    pub seed: u64,
    pub mount_name: String,
}

impl Default for SimCfg {
    fn default() -> SimCfg {
        SimCfg {
            frame: Duration::from_millis(1000),
            frame_secs: 1.0,
            scale: 3.75,
            start: (320.0, 240.0),
            drift: (0.15, -0.05),
            rate: (0.002, 0.002),
            lost: Vec::new(),
            seed: 0x5eed_5eed,
            mount_name: "Seestar S50".into(),
        }
    }
}

// ---- guide algorithms (R34, R34a) -------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Hysteresis,
    Lowpass,
    Lowpass2,
    ResistSwitch,
}

#[derive(Clone, Debug)]
pub struct Algo {
    pub kind: Kind,
    vals: Vec<(&'static str, f64)>,
    /// Lowpass2 `aggressiveness`: a rejected value leaves the live one and persists 80.0 (R34a).
    persisted_aggressiveness: f64,
    last: f64,
    history: Vec<f64>,
}

/// Outcome of `set`: `Err(())` when the value was out of range (the substitute was applied; answer 322), unknown names are `Unknown`.
#[derive(Debug, PartialEq)]
pub enum SetError {
    OutOfRange,
    Unknown,
}

impl Algo {
    pub fn new(kind: Kind) -> Algo {
        let vals = match kind {
            Kind::Hysteresis => vec![("minMove", 0.1), ("hysteresis", 0.1), ("aggression", 0.7)],
            Kind::Lowpass => vec![("slopeWeight", 5.0), ("minMove", 0.2)],
            Kind::Lowpass2 => vec![("aggressiveness", 80.0), ("minMove", 0.2)],
            Kind::ResistSwitch => vec![("minMove", 0.1), ("fastSwitch", 1.0), ("aggression", 1.0)],
        };
        Algo { kind, vals, persisted_aggressiveness: 80.0, last: 0.0, history: Vec::new() }
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.vals.iter().map(|(n, _)| *n).collect()
    }

    pub fn get(&self, name: &str) -> Option<f64> {
        self.vals.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
    }

    /// Set a parameter by the spec table in R34a: an out-of-range value is replaced by its substitute, which is applied
    /// and persisted, and the caller still answers 322.
    pub fn set(&mut self, name: &str, v: f64) -> Result<(), SetError> {
        let kind = self.kind;
        let slot = self.vals.iter_mut().find(|(n, _)| *n == name).ok_or(SetError::Unknown)?;
        let (value, ok) = match (kind, name) {
            (Kind::Hysteresis, "hysteresis") => (v.clamp(0.0, 1.0), (0.0..=1.0).contains(&v)),
            (Kind::Hysteresis, "aggression") => {
                if v > 0.0 && v <= 2.0 {
                    (v, true)
                } else {
                    (if v <= 0.0 { 0.1 } else { 2.0 }, false)
                }
            }
            (Kind::Hysteresis, "minMove") => (if v >= 0.0 { v } else { 0.1 }, v >= 0.0),
            (Kind::Lowpass, "slopeWeight") => (if v >= 0.0 { v } else { 5.0 }, v >= 0.0),
            (Kind::Lowpass, "minMove") | (Kind::Lowpass2, "minMove") => (if v >= 0.0 { v } else { 0.2 }, v >= 0.0),
            (Kind::Lowpass2, "aggressiveness") => {
                if v >= 0.0 {
                    self.persisted_aggressiveness = v;
                    (v, true)
                } else {
                    self.persisted_aggressiveness = 80.0;
                    (slot.1, false)
                }
            }
            (Kind::ResistSwitch, "aggression") => (if v > 0.0 && v <= 1.0 { v } else { 1.0 }, v > 0.0 && v <= 1.0),
            (Kind::ResistSwitch, "minMove") => (if v > 0.0 { v } else { 0.1 }, v > 0.0),
            (Kind::ResistSwitch, "fastSwitch") => (v, true),
            _ => return Err(SetError::Unknown),
        };
        slot.1 = value;
        if ok {
            Ok(())
        } else {
            Err(SetError::OutOfRange)
        }
    }

    /// The Lowpass2 aggressiveness that was persisted (differs from the live one after a rejected value).
    pub fn persisted_aggressiveness(&self) -> f64 {
        self.persisted_aggressiveness
    }

    fn val(&self, n: &str) -> f64 {
        self.get(n).unwrap_or(0.0)
    }

    /// The correction in pixels for one error sample (the control laws are approximations of the named algorithms).
    pub fn correct(&mut self, err: f64) -> f64 {
        let min_move = self.val("minMove");
        let out = match self.kind {
            Kind::Hysteresis => {
                let h = self.val("hysteresis");
                let raw = (1.0 - h) * err + h * self.last;
                self.last = raw;
                raw * self.val("aggression")
            }
            Kind::ResistSwitch => {
                // Do not reverse direction on a small error unless fast switching is on.
                let flips = self.last != 0.0 && err.signum() != self.last.signum();
                if flips && self.val("fastSwitch") == 0.0 && err.abs() < 2.0 * min_move {
                    0.0
                } else {
                    err * self.val("aggression")
                }
            }
            Kind::Lowpass => {
                self.history.push(err);
                if self.history.len() > 3 {
                    self.history.remove(0);
                }
                let mean = self.history.iter().sum::<f64>() / self.history.len() as f64;
                let slope = if self.history.len() > 1 { (self.history[self.history.len() - 1] - self.history[0]) / (self.history.len() - 1) as f64 } else { 0.0 };
                mean + slope * self.val("slopeWeight") / 10.0
            }
            Kind::Lowpass2 => err * (self.val("aggressiveness") / 100.0).min(1.0),
        };
        let out = if err.abs() < min_move { 0.0 } else { out };
        if out != 0.0 {
            self.last = out;
        }
        out
    }
}

// ---- engine -------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    Stopped,
    Looping,
    Calibrating,
    Guiding,
}

/// `settle` of `guide` and `dither` (all three required): `pixels` is a distance in arcseconds.
#[derive(Clone, Copy, Debug)]
pub struct SettleSpec {
    pub arcsec: f64,
    pub time: f64,
    pub timeout: f64,
}

struct SettleRun {
    spec: SettleSpec,
    started: f64,
    in_range_since: Option<f64>,
    frames: u64,
    dropped: u64,
}

struct Cal {
    step: usize,
    start: (f64, f64),
}

/// Where a frame's events are collected.
type Push<'a> = dyn FnMut(&str, Vec<(&str, String)>) + 'a;

const CAL_STEPS: usize = 3;
const CAL_PULSE_MS: u32 = 1000;

struct St {
    phase: Phase,
    paused: Option<bool>, // Some(full)
    frame: u64,
    clock: f64,
    pos: (f64, f64),
    lock: Option<(f64, f64)>,
    have_frame: bool,
    calibrated: bool,
    rate: (f64, f64),
    cal: Option<Cal>,
    settle: Option<SettleRun>,
    pending_after_cal: Option<SettleSpec>,
    ra: Algo,
    dec: Algo,
    rng: u64,
    dither_index: u32,
    dither_spiral: bool,
    dither_scale: f64,
    dither_flag: bool,
    lost_window: Vec<u64>,
    too_much_sent: bool,
    recent_dist: Vec<f64>,
    auto_load: bool,
    dec_mode: String,
    camera: bool,
}

pub struct Engine {
    cfg: SimCfg,
    hub: Arc<Hub>,
    st: Mutex<St>,
}

fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string(); // JSON has no NaN or infinity
    }
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

fn s(v: &str) -> String {
    format!("\"{v}\"")
}

impl Engine {
    pub fn new(cfg: SimCfg, hub: Arc<Hub>) -> Arc<Engine> {
        let st = St {
            phase: Phase::Stopped,
            paused: None,
            frame: 0,
            clock: 0.0,
            pos: cfg.start,
            lock: None,
            have_frame: false,
            calibrated: false,
            rate: (0.0, 0.0),
            cal: None,
            settle: None,
            pending_after_cal: None,
            ra: Algo::new(Kind::Hysteresis),
            dec: Algo::new(Kind::ResistSwitch),
            rng: cfg.seed | 1,
            dither_index: 0,
            dither_spiral: false,
            dither_scale: 1.0,
            dither_flag: false,
            lost_window: Vec::new(),
            too_much_sent: false,
            recent_dist: Vec::new(),
            auto_load: false,
            dec_mode: "auto".into(),
            camera: false,
        };
        let frame = cfg.frame;
        let engine = Arc::new(Engine { cfg, hub, st: Mutex::new(st) });
        if !frame.is_zero() {
            let weak: Weak<Engine> = Arc::downgrade(&engine);
            let _ = std::thread::Builder::new().name("guide-frames".into()).spawn(move || loop {
                std::thread::sleep(frame);
                match weak.upgrade() {
                    Some(e) => e.step(),
                    None => return,
                }
            });
        }
        engine
    }

    fn st(&self) -> std::sync::MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn emit(&self, name: &str, members: &[(&str, &str)]) {
        self.hub.broadcast(&protocol::event(name, members));
    }

    pub fn set_camera_connected(&self, on: bool) {
        self.st().camera = on;
    }

    pub fn camera_connected(&self) -> bool {
        self.st().camera
    }

    /// Tests: use the spiral dither pattern.
    pub fn set_dither_spiral(&self, on: bool) {
        self.st().dither_spiral = on;
    }

    pub fn set_dither_scale(&self, v: f64) {
        self.st().dither_scale = v;
    }

    pub fn pixel_scale(&self) -> f64 {
        self.cfg.scale
    }

    // ---- methods ----

    pub fn r#loop(&self) -> Result<(), Failure> {
        let mut st = self.st();
        if !st.camera {
            return Err((303, "start looping failed".into()));
        }
        if st.phase == Phase::Stopped {
            st.phase = Phase::Looping;
        }
        Ok(())
    }

    pub fn find_star(&self) -> Result<(f64, f64), Failure> {
        let mut st = self.st();
        if st.phase == Phase::Calibrating {
            return Err((304, "calibrating".into()));
        }
        if !st.have_frame {
            return Err((316, "no star found".into()));
        }
        let p = st.pos;
        st.lock = Some(p);
        drop(st);
        self.emit("StarSelected", &[("X", &num(p.0)), ("Y", &num(p.1))]);
        self.emit("LockPositionSet", &[("X", &num(p.0)), ("Y", &num(p.1))]);
        Ok(p)
    }

    pub fn set_lock_position(&self, x: f64, y: f64) -> Result<(), Failure> {
        let mut st = self.st();
        if matches!(st.phase, Phase::Calibrating | Phase::Guiding) {
            return Err((304, "guider busy".into()));
        }
        st.lock = Some((x, y));
        drop(st);
        self.emit("LockPositionSet", &[("X", &num(x)), ("Y", &num(y))]);
        Ok(())
    }

    pub fn lock_position(&self) -> Option<(f64, f64)> {
        self.st().lock
    }

    pub fn deselect_star(&self) {
        self.st().lock = None;
    }

    pub fn guide(&self, recalibrate: bool, settle: SettleSpec) -> Result<(), Failure> {
        let mut st = self.st();
        match st.phase {
            Phase::Guiding | Phase::Calibrating => return Err((300, "already guiding".into())),
            _ => {}
        }
        if !st.camera {
            return Err((318, "not connected".into()));
        }
        if st.lock.is_none() {
            return Err((316, "no star selected".into()));
        }
        if st.phase == Phase::Stopped {
            st.phase = Phase::Looping;
        }
        if recalibrate || !st.calibrated {
            st.phase = Phase::Calibrating;
            st.cal = Some(Cal { step: 0, start: st.pos });
            st.pending_after_cal = Some(settle);
            drop(st);
            self.emit("StartCalibration", &[("Mount", &s(&self.cfg.mount_name))]);
        } else {
            self.begin_guiding(&mut st, settle);
            drop(st);
            self.emit("StartGuiding", &[]);
            self.emit("SettleBegin", &[]);
        }
        Ok(())
    }

    fn begin_guiding(&self, st: &mut St, settle: SettleSpec) {
        st.phase = Phase::Guiding;
        st.settle = Some(SettleRun { spec: settle, started: st.clock, in_range_since: None, frames: 0, dropped: 0 });
        st.ra.last = 0.0;
        st.dec.last = 0.0;
        st.too_much_sent = false;
    }

    pub fn dither(&self, amount: f64, settle: SettleSpec) -> Result<(), Failure> {
        let mut st = self.st();
        if st.phase != Phase::Guiding {
            return Err((300, "not guiding".into()));
        }
        let amp = amount.abs() * st.dither_scale;
        let (dx, dy) = if st.dither_spiral {
            st.dither_index += 1;
            let i = st.dither_index as f64;
            let (r, a) = (amp * i.sqrt() / 4.0, i * 2.399_963_229_728_653);
            (r * a.cos(), r * a.sin())
        } else {
            (Self::unit(&mut st.rng) * amp, Self::unit(&mut st.rng) * amp)
        };
        if let Some(l) = st.lock.as_mut() {
            l.0 += dx;
            l.1 += dy;
        }
        st.settle = Some(SettleRun { spec: settle, started: st.clock, in_range_since: None, frames: 0, dropped: 0 });
        st.dither_flag = true;
        drop(st);
        self.emit("GuidingDithered", &[("dx", &num(dx)), ("dy", &num(dy))]);
        self.emit("SettleBegin", &[]);
        Ok(())
    }

    /// A pseudo-random fraction in [-1, 1] (xorshift64*).
    fn unit(rng: &mut u64) -> f64 {
        *rng ^= *rng >> 12;
        *rng ^= *rng << 25;
        *rng ^= *rng >> 27;
        let v = rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11;
        (v as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
    }

    pub fn stop_capture(&self) {
        let mut st = self.st();
        let was = st.phase;
        st.phase = Phase::Stopped;
        st.cal = None;
        st.settle = None;
        st.pending_after_cal = None;
        st.paused = None;
        drop(st);
        if matches!(was, Phase::Guiding | Phase::Calibrating) {
            self.emit("GuidingStopped", &[]);
        }
        if was != Phase::Stopped {
            self.emit("LoopingExposuresStopped", &[]);
        }
    }

    pub fn set_paused(&self, paused: bool, full: bool) {
        let mut st = self.st();
        let changed = st.paused.is_some() != paused;
        st.paused = if paused { Some(full) } else { None };
        drop(st);
        if changed {
            self.emit(if paused { "Paused" } else { "Resumed" }, &[]);
        }
    }

    pub fn paused(&self) -> bool {
        self.st().paused.is_some()
    }

    pub fn calibrated(&self) -> bool {
        self.st().calibrated
    }

    pub fn clear_calibration(&self) {
        let mut st = self.st();
        st.calibrated = false;
        st.rate = (0.0, 0.0);
    }

    /// Flip the RA calibration. With none yet it is a no-op that succeeds: the imager's polar alignment sends it first
    /// (observed 2026-12-08, where a 207 here ended the alignment) and stock holds a calibration loaded from its config.
    pub fn flip_calibration(&self) -> Result<(), Failure> {
        let mut st = self.st();
        if !st.calibrated {
            return Ok(());
        }
        st.rate.0 = -st.rate.0;
        drop(st);
        self.emit("CalibrationDataFlipped", &[]);
        Ok(())
    }

    pub fn auto_load(&self) -> bool {
        self.st().auto_load
    }

    pub fn set_auto_load(&self, v: bool) {
        self.st().auto_load = v;
    }

    pub fn dec_mode(&self) -> String {
        self.st().dec_mode.clone()
    }

    pub fn set_dec_mode(&self, v: &str) {
        self.st().dec_mode = v.to_owned();
    }

    fn axis<'a>(st: &'a mut St, axis: &str) -> Option<&'a mut Algo> {
        match axis.to_ascii_lowercase().as_str() {
            "ra" | "x" => Some(&mut st.ra),
            "dec" | "y" => Some(&mut st.dec),
            _ => None,
        }
    }

    pub fn algo_names(&self, axis: &str) -> Option<Vec<&'static str>> {
        Self::axis(&mut self.st(), axis).map(|a| a.names())
    }

    /// `Err(None)` for a bad axis, `Err(Some(()))` for an unknown name (323).
    pub fn algo_get(&self, axis: &str, name: &str) -> Result<f64, Option<()>> {
        let mut st = self.st();
        let a = Self::axis(&mut st, axis).ok_or(None)?;
        a.get(name).ok_or(Some(()))
    }

    pub fn algo_set(&self, axis: &str, name: &str, v: f64) -> Result<(), Option<SetError>> {
        let mut st = self.st();
        let a = Self::axis(&mut st, axis).ok_or(None)?;
        a.set(name, v).map_err(Some)
    }

    // ---- frames ----

    fn pulse(st: &mut St, rate: (f64, f64), dir: Dir, ms: u32) {
        let ms = ms as f64;
        match dir {
            Dir::East => st.pos.0 += rate.0 * ms,
            Dir::West => st.pos.0 -= rate.0 * ms,
            Dir::North => st.pos.1 += rate.1 * ms,
            Dir::South => st.pos.1 -= rate.1 * ms,
        }
    }

    /// One camera frame.
    pub fn step(&self) {
        let mut st = self.st();
        if st.phase == Phase::Stopped {
            return;
        }
        st.frame += 1;
        st.clock += self.cfg.frame_secs;
        st.pos.0 += self.cfg.drift.0;
        st.pos.1 += self.cfg.drift.1;
        let frame = st.frame;
        let time = st.clock;
        let lost = self.cfg.lost.contains(&frame);
        st.have_frame = true;
        let mut out: Vec<(String, Vec<(String, String)>)> = Vec::new();
        let mut push = |n: &str, m: Vec<(&str, String)>| out.push((n.to_owned(), m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()));

        if lost {
            st.lost_window.push(frame);
            let cutoff = frame.saturating_sub(20);
            st.lost_window.retain(|f| *f > cutoff);
            match st.phase {
                Phase::Looping if st.lock.is_some() => {
                    st.lock = None;
                    push("LockPositionLost", vec![]);
                    push("StarLost", Self::lost_members(frame, time));
                }
                Phase::Looping => {}
                _ => {
                    push("StarLost", Self::lost_members(frame, time));
                    if let Some(sr) = st.settle.as_mut() {
                        sr.dropped += 1;
                        sr.frames += 1;
                    }
                    if st.lost_window.len() >= 10 && !st.too_much_sent {
                        st.too_much_sent = true;
                        push("GuideStarLostTooMuch", vec![]);
                    }
                }
            }
        } else {
            st.too_much_sent = false;
            st.lost_window.clear();
            match st.phase {
                Phase::Looping => push("LoopingExposures", vec![("Frame", frame.to_string())]),
                Phase::Calibrating => self.calibrate_frame(&mut st, &mut push),
                Phase::Guiding if st.paused.is_some() => push("LoopingExposures", vec![("Frame", frame.to_string())]),
                Phase::Guiding => self.guide_frame(&mut st, frame, time, &mut push),
                Phase::Stopped => {}
            }
        }
        drop(st);
        for (n, m) in out {
            let v: Vec<(&str, &str)> = m.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            self.emit(&n, &v);
        }
    }

    fn lost_members(frame: u64, time: f64) -> Vec<(&'static str, String)> {
        vec![
            ("Frame", frame.to_string()),
            ("Time", num(time)),
            ("StarMass", "0".into()),
            ("SNR", "0".into()),
            ("AvgDist", "0".into()),
            ("Status", s("star lost")),
            ("ErrorCode", "1".into()),
        ]
    }

    fn calibrate_frame(&self, st: &mut St, push: &mut Push) {
        let step = st.cal.as_ref().map(|c| c.step).unwrap_or(0);
        let east = step < CAL_STEPS;
        let before = st.pos;
        let dir = if east { Dir::East } else { Dir::North };
        let rate = self.cfg.rate;
        Self::pulse(st, rate, dir, CAL_PULSE_MS);
        let moved = if east { st.pos.0 - before.0 } else { st.pos.1 - before.1 };
        let total = CAL_PULSE_MS as f64;
        if east {
            st.rate.0 = moved / total;
        } else {
            st.rate.1 = moved / total;
        }
        push("Calibrating", vec![("State", s(if east { "East" } else { "North" }))]);
        if let Some(c) = st.cal.as_mut() {
            c.step += 1;
        }
        if step + 1 < 2 * CAL_STEPS {
            return;
        }
        let start = st.cal.take().map(|c| c.start).unwrap_or(before);
        // Put the star back where it was selected so the calibration does not move the lock target.
        st.pos = (start.0 + self.cfg.drift.0 * (2 * CAL_STEPS) as f64, start.1 + self.cfg.drift.1 * (2 * CAL_STEPS) as f64);
        if st.rate.0.abs() < 1e-9 || st.rate.1.abs() < 1e-9 {
            st.phase = Phase::Looping;
            push("CalibrationFailed", vec![("Mount", s(&self.cfg.mount_name)), ("Reason", s("star did not move"))]);
            return;
        }
        st.calibrated = true;
        push("CalibrationComplete", vec![("Mount", s(&self.cfg.mount_name))]);
        if let Some(settle) = st.pending_after_cal.take() {
            self.begin_guiding(st, settle);
            push("StartGuiding", vec![]);
            push("SettleBegin", vec![]);
        }
    }

    fn guide_frame(&self, st: &mut St, frame: u64, time: f64, push: &mut Push) {
        let lock = st.lock.unwrap_or(st.pos);
        let (ex, ey) = (st.pos.0 - lock.0, st.pos.1 - lock.1);
        let (cx, cy) = (st.ra.correct(ex), st.dec.correct(ey));
        let mut members: Vec<(&str, String)> = vec![
            ("Frame", frame.to_string()),
            ("Time", num(time)),
            ("Mount", s(&self.cfg.mount_name)),
            ("dx", num(ex)),
            ("dy", num(ey)),
            ("RADistanceRaw", num(ex)),
            ("DECDistanceRaw", num(ey)),
            ("RADistanceGuide", num(cx)),
            ("DECDistanceGuide", num(cy)),
        ];
        let rate = st.rate;
        // Cancel the error: a positive error is removed by a west pulse, a negative one by an east pulse.
        if cx != 0.0 && rate.0 != 0.0 {
            let ms = ((cx / rate.0).abs()).round().min(2500.0) as u32;
            if ms > 0 {
                let dir = if (cx > 0.0) == (rate.0 > 0.0) { Dir::West } else { Dir::East };
                Self::pulse(st, self.cfg.rate, dir, ms);
                members.push(("RADuration", ms.to_string()));
                members.push(("RADirection", s(if dir == Dir::East { "East" } else { "West" })));
            }
        }
        if cy != 0.0 && rate.1 != 0.0 {
            let ms = ((cy / rate.1).abs()).round().min(2500.0) as u32;
            if ms > 0 {
                let dir = if (cy > 0.0) == (rate.1 > 0.0) { Dir::South } else { Dir::North };
                Self::pulse(st, self.cfg.rate, dir, ms);
                members.push(("DECDuration", ms.to_string()));
                members.push(("DECDirection", s(if dir == Dir::North { "North" } else { "South" })));
            }
        }
        let dist = (ex * ex + ey * ey).sqrt();
        st.recent_dist.push(dist);
        if st.recent_dist.len() > 10 {
            st.recent_dist.remove(0);
        }
        let avg = st.recent_dist.iter().sum::<f64>() / st.recent_dist.len() as f64;
        let settling = st.settle.is_some();
        members.push(("IsSettle", (settling as u8).to_string()));
        members.push(("IsDither", (st.dither_flag as u8).to_string()));
        st.dither_flag = false;
        members.push(("StarMass", "1000".into()));
        members.push(("SNR", "30".into()));
        members.push(("AvgDist", num(avg)));
        push("GuideStep", members);

        // Settle bookkeeping: the distance is measured after this frame's correction is the next frame's error, so use the error.
        let mut done: Option<(i64, Option<&str>, u64, u64)> = None;
        if let Some(sr) = st.settle.as_mut() {
            sr.frames += 1;
            let arcsec = dist * self.cfg.scale;
            let elapsed = time - sr.started;
            if arcsec <= sr.spec.arcsec {
                sr.in_range_since.get_or_insert(time);
            } else {
                sr.in_range_since = None;
            }
            let held = sr.in_range_since.map(|t| time - t).unwrap_or(0.0);
            push("Settling", vec![("Distance", num(arcsec)), ("Time", num(held)), ("SettleTime", num(sr.spec.time)), ("StarLocked", "true".into())]);
            if sr.in_range_since.is_some() && held >= sr.spec.time {
                done = Some((0, None, sr.frames, sr.dropped));
            } else if elapsed >= sr.spec.timeout {
                done = Some((1, Some("timeout"), sr.frames, sr.dropped));
            }
        }
        if let Some((status, err, total, dropped)) = done {
            st.settle = None;
            let mut m = vec![("Status", status.to_string())];
            if let Some(e) = err {
                m.push(("Error", s(e)));
            }
            m.push(("TotalFrames", total.to_string()));
            m.push(("DroppedFrames", dropped.to_string()));
            push("SettleDone", m);
        }
    }
}

#[cfg(test)]
#[path = "guiding_tests.rs"]
mod tests;
