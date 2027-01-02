// SPDX-License-Identifier: GPL-3.0-or-later
//! The app's goto under the hand-over (design `2026-12-16-goto-design.md`): move the mount, measure where it points from a frame,
//! correct. Stock's events (`docs/validation/goto-stock.md`); the ends it was not seen to send are ours in its shape.
use crate::backend::{call, event_line, reply_parts, CALL_TIMEOUT};
use crate::events::Hub;
use crate::moon::{self, Seen};
use crate::mount::{Mount, Slew, IDLE_LIMIT};
use crate::sun::{near_sun, separation};
use freestar_events::goto as ev;
use freestar_events::stack::{auto_focus, AutoFocus};
use freestar_events::view as view_ev;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Where the mount pointed (RA hours, Dec) when the Moon's disc was seen, and what was seen.
type Sighting = ((f64, f64), Seen);

/// Within this of the target, in degrees, the goto is done (the picture is about 0.7 by 1.3 degrees).
const CENTERED_DEG: f64 = 0.1;
/// A solve further than this from the target is not believed: the mount is never synced to it.
const WRONG_SOLVE_DEG: f64 = 5.0;
const CORRECTIONS: u64 = 3;
/// How often a slew under way reports where the mount is (stock: about once a second).
const SLEW_REPORT: Duration = Duration::from_secs(1);
const FRAME_TIMEOUT: Duration = Duration::from_secs(30);
/// The exposure (ms) a solve's frame is taken at: stock's `Exposure-AutoGoto` is 2 s at gain 80 (1700 stars in a clear frame; the star view's 0.5 s
/// frame showed 5 to 18 in haze and moonlight, too few to solve).
const SOLVE_EXPOSURE_MS: u64 = 2000;
/// A solve may load a star tile first, and a failing one takes its time.
const SOLVE_TIMEOUT: Duration = Duration::from_secs(60);
/// Requests that move the mount or end the session: a goto under way gives up, and leaves the mount to them.
pub(crate) const INTERRUPTS: [&str; 10] = [
    "scope_park", "scope_abort_slew", "scope_move", "scope_speed_move", "scope_move_to_horizon", "scope_goto", "scope_move_left_by_angle",
    "scope_fine_move", "pi_shutdown", "pi_reboot",
];

pub(crate) fn unix_now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// The target of a view start: RA in hours and Dec in degrees of date. `[-1, -1]` means where the scope points: no goto.
/// What a view start points the scope at: a star field (solved and corrected) or the Moon (slewed to, never solved).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Body {
    Star,
    Moon,
}

/// `None` for a `solar_sys` start that is not the Moon (planets are not built).
fn body(params: &Value) -> Option<Body> {
    match (params["mode"].as_str(), params["target_type"].as_str()) {
        (Some("solar_sys"), Some("moon")) => Some(Body::Moon),
        (Some("solar_sys"), _) => None,
        _ => Some(Body::Star),
    }
}

fn target(request: &Value) -> Option<(f64, f64)> {
    if request["method"] != "iscope_start_view" {
        return None;
    }
    let t = request["params"]["target_ra_dec"].as_array()?;
    let (ra, dec) = (t.first()?.as_f64()?, t.get(1)?.as_f64()?);
    (ra != -1.0 || dec != -1.0).then_some((ra, dec))
}

/// The methods of a client's line: one request, or the elements of a batch.
pub(crate) fn methods(line: &str) -> Vec<String> {
    match serde_json::from_str::<Value>(line).ok() {
        Some(Value::Array(a)) => a.iter().filter_map(|v| v["method"].as_str().map(str::to_owned)).collect(),
        Some(v) => v["method"].as_str().map(str::to_owned).into_iter().collect(),
        None => vec![],
    }
}

/// A client's request on its way to stock: one that moves the mount ends a goto before it can slew again. The guider refuses a
/// park or a move while a slew runs, so that one is stopped and waited out before the request is let through.
pub(crate) fn interrupted(hub: &Hub, mount: Mount, line: &str) {
    // a batch is an array of requests: the first that moves the mount is the one that counts
    let Some(method) = methods(line).into_iter().find(|m| INTERRUPTS.contains(&m.as_str())) else { return };
    let _slew = hub.slew.lock().unwrap_or_else(|e| e.into_inner());
    // counted whether or not a goto is running yet: one that is still starting must see it
    hub.goto_cancels.fetch_add(1, Ordering::SeqCst);
    if method != "scope_abort_slew" && hub.goto_running.load(Ordering::SeqCst) {
        mount.abort();
        mount.wait_idle(IDLE_LIMIT, &|| false);
    }
}

