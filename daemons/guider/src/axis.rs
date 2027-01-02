// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-axis constant rates ("move axis") on 4400: a new capability, not a stock guider method. A client such as an ASCOM
//! Alpaca `MoveAxis` layer, a satellite tracker or a jog control sets a rate in degrees per second on the base (axis 0)
//! or the arm (axis 1) and the guider keeps it going, instead of the client re-sending timed moves itself.
//!
//! Mount commands: only the shapes `scope_fine_move` already sends, per axis a rate `:Rvr<x>#` (base) / `:Rvd<x>#` (arm)
//! in multiples of sidereal and a timed move `:MT<e|w|n|s><ss>#`, with `:Qe#` / `:Qn#` to stop one axis. The direction
//! letters follow `scope_fine_move`: a positive base rate is `e`, a positive arm rate is `n`.
//!
//! Guards (a rate is refused, or stopped while running):
//! - exclusive with the guider's other motion, both ways (see `Guider::motion_busy` and the callers of `Drive::active`);
//! - never near the Sun: the pointing is checked with the same test as `scope_goto`, before a rate starts and on every
//!   re-send;
//! - never down below the horizon: at altitude 0 or less a downward arm rate stops, and on a wedge any rate does;
//! - a lease: a rate lapses unless its client renews it (sends `scope_axis_rate` again) within `RENEW`; it also stops
//!   when the client's connection closes;
//! - the mount stops by itself within 2 s if the guider dies, since every timed move is 2 s.
use crate::mount::Mount;
use crate::server::Failure;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Sidereal rate in degrees per second (15.041 arcsec/s).
pub const SIDEREAL_DEG_S: f64 = 15.041_067 / 3600.0;
/// Rates allowed, in multiples of sidereal. The base was seen to stall above about 400x.
pub const MIN_X: f64 = 1.0;
pub const MAX_X: f64 = 400.0;
/// A rate not renewed within this time lapses.
pub const RENEW: Duration = Duration::from_secs(10);
/// Each re-send is a timed move of this many seconds, so the mount stops on its own if the guider stops sending.
const MOVE_SECS: u32 = 2;

pub type Clock = Box<dyn Fn() -> f64 + Send + Sync>;

#[derive(Default)]
struct State {
    /// Commanded rate per axis, degrees per second.
    rate: [f64; 2],
    /// The connection that set a non-zero rate; only it may change the rates while they are non-zero.
    owner: Option<u64>,
    /// When the owner last set or renewed a rate.
    renewed: Option<Instant>,
    /// Why the last rate stopped by itself (sun, horizon, lapsed, mount), cleared by the next accepted rate.
    stopped: Option<&'static str>,
    thread: bool,
}

/// D106: on a tracking wedge a `:MT` on the RA motor replaces tracking: `e` at x runs it at x-1 times sidereal (1 is tracking), `w`
/// at -(x+1), or -x below 1. This is the command whose motor rate is `1 + rate`, so the sky moves at `rate` as with tracking off.
/// A motor rate of -1 to -2 cannot be commanded; the nearest is sent.
fn replacing_tracking(rate: f64) -> (f64, char) {
    if rate >= -1.0 {
        ((2.0 + rate).min(MAX_X), 'e')
    } else if rate > -2.0 {
        (-1.0 - rate, 'w')
    } else {
        ((-2.0 - rate).max(1.0), 'w')
    }
}

pub struct Drive {
    mount: Arc<Mount>,
    state: Mutex<State>,
    /// Orders what goes to the mount against the stops: a send checks its rate is still the one in force and writes while holding
    /// this, and a stop takes it first, so no rate command can follow a stop (review R07). Never taken while `state` is held.
    io: Mutex<()>,
    wake: Condvar,
    /// The base was started on a tracking wedge (read when it starts, not while it moves).
    ra_replaces_tracking: AtomicBool,
    period: Duration,
    renew: Duration,
    now: Clock,
}

fn range() -> (f64, f64) {
    (MIN_X * SIDEREAL_DEG_S, MAX_X * SIDEREAL_DEG_S)
}

