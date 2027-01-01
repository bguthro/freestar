// SPDX-License-Identifier: GPL-3.0-or-later
//! The telescope (ASCOM `ITelescopeV3`), answered from the guider. Slews are plain mount slews, coordinates are of date.
use crate::alpaca::{Error, Reply, INVALID_OPERATION, INVALID_VALUE, INVALID_WHILE_PARKED, NOT_CONNECTED, NOT_IMPLEMENTED};
use crate::common::{boolean, client, error, float, integer, text, within, No};
use crate::config::Store;
use crate::guider::Guider;
use crate::http::Request;
use crate::server::Device;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const SIDEREAL_DEG_S: f64 = 15.041_067 / 3600.0;
const VALUE_NOT_SET: u32 = 0x402;
const ACTION_NOT_IMPLEMENTED: u32 = 0x40C;
/// A sync slew, a park or an unpark gives up after this.
const LONG: Duration = Duration::from_secs(120);
/// ASCOM `DriveRates` 0, 1, 2 against the guider's names.
const RATES: [(u64, &str); 3] = [(0, "sidereal"), (1, "lunar"), (2, "solar")];

#[derive(Default)]
struct State {
    /// The `ClientID`s that are connected.
    clients: HashSet<u64>,
    /// The `ClientID` that started the axis rates: only its requests keep them alive, and no other may move meanwhile.
    mover: u64,
    /// The switch is off: nothing starts.
    off: bool,
    /// Until when a slew, park or pulse started here may still be running.
    ours: Option<Instant>,
    target: [Option<f64>; 2],
    settle: u64,
    last_moving: Option<Instant>,
    /// The `MoveAxis` rates in force, degrees per second.
    rate: [f64; 2],
    /// Whether tracking was on when the first of them started.
    was_tracking: bool,
    last_request: Option<Instant>,
}

pub struct Telescope {
    guider: Guider,
    store: Arc<Store>,
    state: Mutex<State>,
    /// Held while motion is started, renewed or stopped, so no two interleave.
    ops: Mutex<()>,
    renewing: AtomicBool,
    renew: Duration,
    silence: Duration,
}

/// Seconds since 1970 of `YYYY-MM-DDTHH:MM:SSZ` (days from civil, Hinnant).
fn unix(iso: &str) -> Option<i64> {
    let n: Vec<i64> = iso.split(['-', 'T', ':', 'Z']).filter(|x| !x.is_empty()).map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let [y, m, d, h, min, s] = n[..] else { return None };
    let y = y - i64::from(m <= 2);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = y.div_euclid(400) * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days * 86_400 + h * 3600 + min * 60 + s)
}