/// A request that would take the camera from a running goto: refused before anything stops the view. `None` lets it go on.
pub(crate) fn busy(hub: &Hub, items: &[(PathBuf, Value)], prelude: &[(PathBuf, Value)]) -> Option<Vec<String>> {
    let plan = hub.plan_running.load(Ordering::SeqCst);
    // the app starts a stack after it starts a mosaic's view: the plan stacks each center, so that start is answered done and sent nowhere
    if hub.mosaic_running.load(Ordering::SeqCst) != 0 && !items.is_empty() && items.iter().all(|(_, r)| r["method"] == "iscope_start_stack") {
        return Some(items.iter().filter_map(|(_, r)| answer(r, json!({"code": 0, "result": 0}))).flatten().collect());
    }
    // a goto of the app's own would take the mount from a plan that is waiting for its window
    let goes = plan && items.iter().any(|(_, r)| target(r).is_some());
    if !goes && (prelude.is_empty() || !(hub.goto_running.load(Ordering::SeqCst) || plan)) {
        return None;
    }
    Some(items.iter().filter_map(|(_, r)| answer(r, json!({"code": 203, "error": "equipment is busy"}))).flatten().collect())
}

enum End {
    Centered,
    Failed(i64, &'static str),
    Canceled,
}

struct Goto {
    view: PathBuf,
    stack: PathBuf,
    mount: Mount,
    hub: Arc<Hub>,
    target: (f64, f64),
    params: Value,
    stops: u64,
    cancels: u64,
    began: Instant,
    count: u64,
    /// How far the mount has been moved by syncs to solves so far, in degrees.
    synced_deg: f64,
    /// A whole-sky solve is made once per goto, for a mount that does not know where it points.
    wide_tried: bool,
    body: Body,
    /// The target was computed here (a Moon start without coordinates, from this site: latitude, longitude east), so the disc is looked for and
    /// centered after the slew, and a mount that cannot find it is synced on a star field.
    center: Option<(f64, f64)>,
    /// A caller that runs the goto as a step of its own (a plan) can end it too.
    outside: Box<dyn Fn() -> bool + Send>,
}

impl Goto {
    fn canceled(&self) -> bool {
        self.hub.stops() != self.stops || self.hub.goto_cancels.load(Ordering::SeqCst) != self.cancels || (self.outside)()
    }

    fn event(&self, event: Value) {
        if let Some(line) = event_line(&event) {
            self.hub.broadcast(&line);
        }
    }

    fn lapse(&self) -> u64 {
        self.began.elapsed().as_millis() as u64
    }

    /// The overall `AutoGoto` event.
    fn auto(&self, state: &str) -> Value {
        ev::auto_goto(state, self.lapse(), self.count)
    }

    fn solving(&self, state: &str, error: Option<(i64, &str)>) {
        let page = ev::plate_solve_page(state, self.count, error);
        let whole = ev::plate_solve(if state == "start" { "working" } else { state }, error);
        // stock starts the whole before its page, and ends them the other way round
        if state == "start" {
            self.event(whole);
            self.event(page);
        } else {
            self.event(page);
            self.event(whole);
        }
    }

    /// The view the goto runs in: the star view, with stock's `View` event carrying the target.
    fn start_view(&self) -> bool {
        let mode = if self.body == Body::Moon { "solar_sys" } else { "star" };
        let mut ask = json!({"mode": mode});
        if self.body == Body::Moon {
            ask["target_type"] = json!("moon");
        }
        let Ok(reply) = call(&self.view, "iscope_start_view", &ask, SOLVE_TIMEOUT) else { return false };
        self.event(view_ev::star_target(mode, &self.params["target_ra_dec"], &self.params["target_name"], self.params["lp_filter"] == true, self.body == Body::Moon));
        for e in reply["events"].as_array().into_iter().flatten().filter(|e| e["Event"] != "View") {
            self.event(e.clone());
        }
        reply["code"] == 0
    }

