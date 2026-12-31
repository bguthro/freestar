// SPDX-License-Identifier: GPL-3.0-or-later
//! What survives a boot: the app's switch, the guide rates, the site's elevation and the device's id.
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub enabled: bool,
    /// Multiples of sidereal.
    pub guide_rate_ra: f64,
    pub guide_rate_dec: f64,
    pub site_elevation: f64,
    pub unique_id: String,
}

fn new_id() -> String {
    let mut b = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_err() {
        b[..8].copy_from_slice(&std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos() as u64).to_le_bytes());
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Config {
    pub fn load(path: &Path) -> Config {
        let v: Value = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        let rate = |k: &str| v[k].as_f64().filter(|r| (0.1..=1.0).contains(r)).unwrap_or(0.5);
        Config {
            enabled: v["enabled"].as_bool().unwrap_or(false),
            guide_rate_ra: rate("guide_rate_ra"),
            guide_rate_dec: rate("guide_rate_dec"),
            site_elevation: v["site_elevation"].as_f64().unwrap_or(0.0),
            unique_id: v["unique_id"].as_str().map_or_else(new_id, str::to_owned),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let v = json!({"enabled": self.enabled, "guide_rate_ra": self.guide_rate_ra, "guide_rate_dec": self.guide_rate_dec, "site_elevation": self.site_elevation, "unique_id": self.unique_id});
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, v.to_string())?;
        std::fs::rename(tmp, path)
    }
}

/// The config in memory and where it is kept, shared by the switch and the telescope.
pub struct Store {
    path: PathBuf,
    config: Mutex<Config>,
}

impl Store {
    pub fn load(path: &Path) -> Store {
        Store { path: path.into(), config: Mutex::new(Config::load(path)) }
    }

    pub fn get(&self) -> Config {
        self.config.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn update(&self, change: impl FnOnce(&mut Config)) -> std::io::Result<()> {
        let mut c = self.config.lock().unwrap_or_else(|e| e.into_inner());
        change(&mut c);
        c.save(&self.path)
    }
}
