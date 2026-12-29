// SPDX-License-Identifier: GPL-3.0-or-later
//! The app's equatorial polar alignment under the hand-over (design `2026-12-23-polar-alignment-design.md`), as stock ran it on the
//! unit: a start 15 degrees west of the meridian near the zenith, two turns of the RA axis alone eastward, tracking off, then the
//! error again after every frame while the knobs are turned. The site is read when a run starts and never logged.
use crate::backend::{call, event_line, CALL_TIMEOUT};
use crate::events::Hub;
use crate::goto::{answer, claim, release, unix_now};
use crate::mount::{Mount, Slew, IDLE_LIMIT};
use crate::polar::{adjust, measure, Ops, Stop};
use crate::polar_math::{axis, frame, knobs, pole_error, Dir, Frame, PoleError, Site};
use crate::sun::near_sun;
use freestar_events::polar as ev;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where stock starts: this far west of the meridian, at the zenith's declination.
const START_HA_DEG: f64 = 15.0;
/// The turn from one point to the next, and what the guider is asked for to get it (the mount runs on past the request).
const STEP_DEG: f64 = 22.0;
const ASKED_PER_STEP: f64 = 17.0;
/// The limits of where a point is taken: near the meridian and well up.
const MOST_HA_DEG: f64 = 60.0;
const LOWEST_DEG: f64 = 30.0;
/// The settle after a move, stock's.
const SETTLE: Duration = Duration::from_secs(4);
/// An adjustment left running is ended.
const LONGEST: Duration = Duration::from_secs(1800);
const EXPOSURE_MS: u64 = 2000;
/// This many frames in a row with none at all: the view is gone.
const NO_FRAMES: u32 = 10;
const FRAME_TIMEOUT: Duration = Duration::from_secs(30);
const SOLVE_TIMEOUT: Duration = Duration::from_secs(60);

struct Run {
    view: PathBuf,
    stack: PathBuf,
    mount: Mount,
    hub: Arc<Hub>,
    site: Site,
    settle: Duration,
    stops: u64,
    cancels: u64,
    began: Instant,
    /// The stage the app was last told, and how many retries so far.
    stage: (&'static str, u8),
    retries: u32,
    moves: u32,
    /// How far round the telescope has been turned from the start.
    at: f64,
    /// Frames in a row the view did not give.
    no_frames: u32,
    /// Since when the knobs have been watched.
    adjusting: Option<Instant>,
}

/// The app's screen leaves a run only on this.
fn say_canceled(hub: &Hub, lapse_ms: u64) {
    if let Some(line) = event_line(&ev::eq_mode_pa("cancel", lapse_ms, None, None)) {
        hub.broadcast(&line);
    }
}

impl Run {
    fn event(&self, event: Value) {
        // nothing of a run follows its cancel
        if self.ended() {
            return;
        }
        if let Some(line) = event_line(&event) {
            self.hub.broadcast(&line);
        }
    }

    fn lapse(&self) -> u64 {
        self.began.elapsed().as_millis() as u64
    }

    fn say_stage(&mut self, stage: &'static str, code: u8, error: Option<(f64, f64)>) {
        self.stage = (stage, code);
        *self.hub.polar_stage.lock().unwrap_or_else(|e| e.into_inner()) = self.stage;
        self.event(ev::pa_stage(stage, code, self.lapse(), self.retries, error));
    }

    fn working(&self) {
        self.event(ev::eq_mode_pa("working", self.lapse(), None, None));
    }

    fn complete(&self, error: (f64, f64)) {
        self.event(ev::eq_mode_pa("complete", self.lapse(), Some(error), None));
    }

    /// Ended from outside: a stop, a park, or the view stopped.
    fn ended(&self) -> bool {
        self.hub.stops() != self.stops || self.hub.goto_cancels.load(Ordering::SeqCst) != self.cancels
    }

    /// RA (hours) and Dec of the place `offset` degrees round from the start.
    fn place(&self, offset: f64) -> (f64, f64) {
        let ha = START_HA_DEG - offset;
        ((freestar_sun::sidereal_hours(unix_now(), self.site.1) - ha / 15.0).rem_euclid(24.0), self.site.0)
    }