    /// Stock's `AutoGotoStep` failure after a solve that found nothing.
    fn step_failed(&self) {
        self.event(ev::auto_goto_step_failed(self.lapse(), self.count));
    }

    /// Where the mount points, from a frame taken now.
    fn measure(&self, wide: bool) -> Option<(f64, f64)> {
        self.solve_at(self.target, SOLVE_EXPOSURE_MS, wide)
    }

    /// Where a frame of `exposure_ms` solves to, with `hint` (RA hours, Dec) as the guess.
    fn solve_at(&self, hint: (f64, f64), exposure_ms: u64, wide: bool) -> Option<(f64, f64)> {
        let frame = call(&self.view, "save_frame", &json!({"exposure_ms": exposure_ms, "stars": true}), FRAME_TIMEOUT).ok().filter(|r| r["code"] == 0)?;
        let ask = json!({"ra": hint.0, "dec": hint.1, "exposure_ms": frame["result"]["exposure_ms"], "wide": wide});
        let solved = call(&self.stack, "solve_frame", &ask, SOLVE_TIMEOUT).ok().filter(|r| r["code"] == 0)?;
        solved["result"]["ra"].as_f64().zip(solved["result"]["dec"].as_f64())
    }

    /// Sends the mount to (RA hours, Dec) and waits for it to get there: the end it makes of the goto if it cannot.
    fn slew_to(&self, ra: f64, dec: f64) -> Result<(), End> {
        // the mount ignores a slew while it clears backlash after a stop
        if self.mount.wait_idle(IDLE_LIMIT, &|| self.canceled()) == Slew::Canceled {
            return Err(End::Canceled);
        }
        {
            // a stop or a park takes this lock too, so no slew is sent after one
            let _slew = self.hub.slew.lock().unwrap_or_else(|e| e.into_inner());
            if self.canceled() {
                return Err(End::Canceled);
            }
            // every slew, the corrections too: the Sun moves, and a goto can take minutes
            if near_sun(ra, dec, unix_now()) {
                return Err(End::Failed(207, "too close to the sun"));
            }
            if let Err(code) = self.mount.goto(ra, dec) {
                return Err(End::Failed(code, "fail to operate"));
            }
        }
        // on the way the app is told where the mount is, about once a second, as stock tells it: it draws the pointing from these
        let told = std::cell::Cell::new(Instant::now());
        let report = || {
            if told.get().elapsed() < SLEW_REPORT {
                return;
            }
            told.set(Instant::now());
            if let Some((now_ra, now_dec)) = self.mount.position() {
                self.event(ev::scope_goto_working(self.lapse(), now_ra, now_dec, separation((now_ra * 15.0, now_dec), (ra * 15.0, dec))));
            }
        };
        match self.mount.wait_idle_watched(self.mount.1, &|| self.canceled(), &report) {
            Slew::Done => Ok(()),
            Slew::Canceled => {
                // a park or abort from the app has the mount (and counts as a cancel); a stop of the view does not move it
                if self.hub.goto_cancels.load(Ordering::SeqCst) == self.cancels {
                    self.mount.abort();
                }
                Err(End::Canceled)
            }
            Slew::TooLong => {
                self.mount.abort();
                Err(End::Failed(207, "fail to operate"))
            }
        }
    }

    /// What a short frame shows: the Moon's disc, nothing, or no answer.
    fn look(&self) -> Option<Option<Seen>> {
        call(&self.view, "save_frame", &json!({"exposure_ms": moon::FRAME_MS}), FRAME_TIMEOUT).ok().filter(|r| r["code"] == 0)?;
        let found = call(&self.stack, "find_disc", &json!({}), CALL_TIMEOUT).ok().filter(|r| r["code"] == 0)?;
        Some(Seen::from_reply(&found["result"]))
    }

    /// Looks around the computed place, nearest rings first, for the disc; the mount is left where it was seen, or back at the computed place.
    fn search(&self, home: (f64, f64)) -> Result<Option<Sighting>, End> {
        for radius in moon::RINGS_DEG {
            for (along_ra, along_dec) in moon::ring(radius) {
                let at = moon::moved(home, along_ra, along_dec);
                self.slew_to(at.0, at.1)?;
                if let Some(Some(seen)) = self.look() {
                    return Ok(Some((at, seen)));
                }
            }
        }
        self.slew_to(home.0, home.1)?;
        Ok(None)
    }

