// SPDX-License-Identifier: GPL-3.0-or-later
//! The `time` group: `pi_get_time`.
//!
//! Local time comes from the C library's own zone handling (`tzset` and `localtime_r`, which std already links), so
//! no crate is added. `tzset` runs before every conversion: this daemon lives long, and with `TZ` unset glibc then
//! re-reads `/etc/localtime` if it changed, so a zone change after start shows in the hours.
use crate::server::{Ctx, Handler, Reply};
use serde_json::{Map, Value};
use std::ffi::{c_char, c_int, c_long};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Local wall-clock time: `year` in full, `mon` 1 to 12, and the zone's offset east of UTC in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalTime {
    pub year: i64,
    pub mon: i64,
    pub day: i64,
    pub hour: i64,
    pub min: i64,
    pub sec: i64,
    pub gmtoff: i64,
}

/// `struct tm` as glibc, musl and macOS lay it out: nine ints, then `tm_gmtoff` and `tm_zone`.
#[repr(C)]
struct Tm {
    tm_sec: c_int,
    tm_min: c_int,
    tm_hour: c_int,
    tm_mday: c_int,
    tm_mon: c_int,
    tm_year: c_int,
    tm_wday: c_int,
    tm_yday: c_int,
    tm_isdst: c_int,
    tm_gmtoff: c_long,
    tm_zone: *const c_char,
}

// `time_t` is `long` on the unit (armv7 glibc, 32-bit time) and on the 64-bit hosts the tests run on.
extern "C" {
    fn tzset();
    fn localtime_r(t: *const c_long, out: *mut Tm) -> *mut Tm;
}

/// `epoch` (seconds since 1970 UTC) in the system's local zone. None when it does not fit the C `time_t`, or the
/// C library cannot convert it.
pub fn local_time(epoch: i64) -> Option<LocalTime> {
    let t = c_long::try_from(epoch).ok()?;
    let mut tm = Tm { tm_sec: 0, tm_min: 0, tm_hour: 0, tm_mday: 0, tm_mon: 0, tm_year: 0, tm_wday: 0, tm_yday: 0, tm_isdst: 0, tm_gmtoff: 0, tm_zone: std::ptr::null() };
    // SAFETY: `tzset` takes no arguments. `localtime_r` reads one `time_t` from `&t` and writes only into `tm`,
    // which is a whole `struct tm` that we own; it is reentrant, and returns null on failure.
    let ok = unsafe {
        tzset();
        !localtime_r(&t, &mut tm).is_null()
    };
    ok.then(|| LocalTime {
        year: i64::from(tm.tm_year) + 1900,
        mon: i64::from(tm.tm_mon) + 1,
        day: tm.tm_mday.into(),
        hour: tm.tm_hour.into(),
        min: tm.tm_min.into(),
        sec: tm.tm_sec.into(),
        // `long` is 32 bits on the unit, so this converts there even where it does not on a 64-bit host
        #[allow(clippy::useless_conversion)]
        gmtoff: tm.tm_gmtoff.into(),
    })
}

fn system_clock() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

/// `pi_get_time`: `year`, `mon`, `day`, `hour`, `min`, `sec` in local time, then `time_zone`, the contents of the
/// time zone file with its trailing line end (`\n`, `\r`) stripped, as stock does (confirmed on the unit 2026-12-10).
/// 207 `fail to operate` when that file cannot be read or is empty once stripped.
pub struct PiGetTime {
    timezone: PathBuf,
    now: fn() -> i64,
}

impl PiGetTime {
    pub fn new(timezone: PathBuf) -> PiGetTime {
        PiGetTime::with_clock(timezone, system_clock)
    }

    pub fn with_clock(timezone: PathBuf, now: fn() -> i64) -> PiGetTime {
        PiGetTime { timezone, now }
    }
}

fn fail() -> Reply {
    Reply::Err { code: 207, error: "fail to operate".into() }
}

impl Handler for PiGetTime {
    fn call(&self, _: &str, _: Option<&Value>, _: &Ctx) -> Reply {
        // stock strips the file's trailing line end; leading and interior characters stay
        let zone = match std::fs::read_to_string(&self.timezone).map(|z| z.trim_end_matches(['\n', '\r']).to_owned()) {
            Ok(z) if !z.is_empty() => z,
            _ => {
                crate::warn_once("pi_get_time-tz", "pi_get_time: the time zone file cannot be read or is empty once its line end is stripped; answered 207 (logged once)");
                return fail();
            }
        };
        let Some(t) = local_time((self.now)()) else {
            crate::warn_once("pi_get_time-clock", "pi_get_time: the clock cannot be converted to local time; answered 207 (logged once)");
            return fail();
        };
        let mut m = Map::new();
        for (k, v) in [("year", t.year), ("mon", t.mon), ("day", t.day), ("hour", t.hour), ("min", t.min), ("sec", t.sec)] {
            m.insert(k.into(), Value::from(v));
        }
        m.insert("time_zone".into(), Value::String(zone));
        Reply::Ok(Value::Object(m))
    }
}
