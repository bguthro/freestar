// SPDX-License-Identifier: GPL-3.0-or-later
//! The app's view plan under the hand-over (design `2026-12-16-view-plan-design.md`): targets with clock windows, run one after the other.
use crate::backend::{call, event_line, reply_parts, CALL_TIMEOUT};
use crate::events::Hub;
use crate::goto::{self, Outcome};
use crate::mount::Mount;
use serde_json::{json, Value};
use crate::initialize::{self, stock_call};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};


/// One target of a plan.
pub(crate) struct Item {
    pub(crate) name: String,
    pub(crate) start_min: i64,
    pub(crate) duration_min: i64,
    pub(crate) exposure_ms: u64,
    pub(crate) lp: bool,
    pub(crate) skip: bool,
    pub(crate) tele: bool,
    /// Stack for no longer than this, if the app set a time; else the window rules.
    pub(crate) stack_cap: Option<Duration>,
    /// What the goto is asked with, in the shape of a view start.
    pub(crate) params: Value,
}

pub(crate) struct Plan {
    pub(crate) items: Vec<Item>,
    pub(crate) go_home: bool,
    /// `plan_target_af`: focus on each target before its stack.
    pub(crate) target_af: bool,
    /// A mosaic run (the base name of its tile folders): the picture is composed when the plan ends.
    pub(crate) mosaic: Option<String>,
}

/// A plan the front can run, or 207.
pub(crate) fn parse(params: &Value) -> Result<Plan, i64> {
    let list = params["list"].as_array().filter(|l| !l.is_empty()).ok_or(207)?;
    let items = list
        .iter()
        .map(|i| {
            let ra_dec = i["target_ra_dec"].as_array().and_then(|t| Some((t.first()?.as_f64()?, t.get(1)?.as_f64()?))).ok_or(207)?;
            let exposure_ms = i["camera"]["exp_ms"]["stack_l"].as_u64().filter(|e| (1..=600_000).contains(e)).ok_or(207)?;
            let duration_min = i["duration_min"].as_i64().filter(|d| *d >= 1).ok_or(207)?;
            let name = i["target_name"].as_str().unwrap_or("Unknown").to_owned();
            let lp = i["lp_filter"] == true;
            Ok(Item {
                params: json!({"target_ra_dec": [ra_dec.0, ra_dec.1], "target_name": name, "lp_filter": lp, "mode": "star"}),
                name,
                start_min: i["start_min"].as_i64().ok_or(207)?,
                duration_min,
                exposure_ms,
                lp,
                skip: i["skip"] == true,
                stack_cap: i["stack_total_sec"].as_u64().filter(|s| *s > 0).map(Duration::from_secs),
                tele: i["camera_mode"].as_str().is_none_or(|m| m == "tele"),
            })
        })
        .collect::<Result<_, i64>>()?;
    Ok(Plan { items, go_home: params["viewplan_gohome"] == true, target_af: params["plan_target_af"] == true, mosaic: params["freestar_mosaic"].as_str().map(str::to_owned) })
}

/// Where an item's clock window is, in seconds.
#[derive(Debug, PartialEq)]
pub(crate) enum Window {
    Passed,
    /// Seconds until it opens.
    Waiting(u64),
    /// Seconds left in it.
    Open(u64),
}

/// `now` is seconds since local midnight of the day the plan started, so it passes 86400 after midnight. The app counts an after-midnight
/// start on from 1440 minutes, as the same clock does. (An after-midnight item written as a small minute count has passed, as stock sees it.)
pub(crate) fn window(item: &Item, now: u64) -> Window {
    let start = item.start_min.max(0) as u64 * 60;
    let end = start + item.duration_min as u64 * 60;
    if now >= start && now < end {
        Window::Open(end - now)
    } else if now < start {
        Window::Waiting(start - now)
    } else {
        Window::Passed
    }
}

/// A stack's own end comes this long after the plan's, so a plan that is alive always stops it first.
const DEADLINE_MARGIN: u64 = 60;

/// When (unix seconds) a stack with `left` seconds of window ends itself if nothing stops it: the window's end or dawn, and a margin.
pub(crate) fn stack_deadline(unix: f64, left: u64, site: Option<(f64, f64)>) -> f64 {
    let dawn = site.and_then(|(lat, lon)| (0..left).step_by(60).find(|&t| crate::sun::altitude(unix + t as f64, lat, lon) > NIGHT_ALTITUDE));
    unix + (dawn.unwrap_or(left) + DEADLINE_MARGIN) as f64
}