impl Drive {
    pub fn new(mount: Arc<Mount>, now: Clock) -> Arc<Drive> {
        Arc::new(Drive { mount, state: Mutex::new(State::default()), io: Mutex::new(()), wake: Condvar::new(), ra_replaces_tracking: AtomicBool::new(false), period: Duration::from_secs(1), renew: RENEW, now })
    }

    /// Shorter re-send period and lease, for tests.
    pub fn with_timing(mount: Arc<Mount>, now: Clock, period: Duration, renew: Duration) -> Arc<Drive> {
        Arc::new(Drive { mount, state: Mutex::new(State::default()), io: Mutex::new(()), wake: Condvar::new(), ra_replaces_tracking: AtomicBool::new(false), period, renew, now })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// True while any axis has a non-zero rate: the guider's other motions are refused meanwhile.
    pub fn active(&self) -> bool {
        let s = self.lock();
        s.rate[0] != 0.0 || s.rate[1] != 0.0
    }

    /// `scope_get_axis_rates`: `{"axes":[{"min":..,"max":..},{"min":..,"max":..}],"renew_sec":..}` (degrees per second).
    pub fn axis_rates_json(&self) -> String {
        let (lo, hi) = range();
        let one = format!("{{\"min\":{lo:.8},\"max\":{hi:.6}}}");
        format!("{{\"axes\":[{one},{one}],\"renew_sec\":{}}}", self.renew.as_secs_f64())
    }

    /// The pointing is near the Sun, or a rate could take it below the horizon: the reason, or `None`. In alt-az only a downward
    /// arm rate `arm` can; on a wedge (status `G`) neither axis is the altitude, so any rate is stopped down there.
    fn guard(&self, arm: f64) -> Result<Option<&'static str>, Failure> {
        let (ra, dec) = self.mount.equ_coord().map_err(|e| e.failure())?;
        let now = (self.now)();
        if now < crate::methods::MIN_PLAUSIBLE_UNIX {
            return Ok(Some("the clock is not set")); // the Sun cannot be placed (review R18)
        }
        if freestar_sun::near_sun(ra, dec, now) {
            return Ok(Some("too close to the sun"));
        }
        if arm < 0.0 || self.mount.status().map_err(|e| e.failure())?.contains('G') {
            let (alt, _) = self.mount.horiz_coord().map_err(|e| e.failure())?;
            if alt <= 0.0 {
                return Ok(Some("below horizon"));
            }
        }
        Ok(None)
    }