    /// Two small moves of the mount, and how the disc shifted in the picture for each: the map from the mount's moves to the picture.
    /// The mount ends where the first look was taken from.
    fn calibrate(&self, at: (f64, f64), base: Seen) -> Result<Option<moon::Map>, End> {
        let mut shifted = [base; 2];
        for (i, (along_ra, along_dec)) in [(moon::PROBE_DEG, 0.0), (0.0, moon::PROBE_DEG)].into_iter().enumerate() {
            let to = moon::moved(at, along_ra, along_dec);
            self.slew_to(to.0, to.1)?;
            match self.look() {
                Some(Some(seen)) => shifted[i] = seen,
                _ => {
                    self.slew_to(at.0, at.1)?;
                    return Ok(None);
                }
            }
        }
        self.slew_to(at.0, at.1)?;
        Ok(moon::Map::from_probes(base, shifted[0], shifted[1], moon::PROBE_DEG))
    }

    /// The Moon's disc was not found around the computed place `home`: the mount may be far from where it thinks it points. Sync it on a star field
    /// away from the Moon, as a star goto's recovery does, and look again. Once per goto. Stars not found (cloud, haze), or a field too near the Sun to
    /// go to: the mount is not synced and goes back to the computed place, so nothing is worse than before.
    fn recover(&self, home: (f64, f64)) -> Result<Option<Sighting>, End> {
        let Some((lat, lon)) = self.center else { return Ok(None) };
        let now = unix_now();
        let field = moon::reference_field(freestar_sun::sidereal_hours(now, lon), lat, home);
        eprintln!("freestar-front: the Moon's disc was not found around the computed place; the mount is synced on a star field first");
        match self.slew_to(field.0, field.1) {
            Err(End::Failed(207, "too close to the sun")) => return Ok(None),
            other => other?,
        }
        let solved = self.solve_at(field, moon::REFERENCE_EXPOSURE_MS, true);
        if self.canceled() {
            return Err(End::Canceled);
        }
        let Some((ra, dec)) = solved else {
            eprintln!("freestar-front: no stars were solved at the star field; the mount was not synced");
            self.slew_to(home.0, home.1)?;
            return Ok(None);
        };
        {
            let _slew = self.hub.slew.lock().unwrap_or_else(|e| e.into_inner());
            if self.canceled() {
                return Err(End::Canceled);
            }
            if let Err(code) = self.mount.sync(ra, dec) {
                return Err(End::Failed(code, "fail to operate"));
            }
        }
        self.slew_to(home.0, home.1)?;
        let found = match self.look() {
            Some(Some(seen)) => Some((home, seen)),
            Some(None) => self.search(home)?,
            None => None,
        };
        if found.is_none() {
            eprintln!("freestar-front: the mount was synced and the Moon's disc was still not found: the disc finder is the suspect");
        }
        Ok(found)
    }

    /// Puts the Moon's disc in the middle of the picture, from the computed place. Where it cannot, the mount is left at a place the disc was
    /// seen from, or at the computed one when it was not seen anywhere: the goto still completes and the app can nudge with its arrows.
    fn center_moon(&self) -> Result<(), End> {
        let home = self.target;
        let mut at = home;
        let mut seen = match self.look() {
            Some(Some(seen)) => seen,
            Some(None) => match self.search(home)? {
                Some((found_at, seen)) => {
                    at = found_at;
                    seen
                }
                None => match self.recover(home)? {
                    Some((found_at, seen)) => {
                        at = found_at;
                        seen
                    }
                    None => return Ok(()),
                },
            },
            None => return Ok(()),
        };
        // `part` of each computed move is made: halved when one loses the disc (a map measured on a disc cut by the edge can overshoot)
        let (mut map, mut before, mut part) = (None, f64::MAX, 1.0);
        for _ in 0..moon::PASSES {
            if map.is_none() {
                map = self.calibrate(at, seen)?;
            }
            let Some(m) = &map else {
                eprintln!("freestar-front: Moon centering: the test moves gave no map of the picture");
                break;
            };
            let (along_ra, along_dec) = m.mount_move(seen.shift());
            let miss = along_ra.hypot(along_dec);
            eprintln!("freestar-front: Moon centering: {miss:.3} degrees to move, disc at the edge: {}", seen.touches_edge);
            if miss <= moon::CENTERED_DEG && !seen.touches_edge {
                return Ok(());
            }
            // a move that did not bring it closer: the map was measured on a disc cut by the edge, so it is measured again from here
            if miss > before {
                map = None;
                before = f64::MAX;
                continue;
            }
            // a part move is only asked for that part of the gain
            before = miss * (1.0 - 0.3 * part);
            let to = moon::moved(at, along_ra * part, along_dec * part);
            self.slew_to(to.0, to.1)?;
            match self.look() {
                Some(Some(next)) => (at, seen) = (to, next),
                Some(None) => {
                    eprintln!("freestar-front: Moon centering: the move lost the disc; back to where it was seen");
                    self.slew_to(at.0, at.1)?;
                    (map, before, part) = (None, f64::MAX, part / 2.0);
                }
                // no frame: not left at a place nothing was seen from (after a stop this moves nothing and ends the goto)
                None => {
                    self.slew_to(at.0, at.1)?;
                    break;
                }
            }
        }
        Ok(())
    }

