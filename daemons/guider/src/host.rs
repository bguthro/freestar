// SPDX-License-Identifier: GPL-3.0-or-later
//! What `pi_set_time` does to the unit itself: the clock and the time zone. The guider runs as `pi` without privileges, so
//! the unit file gives it `CAP_SYS_TIME` for the clock, and the zone is handed to a root helper through a request file
//! (`/home/pi/freestar/timezone-request`, applied by `freestar-timezone.path`). The zone name is never put in a shell.
use crate::startup::Clock;
use std::ffi::c_long;
use std::path::PathBuf;
use std::sync::Mutex;

/// The six calendar members of `pi_set_time`, local time in the request's zone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Calendar {
    pub year: i32,
    pub mon: i32,
    pub day: i32,
    pub hour: i32,
    pub min: i32,
    pub sec: i32,
}

pub trait Host: Send + Sync {
    /// Ask for the host time zone `zone` (an IANA name). `Err` if the name is not a zone this unit has.
    fn set_zone(&self, zone: &str) -> Result<(), String>;
    /// Set the host clock to `c`, read as local time in `zone` (or the unit's current zone).
    fn set_clock(&self, c: &Calendar, zone: Option<&str>) -> Result<(), String>;
    /// The host's local time now, in the zone last asked for.
    fn clock(&self) -> Clock;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    gmtoff: c_long,
    zone: *const std::os::raw::c_char,
}

#[repr(C)]
struct Timespec {
    sec: c_long,
    nsec: c_long,
}

extern "C" {
    // time_t is a C long: 32 bits on the unit's armv7, 64 on a host
    fn time(t: *mut c_long) -> c_long;
    fn localtime_r(t: *const c_long, out: *mut Tm) -> *mut Tm;
    fn mktime(tm: *mut Tm) -> c_long;
    fn tzset();
    fn clock_settime(clock: i32, ts: *const Timespec) -> i32;
}

/// libc reads `TZ` for these calls, and that is process-wide, so one at a time.
static TZ: Mutex<()> = Mutex::new(());

fn with_zone<T>(zone: Option<&str>, f: impl FnOnce() -> T) -> T {
    let _g = TZ.lock().unwrap_or_else(|e| e.into_inner());
    let old = std::env::var_os("TZ");
    if let Some(z) = zone {
        std::env::set_var("TZ", z);
        // SAFETY: tzset only rereads TZ.
        unsafe { tzset() };
    }
    let out = f();
    if zone.is_some() {
        match old {
            Some(v) => std::env::set_var("TZ", v),
            None => std::env::remove_var("TZ"),
        }
        // SAFETY: as above.
        unsafe { tzset() };
    }
    out
}

/// The local wall clock and its zone, from libc (`localtime_r`), in `zone` or the unit's own.
pub fn local_clock(zone: Option<&str>) -> Clock {
    // SAFETY: `t` and `tm` live for the call; localtime_r fills `tm` and returns it or null.
    let tm = with_zone(zone, || unsafe {
        let t = time(std::ptr::null_mut());
        let mut tm: Tm = std::mem::zeroed();
        if localtime_r(&t, &mut tm).is_null() {
            std::mem::zeroed()
        } else {
            tm
        }
    });
    Clock { year: tm.year + 1900, month: (tm.mon + 1) as u32, day: tm.mday as u32, hour: tm.hour as u32, minute: tm.min as u32, second: tm.sec as u32, west_minutes: -(tm.gmtoff as i32) / 60 }
}

/// A zone name this unit has: letters, digits and `_+-/`, no `..`, and a file under the zoneinfo directory.
pub fn zone_exists(root: &std::path::Path, name: &str) -> bool {
    let plain = !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || "_+-/".contains(c)) && !name.contains("..") && !name.starts_with('/');
    plain && root.join(name).is_file()
}

pub struct SystemHost {
    zoneinfo: PathBuf,
    request: PathBuf,
    zone: Mutex<Option<String>>,
}

impl SystemHost {
    pub fn new(zoneinfo: PathBuf, request: PathBuf) -> SystemHost {
        SystemHost { zoneinfo, request, zone: Mutex::new(None) }
    }
    fn current(&self) -> Option<String> {
        self.zone.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Host for SystemHost {
    fn set_zone(&self, zone: &str) -> Result<(), String> {
        if !zone_exists(&self.zoneinfo, zone) {
            return Err("no such zone".into());
        }
        let tmp = self.request.with_extension("tmp");
        std::fs::write(&tmp, zone).and_then(|_| std::fs::rename(&tmp, &self.request)).map_err(|e| e.to_string())?;
        *self.zone.lock().unwrap_or_else(|e| e.into_inner()) = Some(zone.to_owned());
        Ok(())
    }

    fn set_clock(&self, c: &Calendar, zone: Option<&str>) -> Result<(), String> {
        let zone = zone.map(str::to_owned).or_else(|| self.current());
        // SAFETY: `tm` and `ts` live for the calls; mktime reads and normalizes `tm`.
        let t = with_zone(zone.as_deref(), || unsafe {
            let mut tm: Tm = std::mem::zeroed();
            (tm.year, tm.mon, tm.mday, tm.hour, tm.min, tm.sec, tm.isdst) = (c.year - 1900, c.mon - 1, c.day, c.hour, c.min, c.sec, -1);
            mktime(&mut tm)
        });
        if t == -1 {
            return Err("not a time".into());
        }
        let ts = Timespec { sec: t, nsec: 0 };
        // SAFETY: `ts` is a valid timespec; CLOCK_REALTIME is 0.
        if unsafe { clock_settime(0, &ts) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }

    fn clock(&self) -> Clock {
        local_clock(self.current().as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_names_must_be_plain_and_exist() {
        let d = std::env::temp_dir().join(format!("freestar-zoneinfo-{}", std::process::id()));
        std::fs::create_dir_all(d.join("America")).unwrap();
        std::fs::write(d.join("America/Chicago"), b"x").unwrap();
        assert!(zone_exists(&d, "America/Chicago"));
        for bad in ["", "America", "America/Nowhere", "../etc/passwd", "/America/Chicago", "America/Chicago; reboot", "America/Chi cago", "America/../America/Chicago"] {
            assert!(!zone_exists(&d, bad), "{bad:?}");
        }
    }

    #[test]
    fn a_zone_request_is_written_for_the_helper_and_a_bad_one_is_not() {
        let d = std::env::temp_dir().join(format!("freestar-zonereq-{}", std::process::id()));
        std::fs::create_dir_all(d.join("zi/Etc")).unwrap();
        std::fs::write(d.join("zi/Etc/UTC"), b"x").unwrap();
        let h = SystemHost::new(d.join("zi"), d.join("request"));
        assert!(h.set_zone("Etc/Nowhere").is_err());
        assert!(!d.join("request").exists());
        h.set_zone("Etc/UTC").unwrap();
        assert_eq!(std::fs::read_to_string(d.join("request")).unwrap(), "Etc/UTC");
    }

    #[test]
    fn local_clock_reads_a_zone_without_leaving_it_set() {
        let before = std::env::var_os("TZ");
        let c = local_clock(Some("UTC"));
        assert_eq!(c.west_minutes, 0);
        assert_eq!(std::env::var_os("TZ"), before);
    }
}