    /// Takes the mount to the start and leaves it with tracking off.
    fn to_start(&self) -> Result<(), Stop> {
        // on a level tripod the RA axis is the vertical: the run would turn the base and report nonsense
        if !self.mount.equatorial() {
            return Err(Stop::Mount);
        }
        if self.mount.wait_idle(IDLE_LIMIT, &|| self.ended()) == Slew::Canceled {
            return Err(Stop::Canceled);
        }
        let (ra, dec) = self.place(0.0);
        {
            // a stop or a park takes this lock too, so no slew is sent after one
            let _slew = self.hub.slew.lock().unwrap_or_else(|e| e.into_inner());
            if self.ended() {
                return Err(Stop::Canceled);
            }
            if near_sun(ra, dec, unix_now()) || self.mount.goto(ra, dec).is_err() {
                return Err(Stop::Mount);
            }
        }
        self.moved()?;
        self.mount.tracking(false).map_err(|_| Stop::Mount)?;
        // the guider answers 0 whatever the mount said
        if self.mount.is_tracking() == Some(false) { Ok(()) } else { Err(Stop::Mount) }
    }

    /// Waits for a move to finish.
    fn moved(&self) -> Result<(), Stop> {
        match self.mount.wait_idle(self.mount.1, &|| self.ended()) {
            Slew::Done => Ok(()),
            Slew::Canceled => {
                // a park or abort from the app has the mount (and counts as a cancel); a stop of the view does not move it
                if self.hub.goto_cancels.load(Ordering::SeqCst) == self.cancels {
                    self.mount.abort();
                }
                Err(Stop::Canceled)
            }
            Slew::TooLong => {
                self.mount.abort();
                Err(Stop::Mount)
            }
        }
    }

    fn start_view(&self) -> Result<(), Stop> {
        match call(&self.view, "iscope_start_view", &json!({"mode": "star"}), SOLVE_TIMEOUT) {
            Ok(r) if r["code"] == 0 => Ok(()),
            _ => Err(Stop::Mount),
        }
    }

    /// A frame taken now, and what it solves to (hinted by where the mount says it points).
    fn shot(&mut self, wide: bool) -> Option<(f64, Value)> {
        let taken = call(&self.view, "save_frame", &json!({"exposure_ms": EXPOSURE_MS, "stars": true}), FRAME_TIMEOUT).ok().filter(|r| r["code"] == 0);
        let Some(taken) = taken else {
            self.no_frames += 1;
            // a view that is gone answers at once: not asked in a tight loop
            std::thread::sleep(self.settle.min(Duration::from_secs(1)));
            return None;
        };
        self.no_frames = 0;
        let at = unix_now();
        let hint = self.mount.position().unwrap_or_else(|| self.place(self.at));
        let ask = json!({"ra": hint.0, "dec": hint.1, "exposure_ms": taken["result"]["exposure_ms"], "wide": wide});
        let solved = call(&self.stack, "solve_frame", &ask, SOLVE_TIMEOUT).ok().filter(|r| r["code"] == 0)?;
        Some((at, solved["result"].clone()))
    }

    /// The whole run: the three points, then the knobs.
    fn align(&mut self) -> Result<(), Stop> {
        self.start_view()?;
        self.to_start()?;
        let points = measure(self, STEP_DEG)?;
        let axis = axis(points.map(|p| p[0]), self.site).ok_or(Stop::Solve)?;
        let third = points[2];
        let error = stock_error(pole_error(axis, self.site));
        self.say_stage("calc3", 14, Some(error));
        self.working();
        *self.hub.polar.lock().unwrap_or_else(|e| e.into_inner()) = Some((axis, third));
        self.complete(error);
        self.adjusting = Some(Instant::now());
        let site = self.site;
        adjust(self, axis, third, site);
        if self.ended() {
            return Ok(());
        }
        if self.no_frames >= NO_FRAMES {
            return Err(Stop::Mount);
        }
        // the app asked for a last reading; or time ran out, and the last figure is not left looking live
        if self.hub.polar_finish.load(Ordering::SeqCst) {
            self.read_once(axis, third)?;
        } else {
            self.working();
        }
        Ok(())
    }

