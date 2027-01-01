// SPDX-License-Identifier: GPL-3.0-or-later
//! `/home/pi/freestar/guider.json`: the mount's serial device and name, and bridge admission. The defaults are the
//! only model known so far (the S50: `/dev/ttyS3`, "Seestar S50"); another model is a config value, not code.
use crate::bridge::Admission;
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub device: String,
    pub mount_name: String,
    pub admission: Admission,
    /// A PEM file holding the RSA public key a `signed` bridge checks clients against (`public_key`). Ignored when open.
    pub public_key: Option<String>,
    /// Where the mount is, `(latitude, longitude east-positive)`, sent at start-up. Absent: the imager's own
    /// `scope_set_location` is relied on. Lives in the unit's file, never in the repository.
    pub site: Option<(f64, f64)>,
    /// Log each 4400 request as `method -> code` (never parameters) to the journal. Off by default.
    pub trace: bool,
    /// Extra declination movement, arcminutes, before a fine move that reverses it (`scope_fine_move`, the dithers). 0: none.
    pub dec_takeup_arcmin: f64,
}

impl Default for Config {
    fn default() -> Self {
        Config { device: "/dev/ttyS3".into(), mount_name: "Seestar S50".into(), admission: Admission::Open, public_key: None, site: None, trace: false, dec_takeup_arcmin: 0.0 }
    }
}

/// A missing file is the default. An unreadable file, bad JSON or an invalid member keeps the default for that
/// member, with one log line per process (a typo must not stop the guider).
pub fn read(path: &Path) -> Config {
    let mut c = Config::default();
    let Ok(text) = std::fs::read_to_string(path) else { return c };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        crate::warn_once("config", "guider.json is not valid JSON; using the defaults");
        return c;
    };
    if let Some(d) = v.get("device").and_then(|d| d.as_str()).filter(|d| d.starts_with("/dev/")) {
        c.device = d.to_owned();
    } else if v.get("device").is_some() {
        crate::warn_once("config-device", "guider.json \"device\" must be a path under /dev; using the default");
    }
    if let Some(n) = v.get("mount_name").and_then(|d| d.as_str()).filter(|d| !d.is_empty() && d.len() <= 64 && !d.contains('"') && !d.contains('\\')) {
        c.mount_name = n.to_owned();
    } else if v.get("mount_name").is_some() {
        crate::warn_once("config-name", "guider.json \"mount_name\" must be 1 to 64 characters without quotes or backslashes; using the default");
    }
    match v.get("admission").and_then(|a| a.as_str()) {
        Some("open") | None => {}
        Some("signed") => c.admission = Admission::Signed,
        Some(_) => crate::warn_once("config-adm", "guider.json \"admission\" must be open or signed; using open"),
    }
    match v.get("public_key") {
        Some(Value::String(p)) if p.starts_with('/') => c.public_key = Some(p.clone()),
        Some(_) => crate::warn_once("config-key", "guider.json \"public_key\" must be an absolute path to a PEM file; no key is loaded"),
        None => {}
    }
    c.trace = v.get("trace").and_then(|t| t.as_bool()).unwrap_or(false);
    match v.get("dec_takeup_arcmin").map(|t| t.as_f64()) {
        Some(Some(a)) if (0.0..=30.0).contains(&a) => c.dec_takeup_arcmin = a,
        Some(_) => crate::warn_once("config-takeup", "guider.json \"dec_takeup_arcmin\" must be a number from 0 to 30; none is used"),
        None => {}
    }
    if let Some(site) = v.get("site") {
        let ok = site.get("lat").and_then(|a| a.as_f64()).zip(site.get("lon").and_then(|o| o.as_f64())).filter(|(a, o)| a.abs() <= 90.0 && o.abs() <= 180.0);
        match ok {
            Some(pair) => c.site = Some(pair),
            None => crate::warn_once("config-site", "guider.json \"site\" needs a latitude (-90 to 90) and longitude (-180 to 180); no site is sent at start-up"),
        }
    }
    c
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
