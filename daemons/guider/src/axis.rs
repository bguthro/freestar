// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-axis velocity ("move axis") for the 4400 server: constant rates per axis in degrees per second, kept alive by
//! the guider itself, so a client (an ASCOM Alpaca `MoveAxis`, a satellite tracker, a jog control) needs one request
//! to start, one to change and one to stop.
//!
//! Not a stock guider method: these are Freestar additions (`scope_axis_rate`, `scope_get_axis_rates`,
//! `scope_get_soft_limits`, `scope_set_soft_limits`, `scope_reset_soft_limits`, `scope_get_status`,
//! `scope_z_command`). Two mount paths:
//!
//! - **open**: an open replacement for the mount's ESP32 motor firmware (in development, not part of Freestar) that
//!   answers `:ZV#` with `openmount-<ver>`. It has a velocity mode (`:ZM<r1>,<r2>#`, counts per second, `1`/`0`/`e<N>#`), a host-silence watchdog (`:ZWD<ms>#`), capabilities (`:ZQ#`), soft limits
//!   (`:ZL`, tighten-only) and a position/rate read (`:ZPG#`), as that firmware documents them.
//! - **stock**: anything else. Per-axis rate `:Rvr<x>#` (base) / `:Rvd<x>#` (arm) in multiples of sidereal, then a timed
//!   move `:MT<e|w|n|s><ss>#`, re-sent while the rate holds (the shapes observed from the stock guider; neither
//!   command answers). No soft-limit command.
//!
//! Safety: the keep-alive runs only while some axis has a non-zero rate; the owner connection closing stops both axes;
//! the open path's watchdog is set to 2 s so a dead guider stops the mount, and the stock path's timed move is 2 s.
use crate::mount::{Mount, MountError};
use crate::server::Failure;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Sidereal rate in degrees per second (15.041 arcsec/s).
pub const SIDEREAL_DEG_S: f64 = 15.041_067 / 3600.0;
/// The stock path's ceiling, in multiples of sidereal: the base was seen to stall above about 400x.
pub const STOCK_MAX_X: f64 = 400.0;
/// The open firmware's host-silence watchdog the guider sets, in ms.
pub const OPEN_WATCHDOG_MS: u32 = 2000;

#[derive(Clone, Debug, PartialEq)]
pub enum Path {
    Open { cpd: [f64; 2], vmax: [i64; 2] },
    Stock,
}

impl Path {
    pub fn name(&self) -> &'static str {
        match self {
            Path::Open { .. } => "openmount",
            Path::Stock => "stock",
        }
    }
    /// (min, max) in degrees per second for `axis`.
    pub fn range(&self, axis: usize) -> (f64, f64) {
        match self {
            Path::Open { cpd, vmax } => (1.0 / cpd[axis], vmax[axis] as f64 / cpd[axis]),
            Path::Stock => (SIDEREAL_DEG_S, STOCK_MAX_X * SIDEREAL_DEG_S),
        }
    }
}

#[derive(Default)]
struct State {
    path: Option<Path>,
    /// Commanded rate per axis, degrees per second (axis 0 = base, axis 1 = arm).
    rate: [f64; 2],
    /// The connection that set a non-zero rate; only it may change the rates while they are non-zero.
    owner: Option<u64>,
    /// A fault the mount reported while moving (`e<N>` from `:ZM`), cleared by the next accepted rate.
    fault: Option<u32>,
    thread: bool,
    /// The connection that opened a table (`:ZTB`) on the open firmware; only it may send table-changing verbs.
    table_owner: Option<u64>,
}

/// Open-firmware verbs a client may pass through `scope_z_command` (table mode, clock, corrections and reads).
/// Not passed: `:ZM` (use `scope_axis_rate`), `:ZWD` (the guider owns the watchdog), `:ZB`/`:ZR` (restart or boot slot),
/// `:ZLR` (use `scope_reset_soft_limits`).
pub const Z_READS: &[&str] = &["ZQ", "ZCG", "ZTS", "ZOG", "ZPG", "ZWO", "ZOW"];
pub const Z_WRITES: &[&str] = &["ZCS", "ZCA", "ZCR", "ZTB", "ZTP", "ZTR", "ZTF", "ZTE", "ZO"];