/// The Sun must be this far below the horizon at the site before a plan stacks.
const NIGHT_ALTITUDE: f64 = -6.0;
/// A plan being replaced is given this long to end (a slew, a solve or a park under way) before the new one gives up.
/// The opening steps of a stack (a dark, a focus) take minutes.
const STACK_START_LIMIT: Duration = Duration::from_secs(600);
/// Where the guider keeps the site, which a plan reads for the daylight check.
const GUIDER_FILE: &str = "/home/pi/freestar/guider.json";
const REPLACE_LIMIT: Duration = Duration::from_secs(150);

/// What the runner reaches. The clock gives (seconds into the local day, unix seconds), the site (latitude, longitude east) is read
/// when it is needed and never kept, and `start_stack` returns once the stack of an item is taking frames (false: it did not).
/// Starts an item's stack, which ends itself at the unix time given.
type StartStack = Arc<dyn Fn(&Item, f64) -> bool + Send + Sync>;

/// Joins the tiles of a mosaic run: its base name, and the unix time the run began.
pub(crate) type Compose = Arc<dyn Fn(&str, f64) + Send + Sync>;

pub(crate) struct Env {
    pub(crate) view: PathBuf,
    pub(crate) stack: PathBuf,
    pub(crate) mount: Mount,
    pub(crate) clock: Arc<dyn Fn() -> (u64, f64) + Send + Sync>,
    pub(crate) site: Arc<dyn Fn() -> Option<(f64, f64)> + Send + Sync>,
    pub(crate) start_stack: StartStack,
    /// After an item's stack is stopped: the wheel goes back to open (an LP item left it at the filter).
    pub(crate) end_stack: Arc<dyn Fn() + Send + Sync>,
    /// The plan asked for an auto-focus on each target (`plan_target_af`): run once the arm is on the target and it is dark, before the stack.
    pub(crate) focus: Arc<dyn Fn(&Item) + Send + Sync>,
    /// A mosaic plan has ended: join its tiles (the base name) saved since it began (unix seconds) into one picture.
    pub(crate) compose: Compose,
    pub(crate) pause: Duration,
}

struct Runner {
    env: Env,
    plan: Plan,
    hub: Arc<Hub>,
    cancels: u64,
    began: Instant,
}

/// What a plan's own events carry, in the shapes recorded from stock.
fn target(state: &str, lapse: u64, error: Option<(i64, &str)>) -> Value {
    freestar_events::goto::target(state, lapse, error)
}

impl Runner {
    fn send(&self, event: Value) {
        if let Some(line) = event_line(&event) {
            self.hub.broadcast(&line);
        }
    }

    fn canceled(&self) -> bool {
        self.hub.plan_cancels.load(Ordering::SeqCst) != self.cancels
    }

    /// The Sun is below the horizon enough at the site. A site that cannot be read is not known to be dark.
    fn dark(&self) -> bool {
        let (_, unix) = (self.env.clock)();
        (self.env.site)().is_some_and(|(lat, lon)| crate::sun::altitude(unix, lat, lon) <= NIGHT_ALTITUDE)
    }

    /// The stack of an item: its window, or what is left of its own stacking time.
    fn start_stack(&self, item: &Item, stacked: Duration) -> bool {
        let (now, unix) = (self.env.clock)();
        let mut left = match window(item, now) {
            Window::Open(left) => left,
            _ => 0,
        };
        if let Some(cap) = item.stack_cap {
            left = left.min(cap.saturating_sub(stacked).as_secs());
        }
        (self.env.start_stack)(item, stack_deadline(unix, left, (self.env.site)()))
    }

    fn plan_event(&self, state: &str) {
        self.send(freestar_events::goto::view_plan(state, self.began.elapsed().as_millis() as u64));
    }

    /// The plan ends because it was told to: what is running is stopped, the arm is left where it is.
    fn cancel(&self, target_open: Option<Instant>, stacking: bool) {
        if stacking {
            let _ = call(&self.env.stack, "iscope_stop_stack", &json!({}), CALL_TIMEOUT);
            (self.env.end_stack)();
        }
        if let Some(began) = target_open {
            self.send(target("cancel", began.elapsed().as_millis() as u64, None));
        }
        self.plan_event("cancel");
    }