    /// One fresh reading from the telescope where it is, against the points already taken.
    fn read_once(&mut self, axis: Dir, third: Frame) -> Result<(), Stop> {
        let now = self.take().and_then(|f| knobs(axis, third, f)).ok_or(Stop::Solve)?;
        let error = stock_error(pole_error(now, self.site));
        self.say_stage("calc4", 17, Some(error));
        self.working();
        self.complete(error);
        Ok(())
    }

    fn run(mut self, recheck: Option<(Dir, Frame)>) {
        self.working();
        let end = match recheck {
            Some((axis, third)) => self.start_view().and_then(|()| self.read_once(axis, third)),
            None => {
                self.say_stage("start", 1, None);
                self.align()
            }
        };
        // the view is ours unless the app has already stopped or replaced it
        if self.hub.stops() == self.stops {
            let _ = call(&self.view, "iscope_stop_view", &json!({}), CALL_TIMEOUT);
        }
        // also here for a park or a view stop; before the camera is let go, so that it cannot land in the next run
        if self.ended() {
            say_canceled(&self.hub, self.lapse());
        }
        // before the camera is let go: a stop for this run must not find the flag cleared under the next one
        self.hub.polar_running.store(false, Ordering::SeqCst);
        release(&self.hub);
        match end {
            Err(stop) if !self.ended() && stop != Stop::Canceled => {
                let (code, error) = if stop == Stop::Solve { (251, "solve failed") } else { (207, "fail to operate") };
                self.event(ev::pa_stage("fail", 0, self.lapse(), self.retries, None));
                self.event(ev::eq_mode_pa("fail", self.lapse(), None, Some((code, error))));
            }
            _ => {}
        }
    }
}

/// The error as stock gives it, (x, y) in degrees: its x runs the other way from azimuth.
fn stock_error(e: PoleError) -> (f64, f64) {
    (-e.az_deg, e.alt_deg)
}

impl Ops for Run {
    fn turn_to(&mut self, offset: f64) -> bool {
        let delta = offset - self.at;
        let degree = (delta * ASKED_PER_STEP / STEP_DEG).round();
        let degree = if degree == 0.0 { delta.signum() } else { degree } as i64;
        let (moving, settling) = if self.moves == 0 { (("move1", 5), ("delay1", 6)) } else { (("move2", 10), ("delay2", 11)) };
        self.moves += 1;
        self.say_stage(moving.0, moving.1, None);
        self.working();
        {
            let _slew = self.hub.slew.lock().unwrap_or_else(|e| e.into_inner());
            // the guider's angle is positive westward (its timed move east turns the telescope west; seen on a unit, 2026-12-28)
            if self.ended() || self.mount.move_by_angle(-degree).is_err() {
                return false;
            }
        }
        if self.moved().is_err() {
            return false;
        }
        self.at = offset;
        self.say_stage(settling.0, settling.1, None);
        std::thread::sleep(self.settle);
        true
    }

    fn take(&mut self) -> Option<Frame> {
        // a telescope that tracks is not fixed to the ground: its figure would be wrong, not merely old
        if self.mount.is_tracking() != Some(false) {
            std::thread::sleep(self.settle.min(Duration::from_secs(1)));
            return None;
        }
        let (at, r) = self.shot(false).or_else(|| {
            if self.adjusting.is_some() || self.no_frames > 0 {
                return None;
            }
            // a mount that does not know where it points hints too far off: as a goto does, search the whole sky and sync to it. The
            // figure is not taken from that solve, whose roll may be the fallback's (good to a degree only)
            let (_, wide) = self.shot(true)?;
            self.mount.sync(wide["ra"].as_f64()?, wide["dec"].as_f64()?).ok()?;
            self.shot(false)
        })?;
        Some(frame(at, self.site, r["ra"].as_f64()?, r["dec"].as_f64()?, r["roll"].as_f64()?))
    }

    fn allowed(&self, offset: f64) -> bool {
        let (ra, dec) = self.place(offset);
        let now = unix_now();
        (START_HA_DEG - offset).abs() <= MOST_HA_DEG && !near_sun(ra, dec, now) && freestar_sun::horizontal(now, self.site.0, self.site.1, ra, dec).0 >= LOWEST_DEG
    }

    fn canceled(&self) -> bool {
        self.ended() || self.adjusting.is_some_and(|since| since.elapsed() > LONGEST || self.no_frames >= NO_FRAMES || self.hub.polar_finish.load(Ordering::SeqCst))
    }