pub struct Drive {
    mount: Arc<Mount>,
    state: Mutex<State>,
    wake: Condvar,
    open_period: Duration,
    stock_period: Duration,
}

/// Parse `key=value;key=value#`-style text (the `#` already stripped) into pairs.
fn pairs(s: &str) -> Vec<(&str, &str)> {
    s.split(';').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.trim(), v.trim())).collect()
}

fn get<'a>(p: &'a [(&str, &str)], k: &str) -> Option<&'a str> {
    p.iter().find(|(kk, _)| *kk == k).map(|(_, v)| *v)
}

fn mount_fail(e: MountError) -> Failure {
    e.failure()
}

impl Drive {
    pub fn new(mount: Arc<Mount>) -> Arc<Drive> {
        Arc::new(Drive { mount, state: Mutex::new(State::default()), wake: Condvar::new(), open_period: Duration::from_millis(500), stock_period: Duration::from_millis(1000) })
    }

    /// Shorter keep-alive periods, for tests.
    pub fn with_periods(mount: Arc<Mount>, open: Duration, stock: Duration) -> Arc<Drive> {
        Arc::new(Drive { mount, state: Mutex::new(State::default()), wake: Condvar::new(), open_period: open, stock_period: stock })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Find out which firmware answers, once. The open path also gets its watchdog set here.
    pub fn path(&self) -> Result<Path, Failure> {
        if let Some(p) = self.lock().path.clone() {
            return Ok(p);
        }
        if !self.mount.is_connected() {
            return Err((315, "mount is not connected".into()));
        }
        let p = match self.mount.exchange_long(":ZV#", 64) {
            Ok(v) if v.starts_with("openmount") => {
                let q = self.mount.exchange_long(":ZQ#", 512).map_err(mount_fail)?;
                let kv = pairs(&q);
                let num = |k: &str| get(&kv, k).and_then(|v| v.parse::<f64>().ok());
                let (Some(c1), Some(c2), Some(v1), Some(v2)) = (num("cpd1"), num("cpd2"), num("vmax1"), num("vmax2")) else {
                    return Err((207, "fail to operate".into()));
                };
                if c1 <= 0.0 || c2 <= 0.0 || v1 <= 0.0 || v2 <= 0.0 {
                    return Err((207, "fail to operate".into()));
                }
                match self.mount.ack(&format!(":ZWD{OPEN_WATCHDOG_MS}#")) {
                    Ok(b'1') => {}
                    Ok(_) | Err(_) => return Err((207, "fail to operate".into())),
                }
                Path::Open { cpd: [c1, c2], vmax: [v1 as i64, v2 as i64] }
            }
            // a stock firmware does not know `:ZV#`: silence (a read timeout) or any other answer
            Ok(_) | Err(MountError::Read) | Err(MountError::Device(_)) | Err(MountError::BufferFull) => Path::Stock,
            Err(e) => return Err(mount_fail(e)),
        };
        self.lock().path = Some(p.clone());
        Ok(p)
    }

    /// `scope_get_axis_rates`: `{"path":..,"axes":[{"min":..,"max":..},{"min":..,"max":..}]}` (degrees per second).
    pub fn axis_rates_json(&self) -> Result<String, Failure> {
        let p = self.path()?;
        let axes: Vec<String> = (0..2)
            .map(|a| {
                let (lo, hi) = p.range(a);
                format!("{{\"min\":{:.8},\"max\":{:.6}}}", lo, hi)
            })
            .collect();
        Ok(format!("{{\"path\":\"{}\",\"axes\":[{}]}}", p.name(), axes.join(",")))
    }

    /// `scope_axis_rate {axis, rate}`: set one axis, leave the other as it is. Rate 0 stops that axis.
    pub fn set_rate(self: &Arc<Self>, conn: u64, axis: usize, rate: f64) -> Result<(), Failure> {
        if axis > 1 {
            return Err((209, "invalid value".into()));
        }
        if !rate.is_finite() {
            return Err((108, "expected float param".into()));
        }
        let p = self.path()?;
        let (lo, hi) = p.range(axis);
        if rate != 0.0 && (rate.abs() < lo * 0.999_999 || rate.abs() > hi * 1.000_001) {
            return Err((204, "out of limit".into()));
        }
        let mut new = {
            let s = self.lock();
            if let Some(o) = s.owner {
                if o != conn && (s.rate[0] != 0.0 || s.rate[1] != 0.0) {
                    return Err((207, "axis rates are held by another connection".into()));
                }
            }
            s.rate
        };
        new[axis] = rate;
        // send at once, so the reply says whether the mount took it
        let old = self.lock().rate;
        self.send(&p, new, old)?;
        let mut s = self.lock();
        s.rate = new;
        s.fault = None;
        let moving = new[0] != 0.0 || new[1] != 0.0;
        s.owner = if moving { Some(conn) } else { None };
        if moving && !s.thread {
            s.thread = true;
            drop(s);
            let me = self.clone();
            if std::thread::Builder::new().name("axis-keepalive".into()).spawn(move || me.keepalive()).is_err() {
                // no keep-alive means the mount would stop on its own within 2 s: stop now instead
                self.stop_all();
                return Err((207, "fail to operate".into()));
            }
        } else {
            drop(s);
        }
        self.wake.notify_all();
        Ok(())
    }

    /// One command set for the rates `r` (degrees per second); `old` is what was in force before, so the stock path
    /// stops only an axis that has just gone to zero.
    fn send(&self, p: &Path, r: [f64; 2], old: [f64; 2]) -> Result<(), Failure> {
        match p {
            Path::Open { cpd, .. } => {
                let c: Vec<i64> = (0..2)
                    .map(|a| {
                        let v = (r[a] * cpd[a]).round() as i64;
                        if v == 0 && r[a] != 0.0 { r[a].signum() as i64 } else { v }
                    })
                    .collect();
                match self.mount.ack(&format!(":ZM{},{}#", c[0], c[1])) {
                    Ok(b'1') => Ok(()),
                    Ok(_) => Err((204, "out of limit".into())),
                    Err(MountError::Device(22)) => Err((527, "would cross a soft limit".into())),
                    Err(MountError::Device(20)) => Err((207, "mount not ready (home the arm first)".into())),
                    Err(e) => Err(mount_fail(e)),
                }
            }
            Path::Stock => {
                for (a, (letter, pos, neg)) in [('r', 'w', 'e'), ('d', 'n', 's')].into_iter().enumerate() {
                    if r[a] == 0.0 {
                        if old[a] != 0.0 {
                            // stop this axis only (`:Qe#` base, `:Qn#` arm: the stop shapes observed after a speed move)
                            self.mount.send_only(if a == 0 { ":Qe#" } else { ":Qn#" }).map_err(mount_fail)?;
                        }
                        continue;
                    }
                    let x = (r[a].abs() / SIDEREAL_DEG_S).clamp(1.0, STOCK_MAX_X);
                    let dir = if r[a] > 0.0 { pos } else { neg };
                    self.mount.send_only(&format!(":Rv{letter}{x:.2}#")).map_err(mount_fail)?;
                    self.mount.send_only(&format!(":MT{dir}02#")).map_err(mount_fail)?;
                }
                Ok(())
            }
        }
    }

    /// Re-send the rates every period while any is non-zero; exit when both are zero.
    fn keepalive(self: Arc<Self>) {
        loop {
            let (p, r) = {
                let s = self.lock();
                let p = s.path.clone().unwrap_or(Path::Stock);
                let period = if matches!(p, Path::Open { .. }) { self.open_period } else { self.stock_period };
                let (mut s, _) = self.wake.wait_timeout(s, period).unwrap_or_else(|e| e.into_inner());
                if s.rate[0] == 0.0 && s.rate[1] == 0.0 {
                    s.thread = false;
                    return;
                }
                (p, s.rate)
            };
            if let Err((code, _)) = self.send(&p, r, r) {
                // the mount refused or faulted (limit, watchdog, sensor): it is ramping to rest; record it and stop
                let mut s = self.lock();
                s.fault = Some(code as u32);
                s.rate = [0.0, 0.0];
                s.owner = None;
            }
        }
    }

    /// Stop both axes now (abort, owner gone).
    pub fn stop_all(&self) {
        let p = {
            let mut s = self.lock();
            s.rate = [0.0, 0.0];
            s.owner = None;
            s.path.clone()
        };
        self.wake.notify_all();
        match p {
            Some(Path::Open { .. }) => {
                let _ = self.mount.ack(":ZM0,0#");
            }
            Some(Path::Stock) => {
                let _ = self.mount.send_only(":Qe#");
                let _ = self.mount.send_only(":Qn#");
            }
            None => {}
        }
    }

    /// The connection `conn` closed: if it held the rates or the table, stop.
    pub fn released(&self, conn: u64) {
        let table = {
            let mut s = self.lock();
            let t = s.table_owner == Some(conn);
            if t {
                s.table_owner = None;
            }
            t
        };
        if table {
            let _ = self.mount.ack(":ZTE#");
        }
        let held = {
            let s = self.lock();
            s.owner == Some(conn) && (s.rate[0] != 0.0 || s.rate[1] != 0.0)
        };
        if held {
            self.stop_all();
        }
    }

    /// `:Q#` was sent by someone else (abort): forget the rates without sending more.
    pub fn forget(&self) {
        let mut s = self.lock();
        s.rate = [0.0, 0.0];
        s.owner = None;
        drop(s);
        self.wake.notify_all();
    }

    pub fn commanded(&self) -> ([f64; 2], Option<u32>) {
        let s = self.lock();
        (s.rate, s.fault)
    }

    /// `scope_z_command {"cmd": ":ZTP…#"}`: pass one open-firmware table/clock/correction command to the mount and
    /// return its reply without the `#` (`1`, `0`, `e22`, or the getter's text). Table-changing verbs belong to the
    /// connection that sent `:ZTB`; when it closes the guider sends `:ZTE#`.
    pub fn z_command(&self, conn: u64, cmd: &str) -> Result<String, Failure> {
        let Path::Open { .. } = self.path()? else { return Err((210, "not supported".into())) };
        let body = cmd.strip_prefix(':').and_then(|c| c.strip_suffix('#')).ok_or((209, "invalid value".to_string()))?;
        if body.len() > 120 || body.contains(['#', ':']) || !body.bytes().all(|b| b.is_ascii_graphic()) {
            return Err((209, "invalid value".into()));
        }
        let verb: String = body.chars().take_while(|c| c.is_ascii_uppercase()).collect();
        let args = &body[verb.len()..];
        let write = Z_WRITES.contains(&verb.as_str());
        if !(write || Z_READS.contains(&verb.as_str())) {
            return Err((210, "not supported".into()));
        }
        if write {
            let s = self.lock();
            if s.table_owner.is_some_and(|o| o != conn) {
                return Err((207, "the table is held by another connection".into()));
            }
            if s.owner.is_some_and(|o| o != conn) && (s.rate[0] != 0.0 || s.rate[1] != 0.0) {
                return Err((207, "axis rates are held by another connection".into()));
            }
        }
        // getters with arguments are setters in disguise (`:ZWO<ms>#`): only the bare forms are reads
        if !write && !args.is_empty() {
            return Err((210, "not supported".into()));
        }
        let reply = if write {
            match self.mount.ack(cmd) {
                Ok(b) => (b as char).to_string(),
                Err(MountError::Device(n)) => format!("e{n}"),
                Err(e) => return Err(mount_fail(e)),
            }
        } else {
            self.mount.exchange_long(cmd, 512).map_err(mount_fail)?
        };
        if write {
            let mut s = self.lock();
            match verb.as_str() {
                "ZTB" if reply == "1" => s.table_owner = Some(conn),
                "ZTE" => s.table_owner = None,
                _ => {}
            }
        }
        Ok(reply)
    }

    /// `scope_get_soft_limits`: degrees, open path only.
    pub fn soft_limits_json(&self) -> Result<String, Failure> {
        let Path::Open { cpd, .. } = self.path()? else { return Err((210, "not supported".into())) };
        let v = self.mount.exchange_long(":ZL#", 128).map_err(mount_fail)?;
        let n: Vec<f64> = v.split(',').filter_map(|x| x.trim().parse::<f64>().ok()).collect();
        if n.len() != 4 {
            return Err((207, "fail to operate".into()));
        }
        Ok(format!("{{\"axis0\":[{:.6},{:.6}],\"axis1\":[{:.6},{:.6}]}}", n[0] / cpd[0], n[1] / cpd[0], n[2] / cpd[1], n[3] / cpd[1]))
    }

    /// `scope_set_soft_limits {"axis0":[lo,hi],"axis1":[lo,hi]}` in degrees: can only tighten the firmware's own limits.
    pub fn set_soft_limits(&self, l: [f64; 4]) -> Result<(), Failure> {
        let Path::Open { cpd, .. } = self.path()? else { return Err((210, "not supported".into())) };
        if l.iter().any(|v| !v.is_finite()) || l[0] >= l[1] || l[2] >= l[3] {
            return Err((209, "invalid value".into()));
        }
        let c = [l[0] * cpd[0], l[1] * cpd[0], l[2] * cpd[1], l[3] * cpd[1]].map(|v| v.round() as i64);
        match self.mount.ack(&format!(":ZL{},{},{},{}#", c[0], c[1], c[2], c[3])).map_err(mount_fail)? {
            b'1' => Ok(()),
            _ => Err((209, "invalid value (outside the mount's own limits, or the mount is moving)".into())),
        }
    }

    /// `scope_reset_soft_limits`: back to the firmware's own limits.
    pub fn reset_soft_limits(&self) -> Result<(), Failure> {
        let Path::Open { .. } = self.path()? else { return Err((210, "not supported".into())) };
        match self.mount.ack(":ZLR#").map_err(mount_fail)? {
            b'1' => Ok(()),
            _ => Err((207, "fail to operate".into())),
        }
    }

    /// `scope_get_status`: one snapshot for pollers (Alpaca `DeviceState`, status pages).
    pub fn status_json(&self) -> Result<String, Failure> {
        let p = self.path()?;
        let (rate, fault) = self.commanded();
        let status = self.mount.status().map_err(mount_fail)?;
        let (alt, az) = self.mount.horiz_coord().map_err(mount_fail)?;
        let mut out = format!(
            "{{\"path\":\"{}\",\"status\":\"{}\",\"alt\":{:.6},\"az\":{:.6},\"commanded\":[{:.8},{:.8}],\"fault\":{}",
            p.name(),
            status.replace('"', ""),
            alt,
            az,
            rate[0],
            rate[1],
            fault.map(|f| f.to_string()).unwrap_or_else(|| "null".into())
        );
        if let Path::Open { cpd, .. } = &p {
            // `:ZPG#`: t, pos1, pos2, rate1, rate2, mode, err
            if let Ok(v) = self.mount.exchange_long(":ZPG#", 128) {
                let f: Vec<&str> = v.split(',').map(|x| x.trim()).collect();
                if f.len() == 7 {
                    let n = |i: usize| f[i].parse::<f64>().ok();
                    if let (Some(p1), Some(p2), Some(r1), Some(r2)) = (n(1), n(2), n(3), n(4)) {
                        out.push_str(&format!(
                            ",\"counts\":[{},{}],\"rates\":[{:.8},{:.8}],\"mode\":\"{}\",\"err\":{}",
                            p1 as i64,
                            p2 as i64,
                            r1 / cpd[0],
                            r2 / cpd[1],
                            f[5].replace('"', ""),
                            f[6].parse::<i64>().unwrap_or(0)
                        ));
                    }
                }
            }
        }
        out.push('}');
        Ok(out)
    }
}

#[cfg(test)]
#[path = "axis_tests.rs"]
mod tests;