    fn run(&mut self) -> End {
        if !self.start_view() {
            return End::Failed(207, "no view");
        }
        self.event(self.auto("working"));
        let mut start = page("start");
        start["target_ra_dec"] = self.params["target_ra_dec"].clone();
        start["target_name"] = self.params["target_name"].clone();
        self.event(start);
        let (ra, dec) = self.target;
        loop {
            self.count += 1;
            self.event(self.auto("working"));
            let mut page = page("working");
            page["count"] = json!(self.count);
            self.event(page);
            // the second pass of a centered Moon goto stays where the disc was put
            if !(self.center.is_some() && self.count == 2) {
                if let Err(end) = self.slew_to(ra, dec) {
                    return end;
                }
            }
            self.event(ev::scope_goto_complete(self.lapse(), ra, dec));
            if self.body == Body::Moon {
                if self.center.is_some() && self.count == 1 {
                    if let Err(end) = self.center_moon() {
                        return end;
                    }
                    // a stop during a look ends the centering without a slew that would notice it
                    if self.canceled() {
                        return End::Canceled;
                    }
                }
                // a Moon frame has no stars to solve: stock's solve fails once, it goes again, and the second pass ends the goto
                self.solving("start", None);
                if self.count == 1 {
                    self.solving("fail", Some((251, "solve failed")));
                    self.step_failed();
                    continue;
                }
                self.solving("complete", None);
                return End::Centered;
            }
            self.solving("start", None);
            let mut solved = self.measure(false);
            if self.canceled() {
                return End::Canceled;
            }
            let believed = |s: Option<(f64, f64)>| s.is_some_and(|s| separation((s.0 * 15.0, s.1), (ra * 15.0, dec)) <= WRONG_SOLVE_DEG);
            if !believed(solved) && !self.wide_tried {
                // the mount may be a long way from where it thinks it points (set down on another heading): as stock does, a failed
                // step, then a solve of the whole sky, and the mount is synced to it however far that is
                self.wide_tried = true;
                self.step_failed();
                let wide = self.measure(true);
                if self.canceled() {
                    return End::Canceled;
                }
                if let Some(wide) = wide {
                    let _slew = self.hub.slew.lock().unwrap_or_else(|e| e.into_inner());
                    if self.canceled() {
                        return End::Canceled;
                    }
                    if let Err(code) = self.mount.sync(wide.0, wide.1) {
                        return End::Failed(code, "fail to operate");
                    }
                    continue;
                }
                solved = None;
            }
            let Some(solved) = solved else {
                self.solving("fail", Some((251, "solve failed")));
                return End::Failed(251, "solve failed");
            };
            let off = separation((solved.0 * 15.0, solved.1), (ra * 15.0, dec));
            // a solve that far from the target is not believed, and not reported as a good one
            if off > WRONG_SOLVE_DEG {
                self.solving("fail", Some((251, "solve failed")));
                return End::Failed(251, "solve failed");
            }
            self.solving("complete", None);
            if off <= CENTERED_DEG {
                return End::Centered;
            }
            // each sync moves the mount's idea of where it points: together they may not move it further than one wrong solve may
            self.synced_deg += off;
            if self.synced_deg > WRONG_SOLVE_DEG || self.count > CORRECTIONS {
                return End::Failed(251, "solve failed");
            }
            let _slew = self.hub.slew.lock().unwrap_or_else(|e| e.into_inner());
            if self.canceled() {
                return End::Canceled;
            }
            if let Err(code) = self.mount.sync(solved.0, solved.1) {
                return End::Failed(code, "fail to operate");
            }
        }
    }

