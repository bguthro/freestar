// SPDX-License-Identifier: GPL-3.0-or-later
//! The 4400 method table. Reply texts are those observed on a stock guider (`docs/validation/guider-reference.md`).
use crate::axis::Drive;
use crate::guiding::Engine;
use crate::mount::{Mount, MountError, parse_dms};
use crate::protocol::{self, Request};
use crate::pulse::{Movement, Pulser};
use crate::server::{ConnInfo, Failure, Handler, Hub, Success};
use freestar_events::guiding as ev;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SLEW_RATES: [&str; 8] = ["1X", "2X", "4X", "8X", "20X", "60X", "MAX/2", "MAX"];
const TRACK_MODES: [&str; 3] = ["Sidereal", "Solar", "Lunar"];

/// Where the mount's `:GT#` answer (0 sidereal, 1 lunar, 2 solar) sits in `TRACK_MODES`, whose order is stock's.
fn track_mode_index(mount: usize) -> usize {
    match mount {
        0 => 0,
        2 => 1,
        _ => 2,
    }
}

pub struct Guider {
    pub mount: Arc<Mount>,
    /// The mount's marketing name, from the model table (`get_connected` reports it as `mount_name`).
    pub mount_name: String,
    slew_index: AtomicUsize,
    state: Mutex<State>,
    /// Where the park watcher's events go (it outlives the request that started it).
    hub: Option<Arc<Hub>>,
    last_location: Location,
    /// What `pi_set_time` acts on and where `set_user_location` saves the site (`guider.json`); without it those are 103.
    host: Option<(Arc<dyn crate::host::Host>, std::path::PathBuf)>,
    /// The site (latitude, longitude east-positive): from `guider.json`, then from `set_user_location`.
    site: Mutex<Option<(f64, f64)>>,
    /// Held from the check for a running goto or park to the start of its watcher, so two clients cannot interleave
    /// `:Sr`/`:Sd` or start two motions.
    motion: Mutex<()>,
    /// The guiding engine; without one the guiding methods are not registered (103).
    engine: Option<Arc<Engine>>,
    /// How often the park watcher reads the status (stock: every 500 ms).
    poll: Duration,
    /// Is the external charger online: a goto says so to the mount (spec R18).
    charger: Box<dyn Fn() -> bool + Send + Sync>,
    /// The movement the watcher is running, so `scope_is_moving` can name it while it runs.
    moving: Arc<Mutex<Option<&'static str>>>,
    /// Set by an abort or `scope_move none` until the mount is seen at rest: it ignores a park sent while it is still stopping.
    stopping: AtomicBool,
    /// See `Config::dec_takeup_arcmin`, here in arcseconds.
    dec_takeup: f64,
    /// Which way the last fine move took declination; `None` once anything else has moved the mount.
    dec_north: Mutex<Option<bool>>,
    /// Counts the clients' stops, so a watcher knows its movement was cut short.
    stops: Arc<AtomicUsize>,
    /// Unix seconds now, for the Sun's position (a goto never goes near it).
    now: Box<dyn Fn() -> f64 + Send + Sync>,
    /// Per-axis velocity (Freestar addition; `axis.rs`).
    pub drive: Arc<Drive>,
    /// The manual move under way, while something watches it for a limit.
    pushing: Arc<Mutex<Option<Push>>>,
    /// Asks for a voice prompt by its number.
    sound: Arc<dyn Fn(u32) + Send + Sync>,
    /// Pulse guiding (`pulse.rs`).
    pulser: Arc<Pulser>,
}

/// A manual move: its joystick angle, when its time is up, and the count of stops when it was asked for.
type Push = (i64, Instant, usize);

/// `+HH:MM` (west-positive) as hours.
fn parse_offset(s: &str) -> Option<f64> {
    let (neg, r) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (h, m) = r.split_once(':')?;
    let v = h.parse::<f64>().ok()? + m.parse::<f64>().ok()? / 60.0;
    Some(if neg { -v } else { v })
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

/// The `:St` and `:Sg` commands last accepted, which a change of mode sends again.
type Location = Arc<Mutex<Option<(String, String)>>>;

/// Switches the mount between equatorial and alt-azimuth, which it takes only at home, and says so as stock does.
fn set_mount_mode(mount: &Mount, location: &Location, events: &Hub, eq: bool) -> Result<(), MountError> {
    mount.send_only(if eq { ":AP#" } else { ":AA#" })?;
    if let Some(loc) = location.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        let _ = mount.ack(&loc.0);
        let _ = mount.ack(&loc.1);
    }
    events.broadcast(&protocol::event_value(&ev::mount_mode(eq)));
    Ok(())
}

/// Stock checks tracking when a goto ends and turns it on if it is off (spec R19). `request` is false after a client's stop, which
/// stands. The event says what the mount then reports.
fn check_tracking(mount: &Mount, events: &Hub, request: bool) {
    let tracking = || mount.status().is_ok_and(|s| !s.contains('n'));
    let mut on = tracking();
    let mut error = None;
    if !on && request {
        let ack = mount.ack(":Te#");
        error = mount.tracking_reason().ok().and_then(Result::err);
        on = matches!(ack, Ok(b'1')) && error.is_none() && tracking();
    }
    events.broadcast(&protocol::event_value(&ev::scope_track(on, false, error)));
}

/// The `ScopeHome`, `ScopeMoveToHorizon` or `ScopeGoto` event of a movement the watcher follows.
fn movement_event(name: &str, state: &str, lapse_ms: u64, close: bool, equ_mode: Option<bool>) -> Value {
    match name {
        "ScopeHome" => ev::scope_home(state, lapse_ms, close, equ_mode),
        "ScopeMoveToHorizon" => ev::scope_move_to_horizon(state, lapse_ms, close),
        _ => ev::scope_goto(state, lapse_ms, close),
    }
}

/// One movement the watcher follows (goto, home).
struct Watch {
    name: &'static str,
    equ_mode: Option<bool>,
    done: fn(&str) -> bool,
    working_close: bool,
    complete_close: bool,
    tracking_on: bool,
    /// Open arm: `Some(moved)` reads the altitude (`:GDd#`) every poll and is done only after it reads 0 or more (stopping the
    /// motion with `:Q#` if `moved`), and then the status shows the mount idle.
    climb: Option<bool>,
}

/// The serial commands for one joystick request: per axis (east/west from the cosine of the angle, north/south from the sine) a
/// rate `:Rvr`/`:Rvd` and a timed move `:MT<dir><dur>`, or a quick stop `:Qe`/`:Qn` when the stick has no part in that axis.
/// Level 0 scales 0.64 per percent (64 at full), level 1 scales 14.4 (1440). Fitted to 85 requests of the stock guider
/// (docs/validation/guider-reference.md); None for a level that was not seen.
fn joystick_commands(percent: f64, angle_deg: f64, level: i64, dur: i64) -> Option<Vec<String>> {
    let (scale, cap) = match level {
        0 => (0.64, 64.0),
        1 => (14.4, 1440.0),
        _ => return None,
    };
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    let mut out = Vec::new();
    for (rate_cmd, stop, plus, minus, part) in [("Rvr", ":Qe#", 'e', 'w', cos), ("Rvd", ":Qn#", 'n', 's', sin)] {
        let rate = (percent * scale * part).clamp(-cap, cap);
        if rate.abs() < 0.005 {
            out.push(stop.to_string());
        } else {
            out.push(format!(":{rate_cmd}{:.2}#", rate.abs()));
            out.push(format!(":MT{}{dur:02}#", if rate > 0.0 { plus } else { minus }));
        }
    }
    Some(out)
}

/// A pose this high (altitude, degrees) is too near the zenith to trust an azimuth worked out from it.
const ZENITH_GUARD_ALT: f64 = 80.0;

/// How far (degrees) the mount's altitude may differ from the solved place's before the solve or the clock is not trusted for an azimuth
/// (the unit was 2.8 degrees out of level one night).
const ALTITUDE_TOLERANCE: f64 = 10.0;

/// A unix time before this (late 2023) is an unset clock.
pub(crate) const MIN_PLAUSIBLE_UNIX: f64 = 1_700_000_000.0;

/// Below this many degrees of azimuth error a sync is left to `:CM#`; at or above it the mount's azimuth zero is set first.
const AZIMUTH_TOLERANCE: f64 = 2.0;

/// The whole-degree azimuth to send with `:SZ` so the mount's azimuth follows the sky, or `None` when it is already within tolerance.
fn azimuth_to_send(true_az: f64, mount_az: f64) -> Option<u16> {
    let delta = (true_az - mount_az + 180.0).rem_euclid(360.0) - 180.0;
    (delta.abs() >= AZIMUTH_TOLERANCE).then(|| true_az.round().rem_euclid(360.0) as u16 % 360)
}