    /// `scope_axis_rate {axis, rate}`: set one axis, leave the other as it is; rate 0 stops that axis. Sending the same
    /// rate again renews the lease. The caller has already checked that no other motion is running.
    pub fn set_rate(self: &Arc<Self>, conn: u64, axis: usize, rate: f64) -> Result<(), Failure> {
        if axis > 1 {
            return Err((209, "invalid value".into()));
        }
        if !rate.is_finite() {
            return Err((108, "expected float param".into()));
        }
        let (lo, hi) = range();
        if rate != 0.0 && (rate.abs() < lo * 0.999_999 || rate.abs() > hi * 1.000_001) {
            return Err((204, "out of limit".into()));
        }
        let mut new = self.lock().rate;
        new[axis] = rate;
        let moving = new[0] != 0.0 || new[1] != 0.0;
        if moving {
            if let Some(why) = self.guard(new[1])? {
                return Err(if why == "below horizon" { (270, why.into()) } else { (207, why.into()) });
            }
        }
        // the rate counts as running from here, before the commands go out: `active()` is what a goto, a park or a move asks, and a
        // goto that began while the commands were being sent would otherwise be let through and then fought by the re-sends
        let (old, before, moving) = {
            let mut s = self.lock();
            if s.owner.is_some_and(|o| o != conn) && (s.rate[0] != 0.0 || s.rate[1] != 0.0) {
                return Err((207, "axis rates are held by another connection".into()));
            }
            let before = (s.owner, s.renewed, s.stopped);
            let old = s.rate;
            new[1 - axis] = old[1 - axis];
            let moving = new[0] != 0.0 || new[1] != 0.0;
            s.rate = new;
            s.stopped = None;
            s.owner = if moving { Some(conn) } else { None };
            s.renewed = if moving { Some(Instant::now()) } else { None };
            (old, before, moving)
        };
        let sent = {
            let _io = self.io.lock().unwrap_or_else(|e| e.into_inner());
            if self.lock().rate == new {
                if old[0] == 0.0 && new[0] != 0.0 {
                    let tracking_wedge = self.mount.status().is_ok_and(|s| s.contains('G') && !s.contains('n'));
                    self.ra_replaces_tracking.store(tracking_wedge, Ordering::SeqCst);
                }
                self.send(new, old)
            } else {
                Err((207, "stopped".to_string())) // an abort came in first: nothing may follow it
            }
        };
        if let Err(e) = sent {
            // the mount did not take it: put back what was in force (a rate that came from an abort in the meantime stays gone)
            let mut s = self.lock();
            if s.rate == new {
                s.rate = old;
                (s.owner, s.renewed, s.stopped) = before;
            }
            return Err(e);
        }
        let mut s = self.lock();
        if moving && !s.thread {
            s.thread = true;
            drop(s);
            let me = self.clone();
            if std::thread::Builder::new().name("axis-rate".into()).spawn(move || me.keepalive()).is_err() {
                self.lock().thread = false;
                self.stop_all(None);
                return Err((207, "fail to operate".into()));
            }
        } else {
            drop(s);
        }
        self.wake.notify_all();
        Ok(())
    }

    /// Refresh the lease of the rate `conn` holds on `axis`, only if it is still `rate`.
    pub fn renew(&self, conn: u64, axis: usize, rate: f64) -> Result<(), Failure> {
        let mut s = self.lock();
        if rate == 0.0 || s.owner != Some(conn) || (s.rate[axis] - rate).abs() > 1e-12 {
            return Err((207, "that rate is not running".into()));
        }
        s.renewed = Some(Instant::now());
        Ok(())
    }

    /// The commands for rates `r`; `old` is what was in force: an axis that has gone to zero or changed its rate is stopped.
    fn send(&self, r: [f64; 2], old: [f64; 2]) -> Result<(), Failure> {
        for (a, (letter, plus, minus, stop)) in [('r', 'e', 'w', ":Qe#"), ('d', 'n', 's', ":Qn#")].into_iter().enumerate() {
            if r[a] == 0.0 {
                if old[a] != 0.0 {
                    self.mount.send_only(stop).map_err(|e| e.failure())?;
                    self.settle(r);
                }
                continue;
            }
            let mut x = (r[a].abs() / SIDEREAL_DEG_S).clamp(MIN_X, MAX_X);
            let mut dir = if r[a] > 0.0 { plus } else { minus };
            if a == 0 && self.ra_replaces_tracking.load(Ordering::SeqCst) {
                (x, dir) = replacing_tracking(x.copysign(r[a]));
            }
            // D92: while a timed move runs the mount ignores a new rate, and one of ours always runs: a changed rate stops the axis first
            if old[a] != 0.0 && old[a] != r[a] {
                self.mount.send_only(stop).map_err(|e| e.failure())?;
                std::thread::sleep(crate::pulse::SETTLE); // a rate sent right after a stop is lost
            }
            self.mount.send_only(&format!(":Rv{letter}{x:.2}#")).map_err(|e| e.failure())?;
            self.mount.send_only(&format!(":MT{dir}{MOVE_SECS:02}#")).map_err(|e| e.failure())?;
        }
        Ok(())
    }

    /// Once no rate is left and tracking is off, `:Q#` as well: after tracking has been on, `:Qn#` / `:Qe#` alone leave the mount
    /// reporting a move, refusing `:Te#` (seen on the unit, `docs/validation/alpaca-on-unit.md`). Not sent while it tracks.
    fn settle(&self, left: [f64; 2]) {
        if left == [0.0, 0.0] && self.mount.status().is_ok_and(|s| s.contains('n')) {
            let _ = self.mount.send_only(":Q#");
        }
    }

