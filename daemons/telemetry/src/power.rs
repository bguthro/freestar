//! Battery and charger readings from the kernel's power-supply files, as gauges.
use crate::{Gauge, Registry};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The gauges, each created the first time its file reads.
pub struct Power {
    registry: Arc<Registry>,
    percent: Option<Gauge>,
    volts: Option<Gauge>,
    online: Option<Gauge>,
    temp: Option<Gauge>,
}

impl Power {
    pub fn new(registry: Arc<Registry>) -> Power {
        Power { registry, percent: None, volts: None, online: None, temp: None }
    }

    /// Reads the files under `root` (`/sys/class/power_supply` on the unit) once. A file that cannot be read or parsed leaves its series at `NaN`
    /// (never at the last value), and creates no series if it has never been readable.
    pub fn update(&mut self, root: &Path) {
        let r = &self.registry;
        set(r, &mut self.percent, "freestar_battery_percent", "Battery charge, percent (kernel gauge).", read(root, "battery/capacity"));
        let volts = read(root, "battery/voltage_now").map(|uv| uv / 1e6);
        set(r, &mut self.volts, "freestar_battery_volts", "Battery voltage, volts (kernel gauge).", volts);
        set(r, &mut self.online, "freestar_charger_online", "1 when a charger input is present.", read(root, "bq25890-charger/online"));
        set(r, &mut self.temp, "freestar_charger_temperature_celsius", "Battery temperature at the charger's thermistor, whole degrees C.", read(root, "bq25890-charger/temp"));
    }
}

fn read(root: &Path, rel: &str) -> Option<f64> {
    std::fs::read_to_string(root.join(rel)).ok()?.trim().parse().ok()
}

fn set(registry: &Registry, slot: &mut Option<Gauge>, name: &'static str, help: &'static str, value: Option<f64>) {
    match (value, slot.as_ref()) {
        (Some(v), Some(g)) => g.set(v),
        (Some(v), None) => {
            let g = registry.gauge(name, help, &[]);
            g.set(v);
            *slot = Some(g);
        }
        (None, Some(g)) => g.set(f64::NAN),
        (None, None) => {}
    }
}

/// Updates the gauges every `every`, on a thread of its own.
pub fn spawn(registry: Arc<Registry>, root: PathBuf, every: Duration) {
    std::thread::spawn(move || {
        let mut power = Power::new(registry);
        loop {
            power.update(&root);
            std::thread::sleep(every);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    static N: AtomicUsize = AtomicUsize::new(0);

    /// A directory laid out like `/sys/class/power_supply`, with the given `(relative path, content)` files.
    fn fixture(files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("freestar-power-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
        for (rel, content) in files {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, content).unwrap();
        }
        root
    }

    const ALL: [(&str, &str); 4] = [
        ("battery/capacity", "21\n"),
        ("battery/voltage_now", "3536000\n"),
        ("bq25890-charger/online", "1\n"),
        ("bq25890-charger/temp", "8\n"),
    ];

    #[test]
    fn all_four_readings_become_gauges() {
        let r = Registry::new();
        Power::new(r.clone()).update(&fixture(&ALL));
        let text = r.render();
        for want in [
            "freestar_battery_percent 21\n",
            "freestar_battery_volts 3.536\n",
            "freestar_charger_online 1\n",
            "freestar_charger_temperature_celsius 8\n",
        ] {
            assert!(text.contains(want), "missing {want:?} in {text}");
        }
    }

    #[test]
    fn a_reading_that_was_never_readable_is_not_exported_at_all() {
        let r = Registry::new();
        Power::new(r.clone()).update(&fixture(&ALL[..3])); // no charger temp file, as on a kernel without patch 0003
        let text = r.render();
        assert!(text.contains("freestar_battery_percent 21"));
        assert!(!text.contains("freestar_charger_temperature_celsius"), "{text}");
    }

    #[test]
    fn a_reading_that_stops_being_readable_becomes_nan_and_never_stays_stale() {
        let r = Registry::new();
        let mut p = Power::new(r.clone());
        let dir = fixture(&ALL);
        p.update(&dir);
        std::fs::remove_file(dir.join("battery/capacity")).unwrap();
        std::fs::write(dir.join("bq25890-charger/temp"), "not a number\n").unwrap();
        p.update(&dir);
        let text = r.render();
        assert!(text.contains("freestar_battery_percent NaN\n"), "{text}");
        assert!(text.contains("freestar_charger_temperature_celsius NaN\n"), "{text}");
        assert!(text.contains("freestar_battery_volts 3.536\n"), "the readable ones carry on: {text}");
    }

    #[test]
    fn a_negative_temperature_is_kept() {
        let r = Registry::new();
        let mut files = ALL.to_vec();
        files[3] = ("bq25890-charger/temp", "-3\n");
        Power::new(r.clone()).update(&fixture(&files));
        assert!(r.render().contains("freestar_charger_temperature_celsius -3\n"));
    }
}