/// `+DD*MM'SS` with the sign, degrees zero-padded to `width` digits (the serial form of :St :Sg :Sd).
fn sexagesimal(v: f64, width: usize) -> String {
    let total = (v.abs() * 3600.0).round() as u64;
    format!("{}{:0w$}*{:02}'{:02}", if v < 0.0 { '-' } else { '+' }, total / 3600, total / 60 % 60, total % 60, w = width)
}

/// Local sidereal time in hours (0 to 24) for a unix time and an east-positive longitude in degrees (the standard GMST
/// formula; the third value of `scope_get_ra_dec` is inferred to be this).
fn lst_hours(unix_secs: i64, lon_east: f64) -> f64 {
    let days_since_j2000 = (unix_secs as f64 - 946_728_000.0) / 86400.0;
    (18.697374558 + 24.06570982441908 * days_since_j2000 + lon_east / 15.0).rem_euclid(24.0)
}

/// `hh:mm:ss` for a right ascension in hours.
fn hms(h: f64) -> String {
    let total = (h * 3600.0).round() as u64 % 86400;
    format!("{:02}:{:02}:{:02}", total / 3600, total / 60 % 60, total % 60)
}

/// What the imager writes into the guider and the guider remembers.
#[derive(Default)]
struct State {
    guest_mode: bool,
    /// Pixel scale (arcsec per pixel) for camera slots 0 and 1, from `speed_move_ratio`.
    pix_scale: [Option<f64>; 2],
    /// The speed-move ratio: -1 unless `sel_wide_cam`, then tele scale over wide scale (INFERRED).
    ratio: f64,
}

const SETTINGS: &str = "{\"focallength\":0,\"cali_dur\":2000,\"max_dec_dur\":2000,\"max_ra_dur\":2000,\"max_cali_dist\":25,\"subframe\":false,\"lock_pos_sticky\":true,\"auto_load_calibration\":false,\"requires_dec_flip\":false,\"min_star_hfd\":1.000000,\"multi_star_mode\":true,\"use_dark\":false,\"snap_mode\":false}";

/// An object's params (the only shape the imager sends for these), or 107.
fn object(p: &Value) -> Result<&serde_json::Map<String, Value>, Failure> {
    p.as_object().ok_or((107, "expected object param".into()))
}

fn number(o: &serde_json::Map<String, Value>, k: &str) -> Result<f64, Failure> {
    o.get(k).and_then(|v| v.as_f64()).ok_or((108, "expected float param".into()))
}

fn f6(v: f64) -> String {
    format!("{:.6}", if v.is_finite() { v } else { 0.0 }) // JSON has no NaN or infinity
}

fn fail(e: MountError) -> Failure {
    e.failure()
}

impl Guider {
    pub fn new(mount: Arc<Mount>, mount_name: &str) -> Guider {
        let drive = Drive::new(mount.clone(), Box::new(unix_now));
        let pulser = Pulser::new(mount.clone());
        Guider { mount, mount_name: mount_name.to_owned(), slew_index: AtomicUsize::new(SLEW_RATES.len() - 1), state: Mutex::new(State { ratio: -1.0, ..State::default() }), hub: None, last_location: Location::default(), host: None, site: Mutex::new(None), motion: Mutex::new(()), engine: None, charger: Box::new(|| false), poll: Duration::from_millis(500), moving: Arc::new(Mutex::new(None)), stopping: AtomicBool::new(false), stops: Arc::default(), dec_takeup: 0.0, dec_north: Mutex::new(None), now: Box::new(unix_now), drive, pulser, pushing: Arc::default(), sound: Arc::new(|_| {}) }
    }

    /// The clock the Sun's position is taken from, fixed (tests).
    pub fn with_time(mut self, unix_secs: f64) -> Guider {
        self.now = Box::new(move || unix_secs);
        self.drive = Drive::new(self.mount.clone(), Box::new(move || unix_secs));
        self
    }

    pub fn with_charger(mut self, online: impl Fn() -> bool + Send + Sync + 'static) -> Guider {
        self.charger = Box::new(online);
        self
    }

    /// Register `pi_set_time`, `set_user_location` and `get_user_location`, saving the site in `config_file`.
    pub fn with_host(mut self, host: Arc<dyn crate::host::Host>, config_file: std::path::PathBuf) -> Guider {
        self.host = Some((host, config_file));
        self
    }

    /// The site read from `guider.json` at start.
    pub fn with_site(self, site: Option<(f64, f64)>) -> Guider {
        *self.site.lock().unwrap_or_else(|e| e.into_inner()) = site;
        self
    }

    /// Replace the axis drive (tests use short keep-alive periods).
    pub fn with_drive(mut self, drive: Arc<Drive>) -> Guider {
        self.drive = drive;
        self
    }