/// `2026-12-31T5:4:3` as `2026-12-31T05:04:03Z`.
pub(crate) fn iso(utc: &str) -> Option<String> {
    let (date, time) = utc.trim_end_matches('Z').split_once('T')?;
    let d: Vec<u32> = date.split('-').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let t: Vec<u32> = time.split(':').map(|x| x.split('.').next().and_then(|x| x.parse().ok())).collect::<Option<_>>()?;
    (d.len() == 3 && t.len() == 3).then(|| format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", d[0], d[1], d[2], t[0], t[1], t[2]))
}

impl Telescope {
    pub fn new(guider: SocketAddr, store: Arc<Store>) -> Arc<Telescope> {
        // the guider drops a rate not renewed in 10 s; a client that asks nothing for 30 s is taken for dead
        Telescope::with_timing(guider, store, Duration::from_secs(4), Duration::from_secs(30))
    }

    pub fn with_timing(guider: SocketAddr, store: Arc<Store>, renew: Duration, silence: Duration) -> Arc<Telescope> {
        Arc::new(Telescope { guider: Guider::new(guider), store, state: Mutex::default(), ops: Mutex::default(), renewing: AtomicBool::new(false), renew, silence })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Before anything that starts motion.
    fn motion(&self) -> Result<MutexGuard<'_, ()>, No> {
        let ops = self.ops();
        if self.lock().off {
            return error(NOT_CONNECTED, "Alpaca is switched off");
        }
        Ok(ops)
    }

    fn ops(&self) -> MutexGuard<'_, ()> {
        self.ops.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A motion of ours may run for up to `for_` from now.
    fn started(&self, for_: Duration) {
        let mut s = self.lock();
        s.ours = s.ours.max(Some(Instant::now() + for_));
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, No> {
        Ok(self.guider.call(method, params)?)
    }

    fn done(&self, method: &str, params: Value) -> Result<Value, No> {
        self.call(method, params)?;
        Ok(Value::Null)
    }

    fn status(&self) -> Result<Value, No> {
        self.call("scope_get_status", Value::Null)
    }

    fn gu(&self) -> Result<String, No> {
        Ok(self.status()?["status"].as_str().unwrap_or("").to_string())
    }

    fn parked(&self) -> Result<bool, No> {
        Ok(self.gu()?.contains('H'))
    }

    fn not_parked(&self) -> Result<(), No> {
        if self.parked()? {
            return error(INVALID_WHILE_PARKED, "the telescope is parked");
        }
        Ok(())
    }

    fn pulsing(&self) -> Result<bool, No> {
        let p = self.call("scope_get_pulse_guiding", Value::Null)?;
        Ok(p["ra"] == true || p["dec"] == true)
    }

    fn moving_axes(&self) -> bool {
        let s = self.lock();
        s.rate != [0.0, 0.0]
    }

    fn slewing(&self) -> Result<bool, No> {
        // a pulse is a move to the mount, but not a slew
        let still = self.call("scope_is_moving", Value::Null)?.as_str() == Some("none");
        let busy = self.moving_axes() || (!still && !self.pulsing()?);
        let mut s = self.lock();
        if still {
            s.ours = None; // what moves next is not ours unless we start it
        }
        if busy {
            s.last_moving = Some(Instant::now());
        }
        Ok(busy || s.last_moving.is_some_and(|t| t.elapsed() < Duration::from_secs(s.settle)))
    }

    fn tracking(&self) -> Result<bool, No> {
        {
            let s = self.lock();
            if s.rate != [0.0, 0.0] {
                return Ok(s.was_tracking);
            }
        }
        // during a pulse or a goto the mount says it is not tracking
        Ok(!self.gu()?.contains('n') || self.pulsing()? || self.call("scope_is_moving", Value::Null)?.as_str() == Some("ScopeGoto"))
    }

    fn wait(&self, done: impl Fn(&Telescope) -> Result<bool, No>) -> Result<Value, No> {
        let started = Instant::now();
        while started.elapsed() < LONG {
            std::thread::sleep(Duration::from_millis(250));
            if done(self)? {
                return Ok(Value::Null);
            }
        }
        error(INVALID_OPERATION, "the mount did not finish in time")
    }

    fn equatorial(&self, req: &Request) -> Result<[f64; 2], No> {
        Ok([within(float(req, "RightAscension")?, 0.0, 23.999_999_999, "RightAscension")?, within(float(req, "Declination")?, -90.0, 90.0, "Declination")?])
    }

    fn target(&self) -> Result<[f64; 2], No> {
        match self.lock().target {
            [Some(ra), Some(dec)] => Ok([ra, dec]),
            _ => error(VALUE_NOT_SET, "no target is set"),
        }
    }

    fn slew(&self, at: [f64; 2], wait: bool) -> Result<Value, No> {
        let ops = self.motion()?;
        self.not_parked()?;
        if !self.tracking()? {
            return error(INVALID_OPERATION, "not tracking");
        }
        self.call("scope_goto", json!([at[0], at[1]]))?;
        self.started(LONG);
        self.lock().target = [Some(at[0]), Some(at[1])];
        drop(ops);
        if wait {
            self.wait(|t| Ok(!t.slewing()?))?;
            // a slew the mount gave up or someone aborted ends quietly; only where it stopped tells
            let now = self.status()?;
            let (ra, dec) = (now["ra"].as_f64().unwrap_or(f64::NAN), now["dec"].as_f64().unwrap_or(f64::NAN));
            let east = ((ra - at[0] + 36.0).rem_euclid(24.0) - 12.0) * 15.0 * at[1].to_radians().cos();
            let off = east.hypot(dec - at[1]);
            if off.is_nan() || off >= 1.0 {
                return error(INVALID_OPERATION, "the slew ended away from the target");
            }
        }
        Ok(Value::Null)
    }

    fn sync(&self, at: [f64; 2]) -> Result<Value, No> {
        self.not_parked()?;
        if !self.tracking()? {
            return error(INVALID_OPERATION, "not tracking");
        }
        self.call("scope_sync", json!([at[0], at[1]]))?;
        self.lock().target = [Some(at[0]), Some(at[1])];
        Ok(Value::Null)
    }

    fn axis_range(&self, axis: i64) -> Result<(f64, f64), No> {
        let r = self.call("scope_get_axis_rates", Value::Null)?;
        let a = &r["axes"][axis as usize];
        Ok((a["min"].as_f64().unwrap_or(0.0), a["max"].as_f64().unwrap_or(0.0)))
    }

    fn move_axis(self: &Arc<Self>, axis: i64, rate: f64, who: u64) -> Result<Value, No> {
        if !(0..=1).contains(&axis) {
            return error(INVALID_VALUE, "no such axis");
        }
        // a stop passes even with the switch off
        let _ops = if rate != 0.0 { self.motion()? } else { self.ops() };
        self.not_parked()?;
        if rate != 0.0 {
            if self.moving_axes() && self.lock().mover != who {
                return error(INVALID_OPERATION, "another client is moving the telescope");
            }
            let (lo, hi) = self.axis_range(axis)?;
            within(rate.abs(), lo, hi, "Rate")?;
        }
        // positive is east to clients (N.I.N.A.'s East button); the guider's positive base rate is `e`, which on a wedge goes west
        let rate = if axis == 0 && rate != 0.0 && self.gu()?.contains('G') { -rate } else { rate };
        let a = axis as usize;
        if !self.moving_axes() {
            if rate == 0.0 {
                return Ok(Value::Null);
            }
            // with tracking on the mount does not move its tracking axis as told (docs/validation/pulse-guide-on-unit.md)
            let on = self.tracking()?;
            if on {
                self.call("scope_set_track_state", json!(false))?;
            }
            self.lock().was_tracking = on;
        }
        if rate == 0.0 {
            // forgotten first: a stop that fails is then not renewed, and the guider drops it in 10 s
            self.lock().rate[a] = 0.0;
        }
        if let Err(e) = self.call("scope_axis_rate", json!({"axis": axis, "rate": rate})) {
            if !self.moving_axes() {
                self.restore_tracking();
            }
            return Err(e);
        }
        let stopped = {
            let mut s = self.lock();
            s.rate[a] = rate;
            if rate != 0.0 {
                (s.mover, s.last_request) = (who, Some(Instant::now()));
            }
            s.rate == [0.0, 0.0]
        };
        if stopped {
            self.restore_tracking();
        } else if !self.renewing.swap(true, Ordering::SeqCst) {
            let me = self.clone();
            std::thread::spawn(move || me.renew_loop());
        }
        Ok(Value::Null)
    }

    fn restore_tracking(&self) {
        if std::mem::take(&mut self.lock().was_tracking) {
            // right after an axis stops the mount is still slowing and the guider refuses (0.5 s was enough on the unit)
            let end = Instant::now() + Duration::from_secs(3);
            while self.guider.call("scope_set_track_state", json!(true)).is_err() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }

    /// The guider drops a rate that is not renewed; renew while the client still talks to us, stop when it does not. A renewal
    /// never starts a rate: one the guider refuses was ended by someone else (the app, a guard) and stays ended.
    fn renew_loop(self: Arc<Self>) {
        let mut renewed = Instant::now();
        loop {
            std::thread::sleep(self.renew.min(Duration::from_millis(100)));
            let _ops = self.ops();
            let (rate, quiet) = {
                let s = self.lock();
                (s.rate, s.last_request.is_none_or(|t| t.elapsed() > self.silence))
            };
            if rate == [0.0, 0.0] {
                // under `ops`, so a rate that starts now finds no loop and makes one
                self.renewing.store(false, Ordering::SeqCst);
                return;
            }
            if quiet {
                self.stop_axes();
            } else if renewed.elapsed() >= self.renew {
                renewed = Instant::now();
                for (axis, r) in rate.iter().enumerate().filter(|(_, r)| **r != 0.0) {
                    if self.guider.call("scope_axis_rate", json!({"axis": axis, "rate": r, "renew": true})).is_err() {
                        let mut s = self.lock();
                        s.rate[axis] = 0.0;
                        // tracking stays off: whatever ended the rate (a park, a guard) may want it so
                        if s.rate == [0.0, 0.0] {
                            s.was_tracking = false;
                        }
                    }
                }
            }
        }
    }

    /// Under `ops`.
    fn stop_axes(&self) {
        let rate = std::mem::take(&mut self.lock().rate);
        for axis in (0..2).filter(|a| rate[*a] != 0.0) {
            let _ = self.guider.call("scope_axis_rate", json!({"axis": axis, "rate": 0.0}));
        }
        if rate != [0.0, 0.0] {
            self.restore_tracking();
        }
    }

    fn location(&self) -> Result<[f64; 2], No> {
        let v = self.call("scope_get_location", Value::Null)?;
        match (v[0].as_f64(), v[1].as_f64()) {
            (Some(lat), Some(lon)) => Ok([lat, lon]),
            _ => error(INVALID_OPERATION, "the mount has no site"),
        }
    }

    fn set_guide_rate(&self, req: &Request, name: &str, ra: bool) -> Result<Value, No> {
        let x = float(req, name)? / SIDEREAL_DEG_S;
        // a full sidereal east in the wedge would be a rate of 0 to the mount, which was never measured
        let top = if ra { 0.9 } else { 1.0 };
        let x = within(x, 0.1 - 1e-6, top + 1e-6, name)?.clamp(0.1, top);
        self.store.update(|c| if ra { c.guide_rate_ra = x } else { c.guide_rate_dec = x }).map_err(|_| Error(INVALID_OPERATION, "the rate could not be saved".into()))?;
        Ok(Value::Null)
    }

    fn get(&self, member: &str, req: &Request) -> Result<Value, No> {
        let status = |k: &str| -> Result<Value, No> { Ok(self.status()?[k].clone()) };
        Ok(match member {
            "rightascension" => status("ra")?,
            "declination" => status("dec")?,
            "altitude" => status("alt")?,
            "azimuth" => status("az")?,
            "alignmentmode" => json!(u8::from(self.gu()?.contains('G'))),
            "athome" | "atpark" => json!(self.parked()?),
            "slewing" => json!(self.slewing()?),
            "tracking" => json!(self.tracking()?),
            "ispulseguiding" => json!(self.pulsing()?),
            "equatorialsystem" => json!(1),
            "aperturediameter" => json!(0.05),
            "aperturearea" => json!(std::f64::consts::PI * 0.025 * 0.025),
            "focallength" => json!(0.25),
            "canpark" | "canunpark" | "canpulseguide" | "cansetguiderates" | "cansettracking" | "canslew" | "canslewasync" | "cansync" => json!(true),
            "canfindhome" | "cansetdeclinationrate" | "cansetpark" | "cansetpierside" | "cansetrightascensionrate" | "canslewaltaz" | "canslewaltazasync" | "cansyncaltaz" => json!(false),
            "canmoveaxis" => json!((0..=1).contains(&integer(req, "Axis")?)),
            "declinationrate" | "rightascensionrate" => json!(0.0),
            "guideraterightascension" => json!(self.store.get().guide_rate_ra * SIDEREAL_DEG_S),
            "guideratedeclination" => json!(self.store.get().guide_rate_dec * SIDEREAL_DEG_S),
            "targetrightascension" | "targetdeclination" => match self.lock().target[usize::from(member == "targetdeclination")] {
                Some(v) => json!(v),
                None => return error(VALUE_NOT_SET, "no target is set"),
            },
            "slewsettletime" => json!(self.lock().settle),
            "sitelatitude" => json!(self.location()?[0]),
            "sitelongitude" => json!(self.location()?[1]),
            "siteelevation" => json!(self.store.get().site_elevation),
            "siderealtime" => {
                let now = std::time::UNIX_EPOCH.elapsed().map_or(0.0, |d| d.as_secs_f64());
                json!(freestar_sun::sidereal_hours(now, self.location()?[1]))
            }
            "utcdate" => {
                let t = self.call("scope_get_time", Value::Null)?;
                match t[0].as_str().and_then(iso) {
                    Some(t) => json!(t),
                    None => return error(INVALID_OPERATION, "the mount has no time"),
                }
            }
            "trackingrate" => {
                let t = self.call("scope_get_track_mode", Value::Null)?;
                let name = t["name"].as_str().unwrap_or("").to_ascii_lowercase();
                json!(RATES.iter().find(|r| r.1 == name).map_or(0, |r| r.0))
            }
            "trackingrates" => json!([0, 1, 2]),
            "axisrates" => match integer(req, "Axis")? {
                a @ 0..=1 => {
                    let (lo, hi) = self.axis_range(a)?;
                    json!([{"Minimum": lo, "Maximum": hi}])
                }
                2 => json!([]),
                _ => return error(INVALID_VALUE, "no such axis"),
            },
            "doesrefraction" | "sideofpier" | "destinationsideofpier" => return error(NOT_IMPLEMENTED, "not implemented"),
            _ => return Err(No::Http),
        })
    }

    fn put(self: &Arc<Self>, member: &str, req: &Request) -> Result<Value, No> {
        match member {
            "abortslew" => {
                let _ops = self.ops();
                self.not_parked()?;
                self.stop_axes();
                self.done("scope_abort_slew", Value::Null)
            }
            "slewtocoordinates" | "slewtocoordinatesasync" => self.slew(self.equatorial(req)?, !member.ends_with("async")),
            "slewtotarget" | "slewtotargetasync" => self.slew(self.target()?, !member.ends_with("async")),
            "synctocoordinates" => self.sync(self.equatorial(req)?),
            "synctotarget" => self.sync(self.target()?),
            "targetrightascension" => {
                let v = within(float(req, "TargetRightAscension")?, 0.0, 23.999_999_999, "TargetRightAscension")?;
                self.lock().target[0] = Some(v);
                Ok(Value::Null)
            }
            "targetdeclination" => {
                let v = within(float(req, "TargetDeclination")?, -90.0, 90.0, "TargetDeclination")?;
                self.lock().target[1] = Some(v);
                Ok(Value::Null)
            }
            "slewsettletime" => {
                let v = integer(req, "SlewSettleTime")?;
                let v = u64::try_from(v).ok().filter(|v| *v <= 600).ok_or_else(|| No::Alpaca(Error(INVALID_VALUE, "SlewSettleTime is out of range".into())))?;
                self.lock().settle = v;
                Ok(Value::Null)
            }
            "tracking" => {
                let on = boolean(req, "Tracking")?;
                let _ops = if on { self.motion()? } else { self.ops() };
                if on {
                    self.not_parked()?;
                }
                self.stop_axes();
                self.done("scope_set_track_state", json!(on))
            }
            "trackingrate" => {
                let n = integer(req, "TrackingRate")?;
                match RATES.iter().find(|r| r.0 as i64 == n) {
                    Some(r) => self.done("scope_set_track_mode", json!([r.1])),
                    None => error(INVALID_VALUE, "no such tracking rate"),
                }
            }
            "park" => {
                let ops = self.motion()?;
                if self.parked()? {
                    return Ok(Value::Null);
                }
                self.stop_axes();
                // the guider refuses a park while the mount is still stopping, which it would not notice
                let asked = Instant::now();
                loop {
                    match self.call("scope_park", json!({})) {
                        Err(No::Alpaca(e)) if e.1.contains("(203)") && asked.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(250)),
                        other => break other.map(drop)?,
                    };
                }
                self.started(LONG);
                drop(ops);
                self.wait(Telescope::parked)
            }
            "unpark" => {
                let ops = self.motion()?;
                if !self.parked()? {
                    return Ok(Value::Null);
                }
                // the guider refuses while the mount is still stopping from a park
                let asked = Instant::now();
                loop {
                    match self.call("scope_move_to_horizon", Value::Null) {
                        Err(No::Alpaca(e)) if e.1.contains("(203)") && asked.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(250)),
                        other => break other.map(drop)?,
                    };
                }
                self.started(LONG);
                drop(ops);
                self.wait(|t| Ok(!t.parked()? && !t.slewing()?))
            }
            "moveaxis" => {
                let (axis, rate) = (integer(req, "Axis")?, float(req, "Rate")?);
                self.move_axis(axis, rate, client(req))
            }
            "pulseguide" => {
                let direction = match integer(req, "Direction")? {
                    0 => "north",
                    1 => "south",
                    2 => "east",
                    3 => "west",
                    _ => return error(INVALID_VALUE, "no such direction"),
                };
                let ms = integer(req, "Duration")?;
                let ms = u64::try_from(ms).ok().filter(|v| *v <= 10_000).ok_or_else(|| No::Alpaca(Error(INVALID_VALUE, "Duration is out of range".into())))?;
                let _ops = self.motion()?;
                self.not_parked()?;
                if ms == 0 {
                    return Ok(Value::Null);
                }
                let c = self.store.get();
                let rate = if matches!(direction, "east" | "west") { c.guide_rate_ra } else { c.guide_rate_dec };
                self.call("scope_pulse_guide", json!({"direction": direction, "ms": ms, "rate": rate}))?;
                self.started(Duration::from_millis(ms + 500));
                Ok(Value::Null)
            }
            "guideraterightascension" => self.set_guide_rate(req, "GuideRateRightAscension", true),
            "guideratedeclination" => self.set_guide_rate(req, "GuideRateDeclination", false),
            // the Sun guard rests on the mount's site and clock, which are the app's to set: a matching value is taken as said, a
            // different one refused, and neither is written
            "sitelatitude" | "sitelongitude" => {
                let lat = member == "sitelatitude";
                let (name, limit) = if lat { ("SiteLatitude", 90.0) } else { ("SiteLongitude", 180.0) };
                let v = within(float(req, name)?, -limit, limit, name)?;
                if (v - self.location()?[usize::from(!lat)]).abs() > 0.5 {
                    return error(INVALID_VALUE, "that is not the site the telescope has; set it in the Seestar app");
                }
                Ok(Value::Null)
            }
            "siteelevation" => {
                let v = within(float(req, "SiteElevation")?, -300.0, 10_000.0, "SiteElevation")?;
                self.store.update(|c| c.site_elevation = v).map_err(|_| Error(INVALID_OPERATION, "the elevation could not be saved".into()))?;
                Ok(Value::Null)
            }
            "utcdate" => {
                let Some(given) = iso(text(req, "UTCDate")?).and_then(|u| unix(&u)) else { return error(INVALID_VALUE, "not a UTC date") };
                let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() as i64);
                if (given - now).abs() > 60 {
                    return error(INVALID_VALUE, "that is not the telescope's time; set it in the Seestar app");
                }
                Ok(Value::Null)
            }
            "declinationrate" | "rightascensionrate" | "doesrefraction" | "sideofpier" | "findhome" | "setpark" | "slewtoaltaz" | "slewtoaltazasync" | "synctoaltaz" => {
                error(NOT_IMPLEMENTED, "not implemented")
            }
            _ => Err(No::Http),
        }
    }

    fn member(self: &Arc<Self>, member: &str, req: &Request) -> Result<Value, No> {
        let get = req.method == "GET";
        if !get && req.method != "PUT" {
            return Err(No::Http);
        }
        // the members every device answers whether it is connected or not
        match (member, get) {
            ("connected", true) => return Ok(json!(!self.lock().clients.is_empty())),
            ("connected", false) => {
                let on = boolean(req, "Connected")?;
                if on && self.guider.call("scope_get_status", Value::Null).is_err() {
                    return error(NOT_CONNECTED, "the guider does not answer");
                }
                let who = client(req);
                if on {
                    self.lock().clients.insert(who);
                } else {
                    let _ops = self.ops();
                    let mover = {
                        let mut s = self.lock();
                        s.clients.remove(&who);
                        // the next client to come finds no target set (ASCOM)
                        if s.clients.is_empty() {
                            s.target = [None, None];
                        }
                        s.mover == who
                    };
                    if mover {
                        self.stop_axes();
                    }
                }
                return Ok(Value::Null);
            }
            ("name", true) => return Ok(json!("Seestar S50")),
            ("description", true) => return Ok(json!("Seestar S50 mount, Freestar")),
            ("driverinfo", true) => return Ok(json!("freestar-alpaca")),
            ("driverversion", true) => return Ok(json!(env!("CARGO_PKG_VERSION"))),
            ("interfaceversion", true) => return Ok(json!(3)),
            ("supportedactions", true) => return Ok(json!([])),
            ("action", false) => return error(ACTION_NOT_IMPLEMENTED, "no actions"),
            ("commandblind" | "commandbool" | "commandstring", false) => return error(NOT_IMPLEMENTED, "not implemented"),
            _ => {}
        }
        if self.lock().clients.is_empty() {
            return error(NOT_CONNECTED, "not connected");
        }
        if get {
            self.get(member, req)
        } else {
            self.put(member, req)
        }
    }
}

impl Device for Arc<Telescope> {
    fn handle(&self, member: &str, req: &Request) -> Result<Reply, u16> {
        {
            let mut s = self.lock();
            if s.rate == [0.0, 0.0] || s.mover == client(req) {
                s.last_request = Some(Instant::now());
            }
        }
        match self.member(member, req) {
            Ok(v) => Ok(Ok(v)),
            Err(No::Alpaca(e)) => Ok(Err(e)),
            Err(No::Http) => Err(400),
        }
    }

    fn stop_motion(&self) {
        let _ops = self.ops();
        let ours = {
            let mut s = self.lock();
            s.off = true;
            s.ours.take().is_some_and(|until| until > Instant::now()) || s.rate != [0.0, 0.0]
        };
        self.stop_axes();
        // ends a slew and, in the guider, a pulse; the app's own motion is left alone
        if ours {
            let _ = self.guider.call("scope_abort_slew", Value::Null);
        }
    }

    fn allow_motion(&self) {
        self.lock().off = false;
    }
}