    fn retrying(&mut self, count: u32) {
        self.retries = count;
        self.event(ev::pa_stage(self.stage.0, self.stage.1, self.lapse(), count, None));
    }

    fn report(&mut self, error: PoleError, stale: bool) {
        // an old figure is not sent as a live one
        if stale {
            self.working();
        } else {
            self.complete(stock_error(error));
        }
    }
}

/// `start_polar_align`, answered at once and run on a thread of its own. `None` for any other request and for the one-star form, which
/// stay with stock.
pub(crate) fn begin(request: &Value, view: &Path, stack: &Path, mount: Mount, hub: &Arc<Hub>) -> Option<Vec<String>> {
    begin_with(request, view, stack, mount, hub, &crate::plan::guider_site, SETTLE)
}

pub(crate) fn begin_with(request: &Value, view: &Path, stack: &Path, mount: Mount, hub: &Arc<Hub>, site: &dyn Fn() -> Option<Site>, settle: Duration) -> Option<Vec<String>> {
    if request["method"] != "start_polar_align" || request["params"]["is_one_star"] == true {
        return None;
    }
    let ok = json!({"code": 0, "result": 0});
    let refused = |code: i64| json!({"code": code, "error": if code == 203 { "equipment is busy" } else { "fail to operate" }});
    let restart = request["params"]["restart"] != false;
    // the app's last reading of an adjustment under way
    if !restart && hub.polar_running.load(Ordering::SeqCst) {
        hub.polar_finish.store(true, Ordering::SeqCst);
        return answer(request, ok);
    }
    let recheck = if restart { None } else { *hub.polar.lock().unwrap_or_else(|e| e.into_inner()) };
    // one reading is not a run: with nothing measured there is nothing to read against, and the mount is not to move
    if !restart && recheck.is_none() {
        return answer(request, refused(207));
    }
    // a plan owns the mount and the camera, also while it waits
    if hub.plan_running.load(Ordering::SeqCst) {
        return answer(request, refused(203));
    }
    let Some(site) = site() else { return answer(request, refused(207)) };
    // taken before anything else: a stop or a park from here on cancels
    let (stops, cancels) = (hub.stops(), hub.goto_cancels.load(Ordering::SeqCst));
    let run = Run {
        view: view.to_path_buf(),
        stack: stack.to_path_buf(),
        mount,
        hub: hub.clone(),
        site,
        settle,
        stops,
        cancels,
        began: Instant::now(),
        stage: ("start", 1),
        retries: 0,
        moves: 0,
        at: 0.0,
        no_frames: 0,
        // a re-check takes the telescope where it is: no whole-sky search, no sync
        adjusting: recheck.is_some().then(Instant::now),
    };
    if let Err(code) = claim(run.place(0.0), stack, hub) {
        return answer(request, refused(code));
    }
    hub.polar_finish.store(false, Ordering::SeqCst);
    hub.polar_running.store(true, Ordering::SeqCst);
    if std::thread::Builder::new().name("front-polar".into()).spawn(move || run.run(recheck)).is_err() {
        release(hub);
        hub.polar_running.store(false, Ordering::SeqCst);
        return answer(request, refused(207));
    }
    answer(request, ok)
}

/// `stop_polar_align` and `pause_polar_align` (the app's cancel button): ends a run under way (both are sent also when there is none).
pub(crate) fn stop(request: &Value, mount: Mount, hub: &Hub) -> Vec<String> {
    if hub.polar_running.load(Ordering::SeqCst) {
        let _slew = hub.slew.lock().unwrap_or_else(|e| e.into_inner());
        hub.goto_cancels.fetch_add(1, Ordering::SeqCst);
        mount.abort();
        // at once: the run may be in a solve for half a minute
        if request["method"] == "pause_polar_align" {
            let (stage, code) = *hub.polar_stage.lock().unwrap_or_else(|e| e.into_inner());
            let mut paused = ev::pa_stage(stage, code, 0, 0, None);
            paused["paused"] = json!(true);
            if let Some(line) = event_line(&paused) {
                hub.broadcast(&line);
            }
        }
        say_canceled(hub, 0);
    }
    answer(request, json!({"code": 0, "result": 0})).unwrap_or_default()
}

#[cfg(test)]
#[path = "polar_run_tests.rs"]
mod tests;