    /// Under `motion`, before another motion starts: `still_idle`, and no pulse either. A pulse asked for while this one waited
    /// for the lock ends here.
    fn idle_under_motion(&self) -> Result<(), Failure> {
        self.still_idle()?;
        if self.pulser.stop() {
            self.stopping.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    /// Under `motion`: no movement is running and no axis rate has started since the first check (review R08).
    fn still_idle(&self) -> Result<(), Failure> {
        if self.moving.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            return Err((203, "equipment is moving".into()));
        }
        if self.drive.active() {
            return Err((207, "axis rates are running; stop them first".into()));
        }
        Ok(())
    }

    /// Another motion is running (goto, park, a timed or fine move, a move by angle, opening the arm): its name, from the movement flag
    /// and the mount's status; the caller holds `motion`.
    fn busy_now(&self) -> Option<String> {
        if let Some(name) = *self.moving.lock().unwrap_or_else(|e| e.into_inner()) {
            return Some(name.into());
        }
        match self.mount.status().map(|s| Self::move_name(&s)) {
            Ok("none") | Err(_) => None,
            Ok(name) => Some(name.into()),
        }
    }

    /// The motions that must not run while axis rates do, except their stop forms.
    fn moves_the_mount(req: &Request) -> bool {
        let p = &req.params;
        match req.method.as_str() {
            "scope_goto" | "scope_park" | "scope_fine_move" | "scope_move_left_by_angle" | "scope_move_to_horizon" => true,
            "scope_move" => {
                let dir = match p {
                    Value::Array(a) => a.first().and_then(|v| v.as_str()),
                    Value::Object(o) => o.get("direction").and_then(|v| v.as_str()),
                    _ => None,
                };
                dir != Some("none")
            }
            "scope_speed_move" => p.get("percent").and_then(|v| v.as_f64()).is_none_or(|v| v.abs() >= 0.01),
            _ => false,
        }
    }

    /// Pulse guiding (a Freestar capability; `pulse.rs`). `None` for any other method.
    fn pulse_method(&self, req: &Request) -> Option<Result<Success, Failure>> {
        Some(match req.method.as_str() {
            "scope_pulse_guide" => self.pulse_guide(&req.params),
            "scope_get_pulse_guiding" => {
                let (ra, dec) = self.pulser.guiding();
                Ok(Success::new(format!("{{\"ra\":{ra},\"dec\":{dec}}}")))
            }
            _ => return None,
        })
    }

    /// `scope_pulse_guide {direction, ms, rate}`: move the pointing as `ms` at `rate` x sidereal would, and return at once.
    fn pulse_guide(&self, params: &Value) -> Result<Success, Failure> {
        let o = object(params)?;
        let ms = o.get("ms").and_then(|v| v.as_u64()).ok_or((104, "expected int param".to_string()))?;
        let rate = number(o, "rate")?;
        let (ra_sign, dec_sign) = match o.get("direction").and_then(|v| v.as_str()) {
            Some("north") => (0.0, 1.0),
            Some("south") => (0.0, -1.0),
            Some("east") => (1.0, 0.0),
            Some("west") => (-1.0, 0.0),
            _ => return Err((209, "invalid value".into())),
        };
        if !(1..=10_000).contains(&ms) || !(0.1..=1.0).contains(&rate) {
            return Err((204, "out of limit".into()));
        }
        if !self.mount.is_connected() {
            return Err((315, "mount is not connected".into()));
        }
        let epoch = self.pulser.epoch();
        let _motion = self.motion.lock().unwrap_or_else(|e| e.into_inner());
        self.still_idle()?;
        let status = self.mount.status().map_err(fail)?;
        // during a pulse the mount reports a move, and "not tracking"
        if !self.pulser.active() {
            if Self::move_name(&status) != "none" {
                return Err((207, format!("mount is busy: {}", Self::move_name(&status))));
            }
            if status.contains('n') {
                return Err((207, "not tracking".into()));
            }
        }
        let (ra, dec) = self.mount.equ_coord().map_err(fail)?;
        let now = (self.now)();
        if now < MIN_PLAUSIBLE_UNIX {
            return Err((207, "the clock is not set, so the Sun cannot be placed".into()));
        }
        if freestar_sun::near_sun(ra, dec, now) {
            return Err((207, "too close to the sun".into()));
        }
        // degrees of RA coordinate and of declination, as ASCOM's guide rates are
        let amount = rate * crate::axis::SIDEREAL_DEG_S * ms as f64 / 1000.0;
        let wedge = status.contains('G');
        // the wedge's east runs `e` at 1 - rate, and a rate of 0 was never measured
        if wedge && ra_sign != 0.0 && rate > 0.9 {
            return Err((204, "out of limit".into()));
        }
        let motors = if wedge {
            [ra_sign * amount, dec_sign * amount]
        } else {
            let (lat, lon) = self.site.lock().unwrap_or_else(|e| e.into_inner()).ok_or((207, "the site is not set".to_string()))?;
            let (alt0, az0) = freestar_sun::horizontal(now, lat, lon, ra, dec);
            let (alt1, az1) = freestar_sun::horizontal(now, lat, lon, ra + ra_sign * amount / 15.0, dec + dec_sign * amount);
            let az = (az1 - az0 + 540.0).rem_euclid(360.0) - 180.0;
            // near the zenith a small step on the sky is a large turn of the base
            if az.abs() / (crate::pulse::ALTAZ_X * crate::axis::SIDEREAL_DEG_S) > 10.0 * ms as f64 / 1000.0 {
                return Err((207, "too close to the zenith".into()));
            }
            [az, alt1 - alt0]
        };
        if !self.pulser.start(Movement { motors, sky: [ra_sign != 0.0, dec_sign != 0.0] }, rate, wedge, epoch).map_err(fail)? {
            return Err((207, "stopped".into()));
        }
        Ok(Success::new("0"))
    }

    /// Anything else that moves the mount, stops it or changes how it moves ends a pulse first.
    fn stop_pulses_for(&self, req: &Request) {
        let other = matches!(req.method.as_str(), "scope_abort_slew" | "scope_move" | "scope_speed_move" | "scope_axis_rate" | "scope_set_track_state" | "scope_set_track_mode" | "scope_set_eq_mode" | "scope_sync");
        let mounts = Self::moves_the_mount(req);
        let turns = matches!(req.method.as_str(), "scope_abort_slew" | "scope_move" | "scope_speed_move" | "scope_axis_rate" | "scope_set_eq_mode" | "scope_pulse_guide");
        if turns || (mounts && req.method != "scope_fine_move") {
            *self.dec_north.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        if (other || mounts) && self.pulser.stop() {
            self.stopping.store(true, Ordering::SeqCst);
        }
    }

    /// The per-axis rate methods (a Freestar capability, not stock guider methods; `axis.rs`). `None` for any other.
    fn axis_method(&self, req: &Request, conn: u64) -> Option<Result<Success, Failure>> {
        let d = &self.drive;
        Some(match req.method.as_str() {
            "scope_get_axis_rates" => Ok(Success::new(d.axis_rates_json())),
            "scope_axis_rate" => (|| {
                let o = object(&req.params)?;
                let axis = o.get("axis").and_then(|v| v.as_i64()).ok_or((104, "expected int param".to_string()))?;
                let rate = number(o, "rate")?;
                if !(0..=1).contains(&axis) {
                    return Err((209, "invalid value".into()));
                }
                if !self.mount.is_connected() {
                    return Err((315, "mount is not connected".into()));
                }
                // a client keeping its rate alive: it refreshes the lease of a rate still in force and can never start one, so a
                // stop by someone else, or by a guard, stays a stop
                if o.get("renew").and_then(|v| v.as_bool()) == Some(true) {
                    return d.renew(conn, axis as usize, rate).map(|_| Success::new("0"));
                }
                if rate == 0.0 {
                    self.stopping.store(true, Ordering::SeqCst); // a park sent while the motor slows would be dropped
                }
                // exclusive with the guider's other motion: a rate does not start while one runs. `motion` is held until the rate counts as
                // running, so a goto cannot begin in the gap while the guard reads the mount (review R08)
                let _motion = if rate != 0.0 && !d.active() {
                    let Ok(guard) = self.motion.try_lock() else { return Err((207, "mount is busy: move".into())) };
                    if let Some(name) = self.busy_now() {
                        return Err((207, format!("mount is busy: {name}")));
                    }
                    Some(guard)
                } else {
                    None
                };
                d.set_rate(conn, axis as usize, rate).map(|_| Success::new("0"))
            })(),
            "scope_get_status" => d.status_json().map(Success::new),
            _ => return None,
        })
    }

    pub fn with_engine(mut self, engine: Arc<Engine>) -> Guider {
        self.engine = Some(engine);
        self
    }

    /// Events from the park watcher go to this hub.
    pub fn with_hub(mut self, hub: Arc<Hub>) -> Guider {
        self.hub = Some(hub);
        self
    }
    /// Say the mount's mode once it answers. The imager asks `scope_get_mode` once, and after a power-up it asks before the
    /// mount does (519): without this it keeps alt-az, and its LED with it.
    pub fn announce_mode(&self) {
        let (Some(hub), Ok(s)) = (&self.hub, self.mount.status()) else { return };
        if s.contains(['G', 'Z']) {
            hub.broadcast(&protocol::event_value(&ev::mount_mode(s.contains('G'))));
        }
    }

    /// Remember a site set at start-up so `scope_set_eq_mode` re-applies it, as for one set by the imager.
    pub fn remember_site(&self, lat: f64, lon_east: f64) {
        let (st, sg) = crate::startup::site_commands(lat, lon_east);
        *self.last_location.lock().unwrap_or_else(|e| e.into_inner()) = Some((st, sg));
    }

    /// Before a sync: when the solved place says the mount's azimuth zero is wrong (it is arbitrary after a boot, and `:CM#` never fixes it), send
    /// `:SZ` with the true azimuth. Alt-az mode only, needs the site, skips within `ZENITH_GUARD_ALT` degrees of the zenith where azimuth is
    /// ill-conditioned. Best effort: any read or refusal leaves the sync to carry on (design 2026-12-21-guider-azimuth-from-sync).
    fn set_azimuth_from(&self, m: &Mount, ra: f64, dec: f64) {
        let Some((lat, lon)) = *self.site.lock().unwrap_or_else(|e| e.into_inner()) else { return };
        let now = (self.now)();
        // a clock that was never set (unix_now answers 0 on error) would give a wrong azimuth
        if now < MIN_PLAUSIBLE_UNIX || self.moving.lock().unwrap_or_else(|e| e.into_inner()).is_some() || self.motion.try_lock().is_err() {
            return;
        }
        let (alt, true_az) = freestar_sun::horizontal(now, lat, lon, ra, dec);
        // below the horizon the sync is refused (270) and nothing should have changed; near the zenith an azimuth is ill-conditioned
        if alt <= 0.0 || alt >= ZENITH_GUARD_ALT {
            return;
        }
        match m.status() {
            // alt-az only, and not mid-slew (a joystick or a move by another client): the azimuth in flight is not the sky's
            Ok(s) if s.contains('Z') && !s.contains('G') && Self::move_name(&s) == "none" => {}
            _ => return,
        }
        // the altitude zero does not depend on the azimuth zero: a mount altitude far from the solved place's means a wrong clock or solve
        match m.exchange(":GA#", 1).ok().and_then(|r| r.first().and_then(|s| parse_dms(s))) {
            Some(mount_alt) if (mount_alt - alt).abs() <= ALTITUDE_TOLERANCE => {}
            _ => return,
        }
        let Some(mount_az) = m.exchange(":GZ#", 1).ok().and_then(|r| r.first().and_then(|s| parse_dms(s))) else { return };
        let Some(send) = azimuth_to_send(true_az, mount_az) else { return };
        match m.ack(&format!(":SZ{send:03}#")) {
            Ok(b'1') => {
                // the size of the correction only, never a coordinate
                let off = ((true_az - mount_az + 180.0).rem_euclid(360.0) - 180.0).abs().round();
                eprintln!("freestar-guider: azimuth set at a sync, the mount was {off} degrees off");
            }
            other => crate::warn_once("sz-refused", &format!("the mount refused the azimuth at a sync ({other:?}); the sync goes on")),
        }
    }

    /// Where the voice prompts are asked for; without it there are none.
    pub fn with_sound(mut self, sound: impl Fn(u32) + Send + Sync + 'static) -> Guider {
        self.sound = Arc::new(sound);
        self
    }

    pub fn with_dec_takeup(mut self, arcmin: f64) -> Guider {
        self.dec_takeup = arcmin * 60.0;
        self
    }

    /// Before a fine move that takes declination `north` or south: after one the other way, run the gears' play out first. `false` when
    /// a stop came meanwhile.
    fn take_up_declination(&self, north: bool) -> Result<bool, MountError> {
        let reversed = self.dec_north.lock().unwrap_or_else(|e| e.into_inner()).replace(north) == Some(!north);
        if !reversed || self.dec_takeup <= 0.0 {
            return Ok(true);
        }
        // one timed move of whole seconds (at most 10), at 6x sidereal or, for a large take-up, what 10 s needs
        let arcsec_per_x = crate::axis::SIDEREAL_DEG_S * 3600.0;
        let seconds = (self.dec_takeup / (6.0 * arcsec_per_x)).ceil().clamp(1.0, 10.0);
        let rate = format!(":Rvd{:.2}#", self.dec_takeup / (seconds * arcsec_per_x));
        let go = format!(":MT{}{:02}#", if north { 'n' } else { 's' }, seconds as u64);
        eprintln!("freestar-guider: fine move takes up declination {rate} {go}");
        let stops = self.stops.load(Ordering::SeqCst);
        self.mount.send_only(&rate)?;
        self.mount.send_only(&go)?;
        let t0 = Instant::now();
        while self.stops.load(Ordering::SeqCst) == stops && t0.elapsed() < Duration::from_secs(seconds as u64 + 5) {
            std::thread::sleep(self.poll);
            if t0.elapsed() >= Duration::from_secs(seconds as u64) && self.mount.status().is_ok_and(|s| s.contains('N')) {
                break;
            }
        }
        std::thread::sleep(crate::pulse::SETTLE); // a rate sent right after a move is lost
        Ok(self.stops.load(Ordering::SeqCst) == stops)
    }

    pub fn with_poll(mut self, poll: Duration) -> Guider {
        self.poll = poll;
        self
    }

    /// `ScopeTrack` as the stock guider sends it after a coordinate read when the tracking reason is an error.
    fn emit_track_event(&self, hub: &Hub) {
        if self.mount.status().is_err() {
            return;
        }
        if let Ok(Err((code, text))) = self.mount.tracking_reason() {
            hub.broadcast(&protocol::event_value(&ev::scope_track(false, false, Some((code, text)))));
        }
    }

    /// Start the movement watcher: poll the status until `done`, then report the terminal event (stock: every 500 ms).
    fn watch(&self, w: Watch) {
        *self.moving.lock().unwrap_or_else(|e| e.into_inner()) = Some(w.name);
        let events = self.hub.clone().unwrap_or_else(|| Arc::new(Hub::default()));
        events.broadcast(&protocol::event_value(&movement_event(w.name, "working", 0, w.working_close, None)));
        let (mount, moving, poll, location) = (self.mount.clone(), self.moving.clone(), self.poll, self.last_location.clone());
        let (stops, stops_before) = (self.stops.clone(), self.stops.load(Ordering::SeqCst));
        let spawned = std::thread::Builder::new().spawn(move || {
            let t0 = Instant::now();
            let mut state = "fail";
            let mut level = w.climb.is_none();
            // what the mount last said, flags and the state code only, never the digits (D80)
            let mut last = String::new();
            // after a client's abort the watcher still reports how the movement ended, but it sent `:Q#` and cleared the flag already, and a new
            // movement may own both now (review R10)
            let stopped = || stops.load(Ordering::SeqCst) != stops_before;
            while t0.elapsed() < Duration::from_secs(120) {
                std::thread::sleep(poll);
                if let (Some(moved), false) = (w.climb, level) {
                    let alt = mount.exchange(":GDd#", 1).ok().and_then(|r| r.first().and_then(|r| r.trim_end_matches('#').trim().parse::<f64>().ok()));
                    if alt.is_some_and(|a| a >= 0.0) {
                        if moved && !stopped() {
                            let _ = mount.send_only(":Q#");
                        }
                        level = true;
                    }
                }
                if let Ok(s) = mount.status() {
                    last = s.chars().filter(char::is_ascii_alphabetic).chain(s.trim_end_matches('#').chars().last()).collect();
                    if level && (w.done)(&s) {
                        eprintln!("freestar-guider: {} done after {} ms, status {last}", w.name, t0.elapsed().as_millis());
                        state = "complete";
                        break;
                    }
                }
            }
            if state == "complete" {
                if w.name == "ScopeHome" {
                    let _ = mount.exchange(":GDd#", 1);
                    let _ = mount.exchange(":GDd#", 1);
                    // the app switches modes by parking with the one it wants
                    let other = |eq: bool| mount.status().is_ok_and(|s| s.contains(if eq { 'Z' } else { 'G' }));
                    if let Some(eq) = w.equ_mode.filter(|&eq| other(eq)) {
                        let _ = set_mount_mode(&mount, &location, &events, eq);
                    }
                }
            } else if !stopped() {
                eprintln!("freestar-guider: {} not done after {} ms, status {last}", w.name, t0.elapsed().as_millis());
                let _ = mount.send_only(":Q#");
            }
            // the arm was opened at the top rate (`:R9#`), which the mount keeps: leave both axes slow, so a timed move whose own
            // rate command is lost goes nowhere much (D92). Sent once idle: a rate sent during a move is ignored.
            if w.climb == Some(true) && !stopped() {
                let _ = mount.send_only(":Rvr1.00#");
                let _ = mount.send_only(":Rvd1.00#");
            }
            if state == "complete" && w.tracking_on {
                check_tracking(&mount, &events, !stopped());
            }
            // cleared only now: a new movement must not start while this one still talks to the mount (unless an abort already did)
            if !stopped() {
                *moving.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
            let ms = t0.elapsed().as_millis() as u64;
            events.broadcast(&protocol::event_value(&movement_event(w.name, state, ms, w.complete_close, w.equ_mode)));
        });
        if spawned.is_err() {
            *self.moving.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    /// move_left_by_angle as the stock guider runs it (observed, firmware 10.03): read the start angle with `:GDr#`, then
    /// repeat `:Rvr1440.00#` `:MTe02#` (a 2 s timed move at full speed) and `:GDr#` every poll until the angle moved reaches
    /// the request, then `:Q#`. `MoveByAngle` events: start, moving (value, each time it has grown by a degree), complete.
    fn move_by_angle(&self, degree: i64) {
        *self.moving.lock().unwrap_or_else(|e| e.into_inner()) = Some("MoveByAngle");
        let events = self.hub.clone().unwrap_or_else(|| Arc::new(Hub::default()));
        let (mount, moving, poll) = (self.mount.clone(), self.moving.clone(), self.poll);
        let (stops, stops_before) = (self.stops.clone(), self.stops.load(Ordering::SeqCst));
        let spawned = std::thread::Builder::new().spawn(move || {
            let angle = || mount.exchange(":GDr#", 1).ok().and_then(|r| r.first().and_then(|s| s.trim_end_matches('#').parse::<f64>().ok()));
            events.broadcast(&protocol::event_value(&ev::move_by_angle("start", None)));
            let (t0, start) = (Instant::now(), angle());
            let (target, west) = (degree.abs() as f64, degree < 0);
            let timed = if west { ":MTw02#" } else { ":MTe02#" }; // observed: the sign only picks the timed-move direction
            let (mut reported, mut state) = (0.0_f64, "fail");
            let (mut unread, canceled) = (0, || stops.load(Ordering::SeqCst) != stops_before);
            while let Some(start) = start.filter(|_| t0.elapsed() < Duration::from_secs(120)) {
                // a client's abort ends the move (review R01); checked again between the two writes
                if canceled() || mount.send_only(":Rvr1440.00#").is_err() || canceled() || mount.send_only(timed).is_err() {
                    break;
                }
                // the angle moved, whichever way the axis reads: the shortest signed difference, taken as a magnitude
                let read = angle();
                unread = if read.is_some() { 0 } else { unread + 1 };
                if unread >= 3 {
                    break; // an axis that cannot be read is not driven blind
                }
                let moved = read.map_or(0.0, |a| ((a - start + 180.0).rem_euclid(360.0) - 180.0).abs());
                let done = moved >= target;
                if done || moved - reported >= 1.0 {
                    reported = moved;
                    events.broadcast(&protocol::event_value(&ev::move_by_angle("moving", Some(moved))));
                }
                if done {
                    state = "complete";
                    break;
                }
                std::thread::sleep(poll);
            }
            if !canceled() {
                let _ = mount.send_only(":Q#");
                *moving.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
            events.broadcast(&protocol::event_value(&ev::move_by_angle(state, None)));
        });
        if spawned.is_err() {
            *self.moving.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    /// Watches a manual move for as long as it lasts: at a limit in the direction pushed, an `Alert` and the voice prompt, and again
    /// every six looks (3 s) while it stays there (spec `goto-and-manual-motion.md` R26a). One watcher serves a held joystick.
    fn watch_limits(&self, angle: i64, seconds: i64) {
        let push = (angle, Instant::now() + Duration::from_secs(seconds as u64), self.stops.load(Ordering::SeqCst));
        if self.pushing.lock().unwrap_or_else(|e| e.into_inner()).replace(push).is_some() {
            return;
        }
        let events = self.hub.clone().unwrap_or_else(|| Arc::new(Hub::default()));
        let (mount, pushing, stops, sound, poll) = (self.mount.clone(), self.pushing.clone(), self.stops.clone(), self.sound.clone(), self.poll);
        let spawned = std::thread::Builder::new().spawn(move || {
            let mut pause = poll;
            loop {
                std::thread::sleep(pause);
                pause = poll;
                let angle = {
                    let mut now = pushing.lock().unwrap_or_else(|e| e.into_inner());
                    match *now {
                        Some((angle, until, at)) if Instant::now() < until && stops.load(Ordering::SeqCst) == at => angle,
                        _ => {
                            *now = None;
                            return;
                        }
                    }
                };
                let Some((code, prompt)) = mount.status().ok().and_then(|s| crate::limits::limit_at(&s, angle)) else { continue };
                events.broadcast(&protocol::event_value(&ev::move_limit(code)));
                sound(prompt);
                pause = poll * 6;
            }
        });
        if spawned.is_err() {
            *self.pushing.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    fn move_name(status: &str) -> &'static str {
        match status.chars().last() {
            Some('2') => "ScopeGoto",
            Some('3') | Some('5') => "move",
            Some('4') => "ScopeHome",
            Some('6') => "clear_backlash",
            _ => "none",
        }
    }
}

impl Handler for Guider {
    fn call_conn(&self, req: &Request, hub: &Hub, conn: &ConnInfo) -> Result<Success, Failure> {
        self.stop_pulses_for(req);
        if let Some(r) = self.axis_method(req, conn.id) {
            return r;
        }
        self.call(req, hub)
    }

    /// A connection that held axis rates closed: stop the mount (the deadman an Alpaca client cannot give).
    fn closed(&self, conn: &ConnInfo) {
        self.drive.released(conn.id);
    }

    fn call(&self, req: &Request, hub: &Hub) -> Result<Success, Failure> {
        self.stop_pulses_for(req);
        if let Some(r) = self.pulse_method(req) {
            return r;
        }
        if let Some(r) = self.axis_method(req, 0) {
            return r;
        }
        // exclusive with axis rates: no goto, park or move while one runs (stop forms and aborts still pass)
        if self.drive.active() && Self::moves_the_mount(req) {
            return Err((207, "axis rates are running; stop them first".into()));
        }
        let m = &self.mount;
        match req.method.as_str() {
            "scope_get_equ_coord" => {
                let (ra, dec) = m.equ_coord().map_err(fail)?;
                self.emit_track_event(hub);
                Ok(Success::new(format!("{{\"ra\":{},\"dec\":{}}}", f6(ra), f6(dec))))
            }
            "scope_get_state" => {
                let (alt, az) = m.horiz_coord().map_err(fail)?;
                let (ra, dec) = m.equ_coord().map_err(fail)?;
                Ok(Success::new(format!("{{\"alt\":{},\"az\":{},\"ra\":{},\"dec\":{}}}", f6(alt), f6(az), f6(ra), f6(dec))))
            }
            "get_flip_calibration" => Ok(Success::new("false")), // a cached flag; no meridian-flip calibration is stored here
            "scope_get_ra_dec" => {
                // the position, then the local sidereal time (INFERRED third value, from the mount's longitude and the clock)
                let (ra, dec) = m.equ_coord().map_err(fail)?;
                self.emit_track_event(hub);
                let lon_west = parse_dms(m.exchange(":Gg#", 1).map_err(fail)?.first().map(|s| s.as_str()).unwrap_or("")).ok_or((207, "fail to operate".to_string()))?;
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
                Ok(Success::new(format!("[{},{},{}]", f6(ra), f6(dec), f6(lst_hours(now, -lon_west)))))
            }
            "scope_get_axle_coord" => {
                // :GDd# then :GDr# (spec; the axes' units and frame are unresolved)
                let num = |c: &str| -> Result<f64, Failure> {
                    m.exchange(c, 1).map_err(fail)?.first().and_then(|t| t.trim().parse::<f64>().ok()).ok_or((207, "fail to operate".to_string()))
                };
                let (d, r) = (num(":GDd#")?, num(":GDr#")?);
                Ok(Success::new(format!("[{},{}]", f6(d), f6(r))))
            }
            "scope_get_horiz_coord" => {
                let (alt, az) = m.horiz_coord().map_err(fail)?;
                Ok(Success::new(format!("[{},{}]", f6(alt), f6(az))))
            }
            "scope_is_moving" => {
                if let Some(name) = *self.moving.lock().unwrap_or_else(|e| e.into_inner()) {
                    return Ok(Success::new(format!("\"{name}\"")));
                }
                let s = m.status().map_err(fail)?;
                Ok(Success::new(format!("\"{}\"", Self::move_name(&s))))
            }
            "scope_get_mode" => {
                let s = m.status().map_err(fail)?;
                let mode = if s.contains('G') {
                    "eq"
                } else if s.contains('Z') {
                    "alt_az"
                } else {
                    "none"
                };
                Ok(Success::new(format!("\"{mode}\"")))
            }
            "scope_get_track_state" => {
                let tracking = !m.status().map_err(fail)?.contains('n');
                let mut ok = Success::new(if tracking { "true" } else { "false" });
                if !tracking {
                    if let Ok(Err((code, text))) = m.tracking_reason() {
                        ok = ok.with("track_error", format!("\"{text}\"")).with("track_code", code.to_string());
                    }
                }
                Ok(ok)
            }
            "scope_get_pierside" => {
                let side = match m.pier_side().map_err(fail)? {
                    Some(false) => "east",
                    Some(true) => "west",
                    None => "unknown",
                };
                Ok(Success::new(format!("\"{side}\"")))
            }
            "scope_get_track_mode" => {
                let i = track_mode_index(m.tracking_mode_index().map_err(fail)?);
                let list: Vec<String> = TRACK_MODES.iter().map(|n| format!("\"{n}\"")).collect();
                Ok(Success::new(format!("{{\"name\":\"{}\",\"list\":[{}],\"index\":{}}}", TRACK_MODES[i], list.join(","), i)))
            }
            "scope_get_slew_rate" => {
                let list: Vec<String> = SLEW_RATES.iter().map(|n| format!("\"{n}\"")).collect();
                Ok(Success::new(format!("{{\"list\":[{}],\"index\":{}}}", list.join(","), self.slew_index.load(Ordering::Relaxed))))
            }
            "scope_abort_slew" => {
                if !m.is_connected() {
                    return Err((315, "mount is not connected".into()));
                }
                self.stops.fetch_add(1, Ordering::SeqCst);
                self.stopping.store(true, Ordering::SeqCst);
                self.drive.forget(); // first, so no re-send of a rate can follow the stop; `:Q#` also ends the open firmware's velocity mode
                let _ = m.send_only(":Q#"); // spec: the driver result is ignored; the reply is 0 even when the write fails
                *self.moving.lock().unwrap_or_else(|e| e.into_inner()) = None;
                Ok(Success::new("0"))
            }
            "scope_speed_move" => {
                let o = object(&req.params)?;
                let percent = number(o, "percent")?;
                let level = o.get("level").and_then(|v| v.as_i64()).ok_or((104, "expected int param".to_string()))?;
                let angle = o.get("angle").and_then(|v| v.as_i64()).ok_or((104, "expected int param".to_string()))?;
                let dur = o.get("dur_sec").and_then(|v| v.as_i64()).ok_or((104, "expected int param".to_string()))?;
                if percent.abs() < 0.01 {
                    // stop: observed as :Qe# :Qn# :Qe# :Qn#, answered after about 70 ms
                    self.stops.fetch_add(1, Ordering::SeqCst);
                    self.drive.forget();
                    for c in [":Qe#", ":Qn#", ":Qe#", ":Qn#"] {
                        m.send_only(c).map_err(fail)?;
                    }
                    *self.moving.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    return Ok(Success::new("0"));
                }
                // Each axis is its own rate and timed move, or a stop when the stick has no part in it (observed for angles and
                // both levels seen, 2026-12-14); a level, a negative percent or a duration nobody has seen is refused, not guessed.
                if percent < 0.0 || !(1..=99).contains(&dur) {
                    return Err((210, "not supported".into()));
                }
                let cmds = joystick_commands(percent, angle as f64, level, dur).ok_or((210, "not supported".to_string()))?;
                for c in cmds {
                    m.send_only(&c).map_err(fail)?;
                }
                let _ = m.status();
                self.watch_limits(angle, dur);
                Ok(Success::new("0"))
            }
            "scope_move" => {
                let (dir, dur) = match &req.params {
                    Value::Array(a) => (a.first().cloned(), a.get(1).cloned()),
                    Value::Object(o) => (o.get("direction").cloned(), o.get("duration_sec").cloned()),
                    _ => (None, None),
                };
                let dir = dir.as_ref().and_then(|d| d.as_str()).ok_or((105, "expected string param".to_string()))?;
                let letter = match dir {
                    "north" => 'n',
                    "south" => 's',
                    "east" => 'e',
                    "west" => 'w',
                    "none" => {
                        self.stops.fetch_add(1, Ordering::SeqCst);
                        self.stopping.store(true, Ordering::SeqCst);
                        self.drive.forget();
                        m.send_only(":Q#").map_err(fail)?;
                        *self.moving.lock().unwrap_or_else(|e| e.into_inner()) = None;
                        return Ok(Success::new("0"));
                    }
                    _ => return Err((209, "invalid value".into())),
                };
                let dur = match dur {
                    None | Some(Value::Null) => 1,
                    Some(d) => d.as_i64().filter(|n| (1..=9).contains(n)).ok_or((204, "out of limit".to_string()))?,
                };
                m.send_only(&format!(":R{}#", self.slew_index.load(Ordering::Relaxed) + 2)).map_err(fail)?;
                m.send_only(&format!(":MT{letter}{dur:02}#")).map_err(fail)?;
                Ok(Success::new("0"))
            }
            "scope_set_track_state" => {
                let on = match &req.params {
                    Value::Array(a) => a.first().and_then(|v| v.as_bool()),
                    Value::Bool(b) => Some(*b),
                    // the app's own form
                    Value::Object(o) => o.get("tracking").and_then(|v| v.as_bool()),
                    _ => None,
                }
                .ok_or((106, "expected bool param".to_string()))?;
                let ack = m.ack(if on { ":Te#" } else { ":Td#" }).map_err(fail)?;
                let mut reason = Ok(());
                if on {
                    // observed order after :Te#: :GAT#, :GU#, :GAT#
                    let first = m.tracking_reason().map_err(fail)?;
                    let _ = m.status();
                    let second = m.tracking_reason().map_err(fail)?;
                    reason = second.and(first);
                }
                let tracking = on && ack == b'1' && reason.is_ok();
                let (code, text) = match &reason {
                    Err((c, t)) => (*c, Some(*t)),
                    Ok(()) => (0, None),
                };
                if !tracking {
                    hub.broadcast(&protocol::event_value(&ev::scope_track(false, true, text.map(|t| (code, t)))));
                }
                match text {
                    Some(t) => Err((code, t.to_string())),
                    None if on && ack != b'1' => Err((207, "fail to operate".into())),
                    None => Ok(Success::new("0")),
                }
            }
            "scope_move_left_by_angle" => {
                let degree = match &req.params {
                    Value::Object(o) => o.get("degree"),
                    Value::Array(a) => a.first(),
                    _ => None,
                }
                .and_then(|v| v.as_i64())
                .filter(|d| (1..=360).contains(&d.abs()))
                .ok_or_else(|| {
                    // an angle is not private: log what the imager sent once, to learn the shape it uses
                    crate::warn_once("move-left-params", &format!("move_left_by_angle refused, params {}", req.params));
                    (104, "expected int param".to_string())
                })?;
                let _motion = self.motion.lock().unwrap_or_else(|e| e.into_inner());
                self.idle_under_motion()?;
                self.move_by_angle(degree);
                Ok(Success::new("0"))
            }
            "scope_fine_move" => {
                // observed on the stock guider and spec card: read the altitude, scale x by 1/cos(altitude) (altitude capped at 85,
                // factor 10 where cos < 0.1), clamp to [-16, 16] unless `limit` is false, divide by dur_sec, then per axis a rate
                // command and a timed move (x: :Rvr :MTe/:MTw, y: :Rvd :MTn/:MTs), and wait for the mount to stop
                let o = req.params.as_object();
                let speed = o.and_then(|o| o.get("speed")).and_then(|v| v.as_array()).filter(|a| a.len() >= 2);
                let (x, y) = match speed.map(|a| (a[0].as_f64(), a[1].as_f64())) {
                    Some((Some(x), Some(y))) => (x, y),
                    _ => return Err((207, "fail to operate".into())),
                };
                let dur = o.and_then(|o| o.get("dur_sec")).and_then(|v| v.as_i64()).unwrap_or(1);
                if !(1..=99).contains(&dur) {
                    return Err((207, "fail to operate".into())); // the spec keeps 0 and negatives; they would divide by zero or reverse
                }
                let limit = match o.and_then(|o| o.get("limit")) {
                    Some(Value::Bool(b)) => *b,
                    Some(Value::Number(n)) => n.as_i64() != Some(0),
                    _ => true,
                };
                // the stock imager asks for it: the mount's own backlash move, which gets longer to finish
                let backlash = match o.and_then(|o| o.get("backlash_comp")) {
                    Some(Value::Bool(b)) => *b,
                    Some(Value::Number(n)) => n.as_i64().is_some_and(|n| n != 0),
                    _ => false,
                };
                let alt = m.exchange(":GDd#", 1).ok().and_then(|r| r.first().and_then(|s| s.trim_end_matches('#').parse::<f64>().ok()));
                let mut x = x;
                if let Some(alt) = alt {
                    let c = alt.abs().min(85.0).to_radians().cos();
                    x *= if c > 0.1 { f64::from((1.0 / c) as f32) } else { 10.0 };
                }
                let (mut x, mut y) = (x, y);
                if limit {
                    x = x.clamp(-16.0, 16.0);
                    y = y.clamp(-16.0, 16.0);
                }
                // D106: a tracking wedge does not add a `:MT` to the RA motor's tracking, so that axis is run the way a pulse is
                let (east_west, epoch) = (x / dur as f64, self.pulser.epoch());
                let by_pulse = east_west.abs() >= 0.01 && m.status().is_ok_and(|s| s.contains('G') && !s.contains('n'));
                let north = f64::from((y / dur as f64) as f32);
                if north.abs() >= 0.01 && !self.take_up_declination(north > 0.0).map_err(fail)? {
                    return Ok(Success::new("0")); // stopped meanwhile: nothing more is moved
                }
                if by_pulse {
                    // x > 0 is west, as `e` is with tracking off; east is the motor slowed, so it takes longer above 0.9x
                    let g = if east_west > 0.0 { east_west } else { (-east_west).min(0.9) };
                    let motors = [-x * crate::axis::SIDEREAL_DEG_S, 0.0];
                    eprintln!("freestar-guider: fine move pulses ra {x:.2} at {g:.2}x");
                    self.pulser.start(Movement { motors, sky: [true, false] }, g, true, epoch).map_err(fail)?;
                }
                for (v, rate, plus, minus, abort) in [(x, "r", 'e', 'w', ":Qe#"), (y, "d", 'n', 's', ":Qn#")] {
                    if by_pulse && rate == "r" {
                        continue;
                    }
                    let v = f64::from((v / dur as f64) as f32);
                    if v.abs() < 0.01 {
                        m.send_only(abort).map_err(fail)?; // a rate this small is an axis abort, not a move
                        continue;
                    }
                    let (rate_cmd, move_cmd) = (format!(":Rv{rate}{:.2}#", v.abs()), format!(":{}{}{dur:02}#", if backlash { "MTD" } else { "MT" }, if v < 0.0 { minus } else { plus }));
                    eprintln!("freestar-guider: fine move sends {rate_cmd} {move_cmd}"); // D92: a lost rate shows against this
                    m.send_only(&rate_cmd).map_err(fail)?;
                    m.send_only(&move_cmd).map_err(fail)?;
                }
                // wait for the stop (the handler replies after it); give up a few seconds after the move should have ended
                let t0 = Instant::now();
                while self.pulser.active() || t0.elapsed() < Duration::from_secs(dur as u64 + if backlash { 9 } else { 5 }) {
                    std::thread::sleep(self.poll);
                    if self.pulser.active() {
                        continue;
                    }
                    // `N`: no slew or timed move. The last digit is not looked at: a tracking mount's status does not end in `0`
                    if t0.elapsed() >= Duration::from_secs(dur as u64) && m.status().is_ok_and(|s| s.contains('N')) {
                        break;
                    }
                }
                Ok(Success::new("0"))
            }
            "scope_park" => {
                let equ_mode = req.params.get("equ_mode").and_then(|v| v.as_bool());
                let _motion = self.motion.lock().unwrap_or_else(|e| e.into_inner());
                self.idle_under_motion()?;
                // `:hC#` has no reply, so a mount that is still stopping would drop it unnoticed
                if self.stopping.load(Ordering::SeqCst) {
                    if self.busy_now().is_some() {
                        return Err((203, "equipment is moving".into()));
                    }
                    self.stopping.store(false, Ordering::SeqCst);
                }
                m.send_only(":hC#").map_err(fail)?;
                let _ = m.exchange(":GDd#", 1);
                self.watch(Watch { name: "ScopeHome", equ_mode, done: |s| s.contains('H'), working_close: true, complete_close: true, tracking_on: false, climb: None });
                Ok(Success::new("0"))
            }
            "scope_move_to_horizon" => {
                // The app's "open arm", as the stock guider did it (strace of the serial line, 2026-12-14): `:R9#` `:Mn#`, then the
                // altitude and status every poll, `:Q#` on the first altitude of 0 or more. With the arm already open stock was not
                // seen; this reads the altitude first and moves nothing then (an unobserved choice, see the design notes).
                let _motion = self.motion.lock().unwrap_or_else(|e| e.into_inner());
                self.idle_under_motion()?;
                let alt = m.exchange(":GDd#", 1).map_err(fail)?.first().and_then(|r| r.trim_end_matches('#').trim().parse::<f64>().ok()).ok_or((207, "fail to operate".to_string()))?;
                if alt < 0.0 {
                    m.send_only(":R9#").map_err(fail)?;
                    m.send_only(":Mn#").map_err(fail)?;
                }
                self.watch(Watch { name: "ScopeMoveToHorizon", equ_mode: None, done: |s| s.ends_with('0'), working_close: true, complete_close: false, tracking_on: false, climb: Some(alt < 0.0) });
                Ok(Success::new("0"))
            }
            "scope_set_location" => {
                let (lat, lon) = match &req.params {
                    Value::Array(a) => (a.first().and_then(|v| v.as_f64()), a.get(1).and_then(|v| v.as_f64())),
                    Value::Object(o) => (o.get("lat").and_then(|v| v.as_f64()), o.get("lon").and_then(|v| v.as_f64())),
                    _ => (None, None),
                };
                let (lat, lon) = lat.zip(lon).filter(|(a, o)| a.abs() <= 90.0 && o.abs() <= 180.0).ok_or((108, "expected float param".to_string()))?;
                // :St<lat> then :Sg<lon>, the longitude west-positive (observed)
                let (st, sg) = (format!(":St{}#", sexagesimal(lat, 2)), format!(":Sg{}#", sexagesimal(-lon, 3)));
                let ok_t = m.ack(&st).map_err(fail)?;
                let ok_g = m.ack(&sg).map_err(fail)?;
                *self.last_location.lock().unwrap_or_else(|e| e.into_inner()) = Some((st, sg));
                if ok_t != b'1' || ok_g != b'1' {
                    return Err((207, "fail to operate".into()));
                }
                Ok(Success::new("0"))
            }
            "scope_get_location" => {
                let lat = parse_dms(m.exchange(":Gt#", 1).map_err(fail)?.first().map(|s| s.as_str()).unwrap_or("")).ok_or((207, "fail to operate".to_string()))?;
                let lon = parse_dms(m.exchange(":Gg#", 1).map_err(fail)?.first().map(|s| s.as_str()).unwrap_or("")).ok_or((207, "fail to operate".to_string()))?;
                Ok(Success::new(format!("[{},{}]", f6(lat), f6(-lon))))
            }
            "scope_set_eq_mode" => {
                let on = req.params.get("equ_mode").and_then(|v| v.as_bool()).ok_or((106, "expected bool param".to_string()))?;
                let st = m.status().map_err(fail)?;
                if !st.contains('H') {
                    return Err((254, "not at home".into()));
                }
                set_mount_mode(m, &self.last_location, hub, on).map_err(fail)?;
                Ok(Success::new("0"))
            }
            "scope_goto" => {
                let (ra, dec) = match &req.params {
                    Value::Array(a) => (a.first().and_then(|v| v.as_f64()), a.get(1).and_then(|v| v.as_f64())),
                    Value::Object(o) => (o.get("ra").and_then(|v| v.as_f64()), o.get("dec").and_then(|v| v.as_f64())),
                    _ => (None, None),
                };
                let (ra, dec) = ra.zip(dec).filter(|(r, d)| (0.0..24.0).contains(r) && d.abs() <= 90.0).ok_or((108, "expected float param".to_string()))?;
                // whoever asks (the front, a bridge client): the Sun is not a target, and the mount is not written to
                let now = (self.now)();
                if now < MIN_PLAUSIBLE_UNIX {
                    return Err((207, "the clock is not set, so the Sun cannot be placed".into())); // review R18
                }
                if freestar_sun::near_sun(ra, dec, now) {
                    return Err((207, "too close to the sun".into()));
                }
                let _motion = self.motion.lock().unwrap_or_else(|e| e.into_inner());
                self.idle_under_motion()?;
                // spec R18 step 4: a failure only logs; the target is sent whatever it answers
                let _ = m.ack(if (self.charger)() { ":CE#" } else { ":CD#" });
                // why a goto was refused is logged once per kind (the mount's reply bytes only, never coordinates)
                let sr = m.ack(&format!(":Sr{}#", hms(ra)));
                let sd = m.ack(&format!(":Sd{}#", sexagesimal(dec, 2)));
                if !matches!(sr, Ok(b'1')) || !matches!(sd, Ok(b'1')) {
                    crate::warn_once(&format!("goto-target-{sr:?}-{sd:?}"), &format!("goto refused at the target step (:Sr {sr:?}, :Sd {sd:?})"));
                    return Err(sr.and(sd).map(|_| (207, "fail to operate".to_string())).unwrap_or_else(fail));
                }
                // :MS# answers 0 when the slew is accepted; `e..#` maps per spec R18
                let ms = m.ack(":MS#");
                if !matches!(ms, Ok(b'0')) {
                    crate::warn_once(&format!("goto-ms-{ms:?}"), &format!("goto refused by :MS# ({ms:?})"));
                }
                match ms {
                    Ok(b'0') => {}
                    Ok(_) => return Err((207, "fail to operate".into())),
                    Err(MountError::Device(13)) => return Err((527, "alt exceed limit".into())),
                    Err(MountError::Device(3)) => return Err((203, "equipment is moving".into())),
                    Err(MountError::Device(5 | 6)) => return Err((270, "below horizon".into())),
                    Err(e) => return Err(fail(e)),
                }
                let _ = m.exchange(":GDd#", 1);
                // the slew ends in a few seconds of clearing backlash (last digit 6, seen on the unit), after which the mount tracks by itself
                // `N` is the mount saying no goto is running (spec R19); the digit alone let another state pass for done
                self.watch(Watch { name: "ScopeGoto", equ_mode: None, done: |s| s.contains('N') && !s.ends_with('2') && !s.ends_with('6'), working_close: true, complete_close: false, tracking_on: true, climb: None });
                Ok(Success::new("0"))
            }
            "scope_get_time" => {
                // :GL local time, :GC date (MM/DD/YY), :GG offset (west-positive); the reply is UTC and the offset east-positive
                let first = |v: Vec<String>| v.into_iter().next().unwrap_or_default();
                let local = first(m.exchange(":GL#", 1).map_err(fail)?);
                let date = first(m.exchange(":GC#", 1).map_err(fail)?);
                let off = first(m.exchange(":GG#", 1).map_err(fail)?);
                let bad = || (207, "fail to operate".to_string());
                let hm: Vec<i64> = local.split(':').filter_map(|x| x.parse().ok()).collect();
                let md: Vec<i64> = date.split('/').filter_map(|x| x.parse().ok()).collect();
                let west = parse_offset(&off).ok_or_else(bad)?;
                if hm.len() != 3 || md.len() != 3 {
                    return Err(bad());
                }
                let secs = days_from_civil(2000 + md[2], md[0], md[1]) * 86400 + hm[0] * 3600 + hm[1] * 60 + hm[2] + (west * 3600.0) as i64;
                let (y, mo, d) = civil_from_days(secs.div_euclid(86400));
                let r = secs.rem_euclid(86400);
                let east = -west;
                let off_txt = if east.fract() == 0.0 { format!("{}", east as i64) } else { format!("{east}") };
                Ok(Success::new(format!("[\"{y}-{mo}-{d}T{}:{}:{}\",\"{off_txt}\"]", r / 3600, r / 60 % 60, r % 60)))
            }
            "scope_set_time" => {
                let o = object(&req.params)?;
                let utc = o.get("utc").and_then(|v| v.as_str()).ok_or((105, "expected string param".to_string()))?;
                let east: f64 = match o.get("offset") {
                    Some(Value::String(t)) => t.trim().parse().ok(),
                    Some(v) => v.as_f64(),
                    None => None,
                }
                .ok_or((108, "expected float param".to_string()))?;
                if !east.is_finite() || !(-12.0..=14.0).contains(&east) {
                    return Err((207, "fail to operate".into())); // no zone lies outside -12..+14 h; this also keeps the sums below from overflowing
                }
                let (date, time) = utc.get(..19).and_then(|t| t.split_once('T')).ok_or((207, "fail to operate".to_string()))?;
                let dp: Vec<i64> = date.split('-').filter_map(|x| x.parse().ok()).collect();
                let tp: Vec<i64> = time.split(':').filter_map(|x| x.parse().ok()).collect();
                if dp.len() != 3 || tp.len() != 3 {
                    return Err((207, "fail to operate".into()));
                }
                let secs = days_from_civil(dp[0], dp[1], dp[2]) * 86400 + tp[0] * 3600 + tp[1] * 60 + tp[2] + (east * 3600.0) as i64;
                let (y, mo, d) = civil_from_days(secs.div_euclid(86400));
                let r = secs.rem_euclid(86400);
                if y % 100 <= 21 {
                    return Err((207, "fail to operate".into()));
                }
                let west = -east;
                let sign = if west < 0.0 { '-' } else { '+' };
                let mins = (west.abs() * 60.0).round() as i64;
                let cmds = [
                    format!(":SG{sign}{:02}:{:02}#", mins / 60, mins % 60),
                    format!(":SC{mo:02}/{d:02}/{:02}#", y % 100),
                    format!(":SL{:02}:{:02}:{:02}#", r / 3600, r / 60 % 60, r % 60),
                ];
                for c in &cmds {
                    if m.ack(c).map_err(fail)? != b'1' {
                        return Err((207, "fail to operate".into()));
                    }
                }
                Ok(Success::new("0"))
            }
            // stock forgets how far its azimuth set-up got; ours keeps no such state. Refused, the app repeats it and never parks
            "clear_az_state" => Ok(Success::new("0")),
            "scope_sync" => {
                let (ra, dec) = match &req.params {
                    Value::Array(a) => (a.first().and_then(|v| v.as_f64()), a.get(1).and_then(|v| v.as_f64())),
                    Value::Object(o) => (o.get("ra").and_then(|v| v.as_f64()), o.get("dec").and_then(|v| v.as_f64())),
                    _ => (None, None),
                };
                let (ra, dec) = ra.zip(dec).filter(|(r, d)| (0.0..24.0).contains(r) && d.abs() <= 90.0).ok_or((108, "expected float param".to_string()))?;
                self.set_azimuth_from(m, ra, dec); // takes `motion` itself (try_lock), so before this one
                // the target registers are the goto's too: one request at a time writes them (review R09)
                let _motion = self.motion.lock().unwrap_or_else(|e| e.into_inner());
                // observed: :Sr (ack 1), :Sd (ack 1), then :CM#, which answers `N/A#` on success (seen under a clear sky)
                // and `e5#` below the horizon, `e11#` for 209 (spec); other `e..#` is a failure
                let ok = m.ack(&format!(":Sr{}#", hms(ra))).map_err(fail)? == b'1' && m.ack(&format!(":Sd{}#", sexagesimal(dec, 2))).map_err(fail)? == b'1';
                if ok {
                    return match m.exchange(":CM#", 1) {
                        Ok(_) => Ok(Success::new("0")),
                        Err(MountError::Device(5)) => Err((270, "below horizon".into())),
                        Err(MountError::Device(11)) => Err((209, "invalid value".into())),
                        Err(e) => Err(fail(e)),
                    };
                }
                match m.tracking_reason().map_err(fail)? {
                    Err((c, t)) => Err((c, t.to_string())),
                    Ok(()) => Err((207, "fail to operate".into())),
                }
            }
            "scope_set_track_mode" => {
                let name = match &req.params {
                    Value::String(t) => Some(t.as_str()),
                    Value::Array(a) => a.first().and_then(|v| v.as_str()),
                    _ => None,
                }
                .ok_or((105, "expected string param".to_string()))?;
                let cmd = match name.to_ascii_lowercase().as_str() {
                    "sidereal" => ":TQ#",
                    "solar" => ":TS#",
                    "lunar" => ":TL#",
                    _ => return Err((209, "invalid value".into())),
                };
                m.send_only(cmd).map_err(fail)?;
                Ok(Success::new("0"))
            }
            "scope_set_slew_rate" => {
                let n = match &req.params {
                    Value::Array(a) => a.first().and_then(|v| v.as_i64()),
                    v => v.as_i64(),
                }
                .ok_or((104, "expected int param".to_string()))?;
                if !(0..SLEW_RATES.len() as i64).contains(&n) {
                    return Err((209, "invalid value".into()));
                }
                self.slew_index.store(n as usize, Ordering::Relaxed);
                Ok(Success::new("0"))
            }
            "scope_get_beep_volume" | "scope_set_beep_volume" => {
                // observed: this mount does not answer :GBu# / :SBu<n>#; the stock reply is 207
                let _ = m.status().map_err(fail)?;
                Err((207, "fail to operate".into()))
            }
            "scope_set_guide_rate" | "scope_get_guide_rate" => {
                // observed 210, no serial traffic (the mount has no guide-rate capability)
                let _ = m.status().map_err(fail)?;
                Err((210, "not supported".into()))
            }
            "test_connection" => Ok(Success::new("\"server connected!\"")),
            "get_connected" => Ok(Success::new(if m.is_connected() {
                format!("{{\"mount\":0,\"mount_name\":\"{}\"}}", self.mount_name)
            } else {
                "{}".to_owned()
            })),
            "get_app_state" => Ok(Success::new("\"Stopped\"")),
            "get_setting" => Ok(Success::new(SETTINGS)),
            "set_setting" => {
                let o = object(&req.params)?;
                let g = o.get("guest_mode").and_then(|v| v.as_bool()).ok_or((106, "expected bool param".to_string()))?;
                self.state.lock().unwrap_or_else(|e| e.into_inner()).guest_mode = g;
                Ok(Success::new("0"))
            }
            "speed_move_ratio" => {
                let o = object(&req.params)?;
                let cam = number(o, "cam_id")?;
                let scale = number(o, "pix_scale")?;
                let wide = match o.get("sel_wide_cam") {
                    Some(Value::Bool(b)) => *b,
                    Some(v) => v.as_f64().map(|n| n != 0.0).ok_or((106, "expected bool param".to_string()))?,
                    None => return Err((106, "expected bool param".into())),
                };
                if cam != 0.0 && cam != 1.0 {
                    return Err((109, "unexpected param".into()));
                }
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.pix_scale[cam as usize] = Some(scale);
                st.ratio = match (wide, st.pix_scale[0], st.pix_scale[1]) {
                    (true, Some(t), Some(w)) if w > 0.0 => t / w,
                    (true, _, _) => return Err((300, "internal error".into())),
                    _ => -1.0,
                };
                Ok(Success::new("0"))
            }
            "scan_am5" => Err((210, "not supported".into())),
            "get_mount_list" => Ok(Success::new(format!("[\"{}\"]", self.mount_name))),
            "can_goto" => Ok(Success::new("true")),
            "get_pixel_scale" => Ok(Success::new("null")),
            "scope_get_cap" => Ok(Success::new(
                "[\"position\",\"park\",\"sync\",\"time\",\"location\",\"move\",\"move_timed\",\"ctrl_track\",\"goto\",\"track_mode\",\"horiz_coord\"]",
            )),
            _ => self.host_call(req).or_else(|| self.guiding_call(req)).unwrap_or_else(|| Err((103, "method not found".into()))),
        }
    }
}

#[path = "methods_guiding.rs"]
mod guiding_methods;
#[path = "methods_host.rs"]
mod host_methods;

#[cfg(test)]
#[path = "methods_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "methods_guiding_tests.rs"]
mod guiding_tests;

#[cfg(test)]
#[path = "methods_host_tests.rs"]
mod host_tests;

/// Unix seconds now. Under test the clock stands at a December, when the Sun is far from the targets the tests use.
fn unix_now() -> f64 {
    #[cfg(test)]
    return 1_797_000_000.0;
    #[cfg(not(test))]
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}
