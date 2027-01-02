// SPDX-License-Identifier: GPL-3.0-or-later
//! The mount, asked of the guider daemon on its own port: what a goto needs of it.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);
/// A fine move is answered when it is over, and one of 16 units east on a wedge takes 18 s (the motor slows, never reverses).
const FINE_MOVE_TIMEOUT: Duration = Duration::from_secs(30);
const ID: u64 = 9_000_002;
/// How long an aborted slew may take to be over: the mount then clears backlash (about ten seconds on the unit) and ignores what it
/// is sent meanwhile.
pub(crate) const IDLE_LIMIT: Duration = Duration::from_secs(30);
const PARK_TRIES: u32 = 20;
#[cfg(not(test))]
const PARK_GAP: Duration = Duration::from_secs(1);
#[cfg(test)]
const PARK_GAP: Duration = Duration::from_millis(10);
const ABORT_TRIES: u32 = 3;
const ABORT_GAP: Duration = Duration::from_millis(300);
const POLL: Duration = Duration::from_millis(200);
/// How long a slew may take (the guider's own watch gives up then too).
pub(crate) const SLEW_LIMIT: Duration = Duration::from_secs(120);

/// How a wait for the slew ended.
#[derive(Debug, PartialEq)]
pub(crate) enum Slew {
    Done,
    Canceled,
    TooLong,
}

#[derive(Clone, Copy)]
pub(crate) struct Mount(pub(crate) SocketAddr, pub(crate) Duration);

impl Mount {
    /// One request on a connection of its own: the result, or the guider's code (207 when it cannot be asked).
    fn call(&self, method: &str, params: Value) -> Result<Value, i64> {
        self.call_within(method, params, TIMEOUT)
    }

