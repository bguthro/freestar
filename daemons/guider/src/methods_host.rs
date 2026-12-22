// SPDX-License-Identifier: GPL-3.0-or-later
//! `pi_set_time`, `set_user_location` and `get_user_location` (catalog `guider/methods/`). The app sends the first two at
//! every connect. The site is never logged: only the method name and the reply code reach the journal.

use super::*;
use crate::host::Calendar;

/// The object of a request: the params themselves or the first element of an array.
fn first_object(p: &Value) -> Option<&serde_json::Map<String, Value>> {
    match p {
        Value::Array(a) => a.first()?.as_object(),
        other => other.as_object(),
    }
}

/// `guider.json` with `site` set, every other member kept. Written beside it and renamed, mode 0600.
pub(super) fn save_site(path: &std::path::Path, lat: f64, lon: f64) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    // a missing file starts a new one; one that is there but cannot be read as an object is left alone (replacing it would drop the admission
    // mode and the keys, review R19)
    let mut v = match std::fs::read_to_string(path) {
        Ok(t) => serde_json::from_str::<Value>(&t).ok().filter(|v| v.is_object()).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidData))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(e),
    };
    v["site"] = serde_json::json!({"lat": lat, "lon": lon});
    let tmp = path.with_extension("json.tmp");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    std::io::Write::write_all(&mut f, serde_json::to_string_pretty(&v)?.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}

impl Guider {
    /// `None` when this guider has no host to act on (the methods are then not registered).
    pub(super) fn host_call(&self, req: &Request) -> Option<Result<Success, Failure>> {
        let (host, file) = self.host.as_ref()?;
        Some(match req.method.as_str() {
            "pi_set_time" => (|| -> Result<Success, Failure> {
                let o = first_object(&req.params).ok_or((107, "expected object param".to_string()))?;
                let int = |k: &str| o.get(k).and_then(|v| v.as_i64()).filter(|n| i32::try_from(*n).is_ok()).map_or(-1, |n| n as i32);
                let zone = o.get("time_zone").and_then(|v| v.as_str()).filter(|z| !z.is_empty());
                if let Some(z) = zone {
                    host.set_zone(z).map_err(|_| (216, "fail to set timezone".to_string()))?;
                }
                let c = Calendar { year: int("year"), mon: int("mon"), day: int("day"), hour: int("hour"), min: int("min"), sec: int("sec") };
                let all = [c.year, c.mon, c.day, c.hour, c.min, c.sec].iter().all(|n| *n != -1);
                if all {
                    host.set_clock(&c, zone).map_err(|_| (214, "fail to run command".to_string()))?;
                }
                // stock skips the mount while a view function is working; the guider cannot see the imager, so it always sets it
                crate::startup::set_mount_time(&self.mount, &host.clock()).map_err(|_| (207, "fail to operate".to_string()))?;
                Ok(Success::new("0"))
            })(),
            "set_user_location" => (|| -> Result<Success, Failure> {
                let o = first_object(&req.params).ok_or((104, "expected number param".to_string()))?;
                let num = |k: &str| o.get(k).and_then(|v| v.as_f64()).ok_or((104, "expected number param".to_string()));
                let (lon, lat) = (num("lon")?, num("lat")?);
                if !(lat.abs() <= 90.0 && lon.abs() <= 180.0) {
                    return Err((204, "out of limit".into()));
                }
                save_site(file, lat, lon).map_err(|_| (207, "fail to operate".to_string()))?;
                *self.site.lock().unwrap_or_else(|e| e.into_inner()) = Some((lat, lon));
                self.remember_site(lat, lon);
                let (st, sg) = crate::startup::site_commands(lat, lon);
                if self.mount.ack(&st).map_err(fail)? != b'1' || self.mount.ack(&sg).map_err(fail)? != b'1' {
                    return Err((207, "fail to operate".into()));
                }
                Ok(Success::new("0"))
            })(),
            "get_user_location" => match *self.site.lock().unwrap_or_else(|e| e.into_inner()) {
                Some((lat, lon)) => Ok(Success::new(format!("[{},{}]", f6(lon), f6(lat)))),
                None => Err((204, "out of limit".into())),
            },
            _ => return None,
        })
    }
}