    /// Re-send every period while a rate runs; stop on a lapsed lease, the Sun, the horizon or a mount error.
    fn keepalive(self: Arc<Self>) {
        loop {
            let (r, lapsed) = {
                let s = self.lock();
                let (mut s, _) = self.wake.wait_timeout(s, self.period).unwrap_or_else(|e| e.into_inner());
                if s.rate[0] == 0.0 && s.rate[1] == 0.0 {
                    s.thread = false;
                    return;
                }
                (s.rate, s.renewed.is_none_or(|t| t.elapsed() > self.renew))
            };
            let why = if lapsed {
                Some("lapsed")
            } else {
                match self.guard(r[1]) {
                    Ok(Some(w)) => Some(w),
                    Ok(None) => {
                        // the guard took several exchanges: a stop that came meanwhile has cleared the rate, and the send must not undo it
                        let _io = self.io.lock().unwrap_or_else(|e| e.into_inner());
                        if self.lock().rate == r {
                            self.send(r, r).err().map(|_| "mount")
                        } else {
                            None
                        }
                    }
                    Err(_) => Some("mount"),
                }
            };
            if let Some(w) = why {
                self.stop_all(Some(w));
            }
        }
    }

    /// Stop both axes now (abort, owner gone, a guard tripped).
    pub fn stop_all(&self, why: Option<&'static str>) {
        let _io = self.io.lock().unwrap_or_else(|e| e.into_inner());
        let old = {
            let mut s = self.lock();
            let old = s.rate;
            s.rate = [0.0, 0.0];
            s.owner = None;
            s.renewed = None;
            if why.is_some() {
                s.stopped = why;
            }
            old
        };
        self.wake.notify_all();
        if old[0] != 0.0 {
            let _ = self.mount.send_only(":Qe#");
        }
        if old[1] != 0.0 {
            let _ = self.mount.send_only(":Qn#");
        }
        if old != [0.0, 0.0] {
            self.settle([0.0, 0.0]);
        }
    }

    /// The connection `conn` closed: if it held the rates, stop.
    pub fn released(&self, conn: u64) {
        let held = {
            let s = self.lock();
            s.owner == Some(conn) && (s.rate[0] != 0.0 || s.rate[1] != 0.0)
        };
        if held {
            self.stop_all(Some("client closed"));
        }
    }

    /// `:Q#` was sent (abort): it stops every axis, so forget the rates without sending more.
    pub fn forget(&self) {
        let _io = self.io.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = self.lock();
        s.rate = [0.0, 0.0];
        s.owner = None;
        s.renewed = None;
        drop(s);
        self.wake.notify_all();
    }

    /// The commanded rates and why the last rate stopped by itself, if it did.
    pub fn commanded(&self) -> ([f64; 2], Option<&'static str>) {
        let s = self.lock();
        (s.rate, s.stopped)
    }

    /// `scope_get_status`: one snapshot for pollers (`:GU#`, altitude and azimuth, RA and Dec, commanded rates).
    pub fn status_json(&self) -> Result<String, Failure> {
        let (rate, stopped) = self.commanded();
        let status = self.mount.status().map_err(|e| e.failure())?;
        let (alt, az) = self.mount.horiz_coord().map_err(|e| e.failure())?;
        let (ra, dec) = self.mount.equ_coord().map_err(|e| e.failure())?;
        Ok(format!(
            "{{\"status\":\"{}\",\"alt\":{alt:.6},\"az\":{az:.6},\"ra\":{ra:.6},\"dec\":{dec:.6},\"rates\":[{:.8},{:.8}],\"stopped\":{}}}",
            status.replace(['"', '\\'], ""),
            rate[0],
            rate[1],
            stopped.map(|w| format!("\"{w}\"")).unwrap_or_else(|| "null".into())
        ))
    }
}

#[cfg(test)]
#[path = "axis_tests.rs"]
mod tests;