    fn call_within(&self, method: &str, params: Value, limit: Duration) -> Result<Value, i64> {
        let ask = || -> Option<Value> {
            let mut s = TcpStream::connect_timeout(&self.0, TIMEOUT).ok()?;
            s.set_read_timeout(Some(limit)).ok()?;
            s.set_write_timeout(Some(TIMEOUT)).ok()?;
            write!(s, "{}\r\n", json!({"id": ID, "method": method, "params": params})).ok()?;
            let end = Instant::now() + limit;
            let mut r = BufReader::new(s.take(1 << 20));
            let mut line = String::new();
            while Instant::now() < end {
                line.clear();
                if r.read_line(&mut line).ok()? == 0 {
                    break;
                }
                // events share the connection: the reply is the line with our id
                if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                    if v["id"] == ID {
                        return Some(v);
                    }
                }
            }
            None
        };
        let reply = ask().ok_or(207i64)?;
        match reply["code"].as_i64() {
            Some(0) => Ok(reply["result"].clone()),
            code => Err(code.unwrap_or(207)),
        }
    }

    pub(crate) fn goto(&self, ra_hours: f64, dec: f64) -> Result<(), i64> {
        self.call("scope_goto", json!({"ra": ra_hours, "dec": dec})).map(|_| ())
    }

    pub(crate) fn sync(&self, ra_hours: f64, dec: f64) -> Result<(), i64> {
        self.call("scope_sync", json!({"ra": ra_hours, "dec": dec})).map(|_| ())
    }

    /// A turn of the RA axis alone by about `degree` degrees (positive moves east), as the stock imager moves between the points of
    /// polar alignment: no goto, so no flip at the meridian.
    pub(crate) fn move_by_angle(&self, degree: i64) -> Result<(), i64> {
        self.call("scope_move_left_by_angle", json!({"degree": degree})).map(|_| ())
    }

    /// Whether the mount is on a wedge (equatorial mode).
    pub(crate) fn equatorial(&self) -> bool {
        self.mode() == Some(true)
    }

    /// `None` when the guider cannot say (no mount).
    pub(crate) fn mode(&self) -> Option<bool> {
        match self.call("scope_get_mode", json!({})).ok()?.as_str()? {
            "eq" => Some(true),
            "alt_az" => Some(false),
            _ => None,
        }
    }

    pub(crate) fn is_tracking(&self) -> Option<bool> {
        self.call("scope_get_track_state", json!({})).ok()?.as_bool()
    }

    pub(crate) fn tracking(&self, on: bool) -> Result<(), i64> {
        self.call("scope_set_track_state", json!(on)).map(|_| ())
    }

    /// A short timed step of the mount, the way the imager dithers: `speed` is the guider's x and y of `scope_fine_move`.
    pub(crate) fn fine_move(&self, speed: [f64; 2]) -> Result<(), i64> {
        self.call_within("scope_fine_move", json!({"speed": speed, "dur_sec": 1}), FINE_MOVE_TIMEOUT).map(|_| ())
    }

    /// A guide pulse (`scope_pulse_guide`): `direction` for `ms` at `rate` times sidereal.
    pub(crate) fn pulse(&self, direction: &str, ms: u64, rate: f64) -> Result<(), i64> {
        self.call("scope_pulse_guide", json!({"direction": direction, "ms": ms, "rate": rate})).map(|_| ())
    }

    /// Where the mount says it points: right ascension in hours and declination in degrees.
    pub(crate) fn position(&self) -> Option<(f64, f64)> {
        let v = self.list("scope_get_ra_dec")?;
        Some((v.get(0)?.as_f64()?, v.get(1)?.as_f64()?))
    }

    /// The altitude in degrees (`scope_get_horiz_coord` answers altitude then azimuth; only the altitude is taken).
    pub(crate) fn altitude(&self) -> Option<f64> {
        self.list("scope_get_horiz_coord")?.get(0)?.as_f64()
    }

    /// A getter's answer as a list: the guider sends some as a JSON array and some as text of one.
    fn list(&self, method: &str) -> Option<Value> {
        let v = self.call(method, json!({})).ok()?;
        if let Value::String(s) = &v { serde_json::from_str(s).ok() } else { Some(v) }
    }

    /// Parks the arm and waits for it to stop. The guider refuses while the mount is still clearing an abort (some 10 s), so it is asked
    /// again; a park still refused then is left to the app to see.
    pub(crate) fn park(&self) {
        for _ in 0..PARK_TRIES {
            if self.call("scope_park", json!({})).is_ok() {
                self.wait_idle(SLEW_LIMIT, &|| false);
                return;
            }
            std::thread::sleep(PARK_GAP);
        }
        eprintln!("freestar-front: the guider refused to park");
    }

    /// Asks for the slew to stop, again if the guider refuses: nothing else stops it.
    pub(crate) fn abort(&self) {
        for attempt in 0..ABORT_TRIES {
            if self.call("scope_abort_slew", json!({})).is_ok() {
                return;
            }
            if attempt + 1 < ABORT_TRIES {
                std::thread::sleep(ABORT_GAP);
            }
        }
        crate::warn_once("abort-slew", "the guider did not take scope_abort_slew");
    }

    /// Waits for the mount to stop moving, asking `canceled` between looks.
    pub(crate) fn wait_idle(&self, limit: Duration, canceled: &dyn Fn() -> bool) -> Slew {
        self.wait_idle_watched(limit, canceled, &|| {})
    }

    /// As `wait_idle`; `moving` is called at each look that finds the mount still moving.
    pub(crate) fn wait_idle_watched(&self, limit: Duration, canceled: &dyn Fn() -> bool, moving: &dyn Fn()) -> Slew {
        let end = Instant::now() + limit;
        loop {
            if canceled() {
                return Slew::Canceled;
            }
            if self.call("scope_is_moving", json!({})).is_ok_and(|v| v == "none") {
                return Slew::Done;
            }
            moving();
            if Instant::now() >= end {
                return Slew::TooLong;
            }
            std::thread::sleep(POLL);
        }
    }
}
