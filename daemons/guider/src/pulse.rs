// SPDX-License-Identifier: GPL-3.0-or-later
//! Pulse guiding on 4400 (`scope_pulse_guide`): a new capability for an Alpaca client's `PulseGuide`, not a stock guider method.
//!
//! The mount's own `:Mg` does nothing, and it does not add a slow move, or a wedge-mode RA move, to tracking
//! (`docs/validation/pulse-guide-on-unit.md`). So a pulse is turned into the sky movement it asks for, and each motor is run at a
//! rate that does add cleanly, for as long as that movement takes:
//! - wedge, declination: the guide rate; wedge, east: `e` at `1 - g`; west: `e` at `2 + g` (the RA motor never reverses);
//! - alt-az: 2x sidereal either way, the movement split between the two motors by the caller.
//!
//! Every move is a timed one with a second or more to spare, ended by `:Qe#` / `:Qn#`: if the guider dies, the mount stops by itself.
#![allow(clippy::needless_range_loop)] // the motor number picks the stop command and the run alike
use crate::axis::SIDEREAL_DEG_S;
use crate::mount::{Mount, MountError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The rate that adds to tracking in alt-az, in multiples of sidereal.
pub const ALTAZ_X: f64 = 2.0;
/// Between stopping a motor and giving it another rate: the mount ignores a rate sent during a move.
pub(crate) const SETTLE: Duration = Duration::from_millis(200);
/// The longest `:MT` the mount obeys, seconds: 12 and 20 moved nothing on the unit. A longer run is re-sent a second before it ends.
const MAX_TIMED: u64 = 10;
/// The most a motor can have pending, seconds: pulses the same way add up, and a client that only ever sends them must not run it on.
const MAX_PENDING: f64 = 99.0;

/// Sky movement in degrees of each motor: the base (RA in the wedge, azimuth in alt-az) and the arm (declination, altitude).
/// In the wedge the base value is in RA, positive east.
#[derive(Clone, Copy)]
pub struct Movement {
    pub motors: [f64; 2],
    /// The sky directions the pulse was in (RA, declination), for `scope_get_pulse_guiding`.
    pub sky: [bool; 2],
}

struct Run {
    /// Degrees per second of sky movement, signed.
    speed: f64,
    command: (String, char),
    end: Instant,
    /// When the next `:MT` is due; not before `end` when the one in the mount covers the rest.
    again: Instant,
}

#[derive(Default)]
struct State {
    motors: [Option<Run>; 2],
    /// Until when each sky direction (RA, declination) is moving.
    sky: [Option<Instant>; 2],
    thread: bool,
    /// When each motor was last told to stop: it takes no new rate until `SETTLE` later.
    stopped: [Option<Instant>; 2],
    /// Counts `stop()`: a pulse asked for before one does not start after it.
    epoch: u64,
}

pub struct Pulser {
    mount: Arc<Mount>,
    state: Mutex<State>,
    wake: Condvar,
}

const STOP: [&str; 2] = [":Qe#", ":Qn#"];

/// The rate command, the move letter and the signed speed (degrees per second of sky movement) for motor `a` to move `amount` degrees.
fn command(a: usize, amount: f64, rate: f64, wedge: bool) -> (String, char, f64) {
    let (which, plus, minus) = [('r', 'e', 'w'), ('d', 'n', 's')][a];
    let east = amount > 0.0;
    let (x, letter, sky) = match (wedge, a) {
        (true, 0) => (if east { 1.0 - rate } else { 2.0 + rate }, 'e', rate),
        (true, _) => (rate, if east { plus } else { minus }, rate),
        (false, _) => (ALTAZ_X, if east { plus } else { minus }, ALTAZ_X),
    };
    (format!(":Rv{which}{x:.2}#"), letter, (sky * SIDEREAL_DEG_S).copysign(amount))
}

impl Pulser {
    pub fn new(mount: Arc<Mount>) -> Arc<Pulser> {
        Arc::new(Pulser { mount, state: Mutex::new(State::default()), wake: Condvar::new() })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// True while any motor is still moving for a pulse.
    pub fn active(&self) -> bool {
        self.lock().motors.iter().any(Option::is_some)
    }

    /// (RA, declination) still guiding.
    pub fn guiding(&self) -> (bool, bool) {
        let s = self.lock();
        let on = |i: usize| s.motors.iter().any(Option::is_some) && s.sky[i].is_some_and(|t| t > Instant::now());
        (on(0), on(1))
    }

    /// Taken before the checks for a pulse, and handed to `start`.
    pub fn epoch(&self) -> u64 {
        self.lock().epoch
    }

    /// Add `m` to what each motor still has to move, at guide rate `rate` (multiples of sidereal). `Ok(false)`: stopped since `epoch`.
    pub fn start(self: &Arc<Self>, m: Movement, rate: f64, wedge: bool, epoch: u64) -> Result<bool, MountError> {
        let mut s = self.lock();
        if s.epoch != epoch {
            return Ok(false);
        }
        let mut latest = None;
        let sent = (|| -> Result<(), MountError> {
        for a in 0..2 {
            if m.motors[a] == 0.0 {
                continue;
            }
            let now = Instant::now();
            let left = s.motors[a].as_ref().map_or(0.0, |r| r.speed * r.end.saturating_duration_since(now).as_secs_f64());
            // the wedge's RA motor runs one way at two rates: an opposite pulse replaces what is pending, it does not cancel part of it
            let replaces = wedge && a == 0 && left * m.motors[a] < 0.0;
            let amount = if replaces { m.motors[a] } else { left + m.motors[a] };
            let (rate_command, letter, speed) = command(a, amount, rate, wedge);
            let new = (rate_command, letter);
            if let Some(run) = &s.motors[a] {
                if run.command != new || amount == 0.0 {
                    self.mount.send_only(STOP[a])?;
                    s.motors[a] = None;
                    s.stopped[a] = Some(Instant::now());
                }
            }
            if amount == 0.0 {
                continue;
            }
            let time = Duration::from_secs_f64((amount.abs() / speed.abs()).min(MAX_PENDING));
            if s.motors[a].is_none() {
                if let Some(t) = s.stopped[a] {
                    std::thread::sleep(SETTLE.saturating_sub(t.elapsed()));
                }
                self.mount.send_only(&new.0)?;
            }
            let end = Instant::now() + time;
            let again = self.timed_move(new.1, time)?;
            s.motors[a] = Some(Run { speed, command: new, end, again });
            latest = latest.max(Some(end));
        }
            Ok(())
        })();
        if let Err(e) = sent {
            drop(s);
            self.stop(); // a motor already started would stay marked as moving, with nothing to end it
            return Err(e);
        }
        for i in 0..2 {
            if m.sky[i] {
                s.sky[i] = latest;
            }
        }
        if !s.thread && s.motors.iter().any(Option::is_some) {
            let me = self.clone();
            s.thread = std::thread::Builder::new().name("pulse".into()).spawn(move || me.run()).is_ok();
            if !s.thread {
                drop(s);
                self.stop(); // nothing would end the move on time
                return Err(MountError::Device(0));
            }
        }
        self.wake.notify_all();
        Ok(true)
    }

    /// A `:MT` for `left` or as much of it as the mount takes, and when the next one is due.
    fn timed_move(&self, letter: char, left: Duration) -> Result<Instant, MountError> {
        let seconds = (left.as_secs_f64().ceil() as u64 + 1).min(MAX_TIMED);
        self.mount.send_only(&format!(":MT{letter}{seconds:02}#"))?;
        Ok(Instant::now() + Duration::from_secs(seconds - 1))
    }

    /// End each motor's move at its time.
    fn run(self: Arc<Self>) {
        let mut s = self.lock();
        loop {
            let Some(next) = s.motors.iter().flatten().map(|r| r.end.min(r.again)).min() else {
                s.thread = false;
                return;
            };
            let wait = next.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                s = self.wake.wait_timeout(s, wait).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            }
            for a in 0..2 {
                if s.motors[a].as_ref().is_some_and(|r| r.end <= Instant::now()) {
                    let _ = self.mount.send_only(STOP[a]); // the timed move ends it anyway
                    s.motors[a] = None;
                    s.stopped[a] = Some(Instant::now());
                } else if let Some(run) = s.motors[a].as_mut().filter(|r| r.again <= Instant::now()) {
                    let left = run.end.saturating_duration_since(Instant::now());
                    // a failed re-send lets the mount stop early by itself
                    run.again = self.timed_move(run.command.1, left).unwrap_or(run.end);
                }
            }
        }
    }

    /// Stop every pulse now; true if one was moving.
    pub fn stop(&self) -> bool {
        let mut s = self.lock();
        s.epoch += 1;
        let mut moving = false;
        for a in 0..2 {
            if s.motors[a].take().is_some() {
                let _ = self.mount.send_only(STOP[a]);
                s.stopped[a] = Some(Instant::now());
                moving = true;
            }
        }
        s.sky = [None, None];
        self.wake.notify_all();
        moving
    }
}

#[cfg(test)]
#[path = "pulse_tests.rs"]
mod tests;
