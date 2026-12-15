// SPDX-License-Identifier: GPL-3.0-or-later
//! What the stock guider does on its own when it starts, before any client: wait for the mount, then give it the
//! time and the site. Without it a power-cycled mount answers `:GAT#` with `e7#` and refuses a goto.
//! The order is the one in `docs/validation/guider-on-unit.md` ("Stock boot, firmware 10.03") and spec R9, R11.
use crate::mount::{Mount, MountError};
use std::time::Duration;

/// A wall-clock reading and its zone: the mount takes local time and a west-positive offset (`:SG :SC :SL`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clock {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// Minutes the local time is behind UTC (US Eastern standard time is 300).
    pub west_minutes: i32,
}

#[derive(Debug, PartialEq)]
pub enum StartupError {
    /// `:GV#` was never answered.
    NoAnswer,
    /// The mount answered something other than `1` to a time or site command.
    Refused,
    Mount(String),
}

/// `+HH:MM` or `-HH:MM` for the `:SG` argument.
pub fn offset_text(west_minutes: i32) -> String {
    let m = west_minutes.unsigned_abs();
    format!("{}{:02}:{:02}", if west_minutes < 0 { '-' } else { '+' }, m / 60, m % 60)
}

fn deg(v: f64, width: usize) -> String {
    let total = (v.abs() * 3600.0).round() as u64;
    format!("{}{:0w$}*{:02}'{:02}", if v < 0.0 { '-' } else { '+' }, total / 3600, total / 60 % 60, total % 60, w = width)
}

/// The `:St` and `:Sg` commands for a site given with the longitude east-positive (the mount takes it west-positive).
pub fn site_commands(lat: f64, lon_east: f64) -> (String, String) {
    (format!(":St{}#", deg(lat, 2)), format!(":Sg{}#", deg(-lon_east, 3)))
}

fn mount_err(e: MountError) -> StartupError {
    StartupError::Mount(format!("{e:?}"))
}

/// Give the mount the time zone, date and time of `clock` (`:SH0#`, `:SG`, `:SC`, `:SL`).
pub fn set_mount_time(mount: &Mount, clock: &Clock) -> Result<(), StartupError> {
    for cmd in [
        ":SH0#".to_string(),
        format!(":SG{}#", offset_text(clock.west_minutes)),
        format!(":SC{:02}/{:02}/{:02}#", clock.month, clock.day, clock.year.rem_euclid(100)),
        format!(":SL{:02}:{:02}:{:02}#", clock.hour, clock.minute, clock.second),
    ] {
        if mount.ack(&cmd).map_err(mount_err)? != b'1' {
            return Err(StartupError::Refused);
        }
    }
    Ok(())
}

/// Wait for the mount (`:GV#`, up to `attempts` times, `pause` apart), identify it, then set the time and, if given,
/// the site (latitude, longitude east-positive).
pub fn run(mount: &Mount, site: Option<(f64, f64)>, clock: impl Fn() -> Clock, attempts: u32, pause: Duration) -> Result<(), StartupError> {
    let mut answered = false;
    for i in 0..attempts {
        if mount.exchange(":GV#", 1).is_ok() {
            answered = true;
            break;
        }
        if i + 1 < attempts {
            std::thread::sleep(pause);
        }
    }
    if !answered {
        return Err(StartupError::NoAnswer);
    }
    // read now, after the wait: the mount's clock is set to this instant, not to the moment the daemon started
    let clock = clock();
    mount.exchange(":GP#", 1).map_err(mount_err)?;
    mount.exchange(":GVT#", 1).map_err(mount_err)?;
    let one = |cmd: &str| -> Result<(), StartupError> {
        if mount.ack(cmd).map_err(mount_err)? == b'1' {
            Ok(())
        } else {
            Err(StartupError::Refused)
        }
    };
    set_mount_time(mount, &clock)?;
    if let Some((lat, lon)) = site {
        let (st, sg) = site_commands(lat, lon);
        one(&st)?;
        one(&sg)?;
    }
    Ok(())
}

/// `run`, repeated by what went wrong: a mount that does not answer is waited for (`max_rounds` times, or forever with
/// `None`); a refused command stops at once, because repeating it would only override whatever a client has set since;
/// any other mount error gets three tries.
pub fn run_until_done(mount: &Mount, site: Option<(f64, f64)>, clock: impl Fn() -> Clock, attempts: u32, pause: Duration, retry_pause: Duration, max_rounds: Option<u32>) -> Result<(), StartupError> {
    let (mut rounds, mut hard) = (0u32, 0u32);
    loop {
        match run(mount, site, &clock, attempts, pause) {
            Ok(()) => return Ok(()),
            Err(StartupError::Refused) => return Err(StartupError::Refused),
            Err(StartupError::NoAnswer) => {
                rounds += 1;
                if max_rounds.is_some_and(|m| rounds >= m) {
                    return Err(StartupError::NoAnswer);
                }
            }
            Err(e @ StartupError::Mount(_)) => {
                hard += 1;
                if hard >= 3 {
                    return Err(e);
                }
            }
        }
        std::thread::sleep(retry_pause);
    }
}

#[cfg(test)]
#[path = "startup_tests.rs"]
mod tests;