    fn run(&self) {
        self.plan_event("working");
        'items: for item in self.plan.items.iter().filter(|i| !i.skip) {
            if self.canceled() {
                return self.cancel(None, false);
            }
            let began = Instant::now();
            let fail = |code: i64, error: &str| {
                self.send(target("fail", began.elapsed().as_millis() as u64, Some((code, error))));
            };
            if !item.tele {
                self.send(target("working", 0, None));
                fail(207, "fail to operate");
                continue;
            }
            loop {
                match window(item, (self.env.clock)().0) {
                    Window::Open(_) => break,
                    Window::Passed => {
                        self.send(target("working", 0, None));
                        fail(513, "target time out");
                        break;
                    }
                    Window::Waiting(_) if self.canceled() => return self.cancel(None, false),
                    Window::Waiting(_) => std::thread::sleep(self.env.pause),
                }
            }
            if !matches!(window(item, (self.env.clock)().0), Window::Open(_)) {
                continue;
            }
            self.send(target("working", 0, None));
            // the item is now the target the app is told of, at its stack and when it asks to match one
            self.hub.set_target(Some(&item.name), &item.params["target_ra_dec"]);
            let (hub, cancels) = (self.hub.clone(), self.cancels);
            let outside = Box::new(move || hub.plan_cancels.load(Ordering::SeqCst) != cancels);
            match goto::go(&item.params, &self.env.view, &self.env.stack, self.env.mount, &self.hub, outside) {
                Outcome::Centered => {}
                Outcome::Failed(code) => {
                    fail(code, "fail to operate");
                    continue;
                }
                Outcome::Canceled => return self.cancel(Some(began), false),
            }
            // never image in daylight
            if !self.dark() {
                fail(207, "fail to operate");
                continue;
            }
            if self.plan.target_af {
                (self.env.focus)(item);
                if self.canceled() {
                    return self.cancel(Some(began), false);
                }
            }
            if !self.start_stack(item, Duration::ZERO) {
                if self.canceled() {
                    return self.cancel(Some(began), true);
                }
                fail(207, "fail to operate");
                continue;
            }
            // the window may run into dawn: what was stacked is kept, and the item ends there
            let stacking_since = Instant::now();
            let mut restarted = false;
            loop {
                let mut looks = 0u32;
                let mut ended = false;
                while matches!(window(item, (self.env.clock)().0), Window::Open(_)) && self.dark() && item.stack_cap.is_none_or(|cap| stacking_since.elapsed() < cap) {
                    if self.canceled() {
                        return self.cancel(Some(began), true);
                    }
                    std::thread::sleep(self.env.pause);
                    // every ten pauses: has the stack failed (the camera died)? An answer that does not come is not a failure (review R17)
                    looks += 1;
                    if looks.is_multiple_of(10) && call(&self.env.stack, "get_stack_state", &json!({}), CALL_TIMEOUT).is_ok_and(|s| s["result"]["state"] == "fail") {
                        ended = true;
                        break;
                    }
                }
                let _ = call(&self.env.stack, "iscope_stop_stack", &json!({}), CALL_TIMEOUT);
                (self.env.end_stack)();
                if !ended {
                    break;
                }
                // the camera died: the stack that was running is saved (review R02) and the item starts again once; a second failure ends it
                if restarted || !self.start_stack(item, stacking_since.elapsed()) {
                    if self.canceled() {
                        return self.cancel(Some(began), true);
                    }
                    fail(207, "fail to operate");
                    continue 'items;
                }
                restarted = true;
            }
            self.send(target("complete", began.elapsed().as_millis() as u64, None));
        }
        if self.canceled() {
            return self.cancel(None, false);
        }
        self.plan_event("complete");
        // told to stop in the moment since the check above: the arm stays where it is
        if self.plan.go_home && !self.canceled() {
            self.env.mount.park();
            self.hub.set_target(None, &Value::Null);
        }
    }
}

/// The stack of one item, as the app's own start would run it: the live view ends, the filter wheel goes where the item says, and the
/// opening steps run before the frames. Returns once frames are being stacked; false if they never were or the plan was told to stop.
fn stack_item(item: &Item, until: f64, view: &Path, stack: &Path, stock: SocketAddr, hub: &Arc<Hub>) -> bool {
    let cancels = hub.plan_cancels.load(Ordering::SeqCst);
    stock_call(stock, "set_setting", json!({"stack_lenhance": item.lp}));
    let request = json!({"id": 0, "method": "iscope_start_stack", "params": {"restart": true, "exposure_ms": item.exposure_ms, "target_name": item.name, "until": until}});
    let prelude = [(view.to_path_buf(), json!({"id": 0, "method": "iscope_stop_view"}))];
    let started = initialize::begin(&request, stack, &prelude, stock, hub, None)
        .and_then(|lines| serde_json::from_str::<Value>(lines.first()?).ok())
        .is_some_and(|reply| reply["code"] == 0);
    if !started {
        return false;
    }
    wait_for_start(hub, cancels, STACK_START_LIMIT, Duration::from_millis(200), &|| {
        call(stack, "get_stack_state", &json!({}), CALL_TIMEOUT).is_ok_and(|s| s["result"]["stacking"] == true)
    })
}