    fn finish(&self, end: End) {
        self.finish_with(&end);
    }

    fn finish_with(&self, end: &End) {
        match *end {
            End::Centered => {
                self.event(page("complete"));
                self.event(self.auto("complete"));
            }
            End::Failed(code, error) => {
                let error = if error == "no view" { "fail to operate" } else { error };
                for mut e in [page("fail"), self.auto("fail")] {
                    e["code"] = json!(code);
                    e["error"] = json!(error);
                    self.event(e);
                }
            }
            End::Canceled => {
                self.event(aborted());
                self.event(self.auto("cancel"));
            }
        }
    }
}

/// The answer to `iscope_match_target_name`, which the app asks before a stack and titles the picture from: stock matches the
/// pointing against its catalogue and gives the name it had and the name it found. We match nothing: both are the name the view
/// was started with (`Unknown`, stock's own word, when there is none). `None` for any other request.
pub(crate) fn match_target_name(request: &Value, hub: &Hub) -> Option<Vec<String>> {
    if request["method"] != "iscope_match_target_name" {
        return None;
    }
    let name = hub.target_name().unwrap_or_else(|| "Unknown".to_owned());
    answer(request, json!({"code": 0, "result": {"original_name": name, "matched_name": name, "changed": false}}))
}

pub(crate) fn answer(request: &Value, reply: Value) -> Option<Vec<String>> {
    Some(vec![reply_parts(request, &Ok(reply)).0])
}

/// Whether the stack daemon may be stacking: it says so, or it did not answer in time (a busy daemon is not an idle one, review R05).
/// A daemon that is not there, or answers badly, is not stacking.
pub(crate) fn maybe_stacking(stack: &Path) -> bool {
    match call(stack, "get_stack_state", &json!({}), CALL_TIMEOUT) {
        Ok(s) => s["result"]["stacking"] == true,
        Err(e) => matches!(e, crate::backend::BackendError::Timeout),
    }
}

/// The refusals before a goto starts, and the claim on the camera and the mount that a running one holds. `Err` is the reply's code.
pub(crate) fn claim(target: (f64, f64), stack: &Path, hub: &Hub) -> Result<(), i64> {
    if near_sun(target.0, target.1, unix_now()) {
        return Err(207);
    }
    if maybe_stacking(stack) || hub.initializing.swap(true, Ordering::SeqCst) {
        return Err(203);
    }
    hub.goto_running.store(true, Ordering::SeqCst);
    Ok(())
}

fn refusal(code: i64) -> Value {
    json!({"code": code, "error": if code == 207 { "too close to the sun" } else { "equipment is busy" }})
}

pub(crate) fn release(hub: &Hub) {
    hub.goto_running.store(false, Ordering::SeqCst);
    hub.initializing.store(false, Ordering::SeqCst);
}

/// The app's own solve button under the hand-over: stock has no camera then, so its `start_solve` only ever failed (D113). The frame
/// and the solver are a goto's; nothing is moved or synced. `get_solve_result` answers from the last such solve, and is stock's before one.
pub(crate) fn solve_request(request: &Value, view: &Path, stack: &Path, mount: Mount, hub: &Arc<Hub>) -> Option<Vec<String>> {
    let last = || hub.solved.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match request["method"].as_str()? {
        "get_solve_result" => answer(request, match last()? {
            Some(result) => json!({"code": 0, "result": result}),
            None => json!({"code": 215, "error": "no solve data"}),
        }),
        "start_solve" => {
            if hub.solving.swap(true, Ordering::SeqCst) {
                return answer(request, json!({"code": 203, "error": "already working"}));
            }
            let (view, stack, hub_) = (view.to_path_buf(), stack.to_path_buf(), hub.clone());
            let work = move || {
                let hub = hub_;
                let tell = |state: &str, extra: Value| {
                    let mut e = json!({"Event": "PlateSolve", "page": "preview", "tag": "Solve", "state": state});
                    e.as_object_mut().expect("an object").extend(extra.as_object().cloned().unwrap_or_default());
                    if let Some(line) = event_line(&e) {
                        hub.broadcast(&line);
                    }
                };
                tell("solving", json!({}));
                let frame = call(&view, "save_frame", &json!({"exposure_ms": SOLVE_EXPOSURE_MS, "stars": true}), FRAME_TIMEOUT).ok().filter(|r| r["code"] == 0);
                // the mount's place is the hint; the whole sky when that finds nothing (a mount that was never synced)
                let solved = frame.and_then(|frame| {
                    let (ra, dec) = mount.position()?;
                    [false, true].into_iter().find_map(|wide| {
                        let ask = json!({"ra": ra, "dec": dec, "exposure_ms": frame["result"]["exposure_ms"], "wide": wide});
                        let r = call(&stack, "solve_frame", &ask, SOLVE_TIMEOUT).ok().filter(|r| r["code"] == 0)?;
                        let (ra, dec) = r["result"]["ra"].as_f64().zip(r["result"]["dec"].as_f64())?;
                        Some(json!({"ra_dec": [ra, dec], "angle": r["result"]["roll"].as_f64().map(|a| (a + 180.0).rem_euclid(360.0) - 180.0)}))
                    })
                });
                *hub.solved.lock().unwrap_or_else(|e| e.into_inner()) = Some(solved.clone());
                hub.solving.store(false, Ordering::SeqCst);
                match solved {
                    Some(result) => tell("complete", json!({"result": result})),
                    None => tell("fail", json!({"code": 251, "error": "solve failed"})),
                }
            };
            if std::thread::Builder::new().name("front-solve".into()).spawn(work).is_err() {
                hub.solving.store(false, Ordering::SeqCst);
                return answer(request, json!({"code": 207, "error": "fail to operate"}));
            }
            answer(request, json!({"code": 0, "result": 0}))
        }
        _ => None,
    }
}

/// A view start with a target: answered at once, as stock does, and run on a thread of its own. `None` for any other request.
pub(crate) fn begin(request: &Value, view: &Path, stack: &Path, mount: Mount, hub: &Arc<Hub>) -> Option<Vec<String>> {
    begin_with(request, view, stack, mount, hub, &crate::plan::guider_site, unix_now())
}

/// `begin` with the site and the time given. The app's Moon button sends no coordinates: the Moon's place is computed here, from `site`
/// (latitude, longitude east) and `now`, and the disc is centered after the slew. Without a site that button is left to the view daemon.
pub(crate) fn begin_with(request: &Value, view: &Path, stack: &Path, mount: Mount, hub: &Arc<Hub>, site: &dyn Fn() -> Option<(f64, f64)>, now: f64) -> Option<Vec<String>> {
    let mut params = request["params"].clone();
    let (target, center) = match target(request) {
        Some(target) => (target, None),
        None if request["method"] == "iscope_start_view" && body(&params) == Some(Body::Moon) => {
            let (lat, lon) = site()?;
            let (ra, dec) = freestar_sun::moon::topocentric(now, lat, lon);
            params["target_ra_dec"] = json!([ra, dec]);
            ((ra, dec), Some((lat, lon)))
        }
        None => return None,
    };
    let Some(body) = body(&params) else { return answer(request, json!({"code": 207, "error": "fail to operate"})) };
    // taken before anything else: a stop or a park from here on cancels
    let (stops, cancels) = (hub.stops(), hub.goto_cancels.load(Ordering::SeqCst));
    if let Err(code) = claim(target, stack, hub) {
        return answer(request, refusal(code));
    }
    let mut goto = Goto {
        view: view.to_path_buf(),
        stack: stack.to_path_buf(),
        mount,
        hub: hub.clone(),
        target,
        params,
        stops,
        cancels,
        began: Instant::now(),
        count: 0,
        synced_deg: 0.0,
        wide_tried: false,
        body,
        center,
        outside: Box::new(|| false),
    };
    let work = move || {
        let end = goto.run();
        // free before the end is told, so what the app does on hearing it is not refused
        release(&goto.hub);
        let view_up = goto.hub.stops() == goto.stops && !matches!(end, End::Failed(_, "no view"));
        let centered = matches!(end, End::Centered);
        goto.finish(end);
        if centered && goto.body == Body::Moon {
            // stock's auto-focus fails on the Moon, and the app is told so
            goto.event(auto_focus(&AutoFocus {
                state: "fail",
                route: Some(json!(["View"])),
                lapse_ms: Some(0),
                center_xy: Some([540, 960]),
                error: Some("fail to operate"),
                code: Some(207),
                ..Default::default()
            }));
        }
        if view_up {
            goto.event(exposing());
        }
    };
    if std::thread::Builder::new().name("front-goto".into()).spawn(work).is_err() {
        release(hub);
        return answer(request, json!({"code": 207, "error": "fail to operate"}));
    }
    answer(request, json!({"code": 0, "result": 0}))
}

/// How a goto that was run as a step of something else ended.
pub(crate) enum Outcome {
    Centered,
    Failed(i64),
    Canceled,
}

/// The goto on the calling thread, for a plan: the same job and the same events as the app's, but the caller is told how it
/// ended instead of the app being answered, and the view is not announced as running again (the plan stacks next).
pub(crate) fn go(params: &Value, view: &Path, stack: &Path, mount: Mount, hub: &Arc<Hub>, outside: Box<dyn Fn() -> bool + Send>) -> Outcome {
    let Some(target) = target(&json!({"method": "iscope_start_view", "params": params})) else { return Outcome::Failed(207) };
    let (stops, cancels) = (hub.stops(), hub.goto_cancels.load(Ordering::SeqCst));
    if let Err(code) = claim(target, stack, hub) {
        return Outcome::Failed(code);
    }
    let mut goto = Goto {
        view: view.to_path_buf(),
        stack: stack.to_path_buf(),
        mount,
        hub: hub.clone(),
        target,
        params: params.clone(),
        stops,
        cancels,
        began: Instant::now(),
        count: 0,
        synced_deg: 0.0,
        wide_tried: false,
        body: body(params).unwrap_or(Body::Star),
        center: None,
        outside,
    };
    let end = goto.run();
    release(hub);
    goto.finish_with(&end);
    match end {
        End::Centered => Outcome::Centered,
        End::Failed(code, _) => Outcome::Failed(code),
        End::Canceled => Outcome::Canceled,
    }
}

/// The `AutoGoto` preview page's event.
fn page(state: &str) -> Value {
    ev::auto_goto_page(state, None)
}

fn aborted() -> Value {
    ev::auto_goto_page("fail", Some((253, "aborted")))
}

/// What stock sends when a goto is over and the view goes on. The app holds itself in the goto until it sees this.
fn exposing() -> Value {
    view_ev::continuous_exposure("working", 0, 0.0)
}

/// Whether a request ends the view or the stack that is opening: a stop of the goto alone does not.
pub(crate) fn stops_the_view(request: &Value) -> bool {
    match request["method"].as_str() {
        Some("iscope_stop_view") => request["params"]["stage"] != "AutoGoto",
        Some("iscope_stop_stack") => true, // the opening steps of a stack (a dark, a focus) end on it as on a stop of the view (review R06)
        _ => false,
    }
}

/// The app's stop. A running goto is canceled and its slew aborted; with `stage` `AutoGoto` the view goes on, so it is answered
/// here. `None` leaves the request to the ordinary path.
/// After a goto that failed, the app leaves its screen only by this stop, and waits for the events a stop sends: with no goto to
/// send them, they go with the reply.
pub(crate) fn stop(request: &Value, mount: Mount, hub: &Hub) -> Option<Vec<String>> {
    let stage = request["params"]["stage"].as_str();
    if stage.is_some_and(|s| s != "AutoGoto") {
        return None;
    }
    let running = hub.goto_running.load(Ordering::SeqCst);
    if running {
        let _slew = hub.slew.lock().unwrap_or_else(|e| e.into_inner());
        hub.goto_cancels.fetch_add(1, Ordering::SeqCst);
        mount.abort();
    }
    stage?;
    let mut lines = answer(request, json!({"code": 0, "result": 0}))?;
    if !running {
        let cancel = ev::auto_goto("cancel", 0, 0);
        lines.extend([aborted(), cancel, exposing()].iter().filter_map(event_line));
    }
    Some(lines)
}

#[cfg(test)]
#[path = "goto_tests.rs"]
pub(crate) mod tests;
#[cfg(test)]
#[path = "moon_goto_tests.rs"]
mod moon_tests;