/// The opening steps (dark, focus) run on a thread of their own and hold `initializing` until the frames begin. If the plan is stopped or
/// they take too long, they are told to give up (the stop counter they watch), so no stack starts later with no plan behind it.
fn wait_for_start(hub: &Hub, cancels: u64, limit: Duration, step: Duration, stacking: &dyn Fn() -> bool) -> bool {
    let end = Instant::now() + limit;
    while hub.initializing.load(Ordering::SeqCst) {
        if hub.plan_cancels.load(Ordering::SeqCst) != cancels || Instant::now() >= end {
            hub.view_stopped();
            return false;
        }
        std::thread::sleep(step);
    }
    stacking()
}

/// `date +%z` text (`+0100`, `-0530`) as seconds east of UTC.
fn parse_offset(text: &str) -> Option<i64> {
    let (sign, digits) = text.split_at_checked(1).filter(|(s, d)| matches!(*s, "+" | "-") && d.len() == 4)?;
    let secs = digits[..2].parse::<i64>().ok()? * 3600 + digits[2..].parse::<i64>().ok()? * 60;
    Some(if sign == "-" { -secs } else { secs })
}

/// Seconds into the local day and unix seconds. The offset from UTC comes from `date`, asked at most once a minute.
fn local_clock() -> (u64, f64) {
    static OFFSET: Mutex<Option<(Instant, i64)>> = Mutex::new(None);
    let unix = crate::goto::unix_now();
    let mut cached = OFFSET.lock().unwrap_or_else(|e| e.into_inner());
    if cached.is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(60)) {
        let text = std::process::Command::new("date").arg("+%z").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned());
        let offset = text.as_deref().and_then(parse_offset);
        // shortcut: UTC when `date` cannot say; a plan then runs on the wrong clock, so the unit's zone must be set
        *cached = Some((Instant::now(), offset.unwrap_or(0)));
    }
    let offset = cached.map_or(0, |c| c.1);
    ((unix as i64 + offset).rem_euclid(86_400) as u64, unix)
}

/// The site, latitude and longitude east, from the guider's file. Read when asked and never kept or logged.
pub(crate) fn guider_site() -> Option<(f64, f64)> {
    let text = std::fs::read_to_string(GUIDER_FILE).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    Some((v["site"]["lat"].as_f64()?, v["site"]["lon"].as_f64()?))
}

/// Asks the stack daemon, which owns the album, to join the tiles of a mosaic run; it answers at once and makes the picture on a thread of its own.
/// A failure is logged, the tiles stay.
fn compose_via(stack: &Path, name: &str, since: f64) {
    match call(stack, "compose_mosaic", &json!({"name": name, "since": since}), CALL_TIMEOUT) {
        Ok(r) if r["code"] == 0 => eprintln!("freestar-front: mosaic compose asked of the stack daemon"),
        Ok(r) => eprintln!("freestar-front: mosaic not composed: code {}", r["code"]),
        Err(e) => eprintln!("freestar-front: mosaic not composed: {e:?}"),
    }
}

/// The runner's reach on the unit.
pub(crate) fn live_env(view: &Path, stack: &Path, mount: Mount, stock: SocketAddr, hub: &Arc<Hub>) -> Env {
    let (v, s, h) = (view.to_path_buf(), stack.to_path_buf(), hub.clone());
    let (v2, s2, h2, s3, h3) = (v.clone(), s.clone(), hub.clone(), s.clone(), hub.clone());
    Env {
        view: view.to_path_buf(),
        stack: stack.to_path_buf(),
        mount,
        // seconds since local midnight of the day the plan started, so a window after midnight is ahead of one before it
        clock: {
            let (start, unix0) = local_clock();
            Arc::new(move || {
                let unix = crate::goto::unix_now();
                (start + (unix - unix0).max(0.0) as u64, unix)
            })
        },
        site: Arc::new(guider_site),
        start_stack: Arc::new(move |item: &Item, until: f64| stack_item(item, until, &v, &s, stock, &h)),
        // the live view holds the camera while the arm settles on the target: it ends first, as it does before a stack
        focus: Arc::new(move |_| {
            let _ = call(&v2, "iscope_stop_view", &json!({}), CALL_TIMEOUT);
            initialize::auto_focus(&s2, stock, &h2)
        }),
        end_stack: Arc::new(move || {
            initialize::wheel(&h3, stock, 1);
        }),
        compose: Arc::new(move |name: &str, since: f64| compose_via(&s3, name, since)),
        pause: Duration::from_millis(500),
    }
}

/// The app's stop of a plan (`stop_func` named `ViewPlan`, or `clear_view_plan`): the runner is told, and ends it with the cancel events.
/// `None` for any other request.
pub(crate) fn stop(request: &Value, hub: &Hub) -> Option<Vec<String>> {
    let ours = request["method"] == "clear_view_plan" || (request["method"] == "stop_func" && request["params"]["name"] == "ViewPlan");
    if !ours {
        return None;
    }
    hub.plan_cancels.fetch_add(1, Ordering::SeqCst);
    Some(vec![reply_parts(request, &Ok(json!({"code": 0, "result": 0}))).0])
}

/// A client's line on its way to stock: what moves the mount, ends the session or stops the view or the stack ends a running plan
/// (the mount's own abort is `goto::interrupted`'s).
pub(crate) fn interrupted(hub: &Hub, line: &str) {
    let stops = ["iscope_stop_view", "iscope_stop_stack"];
    if hub.plan_running.load(Ordering::SeqCst) && goto::methods(line).iter().any(|m| goto::INTERRUPTS.contains(&m.as_str()) || stops.contains(&m.as_str())) {
        hub.plan_cancels.fetch_add(1, Ordering::SeqCst);
    }
}

/// A mosaic plan's claim on the app's stack start (`Hub::mosaic_running` holds the plan's cancel count): cleared when the plan lets go or its thread
/// ends or never starts, but only if it is still this plan's own, so the end of a plan that was replaced does not clear the one that replaced it.
struct Claim {
    hub: Arc<Hub>,
    cancels: u64,
    held: bool,
}

impl Claim {
    fn release(&self) {
        if self.held {
            let _ = self.hub.mosaic_running.compare_exchange(self.cancels, 0, Ordering::SeqCst, Ordering::SeqCst);
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.release();
    }
}

/// `set_view_plan`: answered at once, as stock does, and run on a thread of its own; a plan already running is ended first.
/// `None` for any other request.
pub(crate) fn begin(request: &Value, env: Env, hub: &Arc<Hub>) -> Option<Vec<String>> {
    if request["method"] != "set_view_plan" {
        return None;
    }
    let reply = |v: Value| Some(vec![reply_parts(request, &Ok(v)).0]);
    let plan = match parse(&request["params"]) {
        Ok(p) => p,
        Err(code) => return reply(json!({"code": code, "error": "fail to operate"})),
    };
    // a plan already running is told to end, and this one begins when it has: the app is answered now, not when the old one lets go
    let cancels = hub.plan_cancels.fetch_add(1, Ordering::SeqCst) + 1;
    // a mosaic claims the app's own stack start before the app is answered, so that start cannot slip in ahead of the plan; the claim is
    // this plan's own cancel count, so the end of the plan it replaced does not clear it
    let compose = plan.mosaic.clone().map(|name| (name, env.compose.clone()));
    let claimed = compose.is_some();
    if claimed {
        hub.mosaic_running.store(cancels, Ordering::SeqCst);
    }
    let hub = hub.clone();
    let work_hub = hub.clone();
    let work = move || {
        let hub = work_hub;
        let claim = Claim { hub: hub.clone(), cancels, held: compose.is_some() };
        let end = Instant::now() + REPLACE_LIMIT;
        while hub.plan_running.swap(true, Ordering::SeqCst) {
            // a stop, or a newer plan, took over while this one waited: it never starts
            if hub.plan_cancels.load(Ordering::SeqCst) != cancels || Instant::now() >= end {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if hub.plan_cancels.load(Ordering::SeqCst) != cancels {
            hub.plan_running.store(false, Ordering::SeqCst);
            return;
        }
        let since = (env.clock)().1;
        let runner = Runner { env, plan, hub: hub.clone(), cancels, began: Instant::now() };
        runner.run();
        // the plan lets go of the camera, the mount and the app's stack start before the picture is made, which takes minutes on the unit and
        // must not hold up a plan that replaces this one; the picture is made on a stop as well: what was stacked is kept
        claim.release();
        hub.plan_running.store(false, Ordering::SeqCst);
        if let Some((name, compose)) = &compose {
            compose(name, since);
        }
    };
    if std::thread::Builder::new().name("front-plan".into()).spawn(work).is_err() {
        Claim { hub, cancels, held: claimed }.release();
        return reply(json!({"code": 207, "error": "fail to operate"}));
    }
    reply(json!({"code": 0, "result": 0}))
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
