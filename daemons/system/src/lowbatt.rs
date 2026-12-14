// SPDX-License-Identifier: GPL-3.0-or-later
//! `--park-below PERCENT`: parks the scope once per low-battery episode. The gauge and the charger come from the kernel's power-supply files
//! (the same ones the metrics read); the park is stock's own `scope_park`.
use std::path::Path;

/// Re-arm when the gauge is back this far above the threshold.
const REARM_MARGIN: f64 = 5.0;

/// The latch: one park per low episode.
pub struct Guard {
    threshold: f64,
    latched: bool,
}

impl Guard {
    pub fn new(threshold: u8) -> Guard {
        Guard { threshold: threshold as f64, latched: false }
    }

    /// One reading. True when the scope should be parked now.
    /// A charger that is online ends the episode and never parks; an unreadable charger counts as not charging. An unreadable gauge never parks
    /// and leaves the latch alone. Once parked, the episode ends when the gauge is back `REARM_MARGIN` above the threshold.
    pub fn check(&mut self, percent: Option<f64>, online: Option<bool>) -> bool {
        if online == Some(true) {
            self.latched = false;
            return false;
        }
        let Some(p) = percent else { return false };
        if self.latched {
            if p >= self.threshold + REARM_MARGIN {
                self.latched = false;
            }
            return false;
        }
        p <= self.threshold
    }

    /// Stock accepted the park: do not park again until the episode is over.
    pub fn parked(&mut self) {
        self.latched = true;
    }
}

/// `5` gives `Some(5)`; anything outside 1 to 50, or not a whole number, gives `None`.
pub fn parse_percent(s: &str) -> Option<u8> {
    s.parse::<u8>().ok().filter(|p| (1..=50).contains(p))
}

fn read(root: &Path, rel: &str) -> Option<String> {
    Some(std::fs::read_to_string(root.join(rel)).ok()?.trim().to_string())
}

/// Reads the files under `root`, asks the guard, and calls `park` when it says so. `park` returns whether stock accepted.
pub fn tick(guard: &mut Guard, root: &Path, park: &mut dyn FnMut() -> bool) {
    let percent = read(root, "battery/capacity").and_then(|s| s.parse::<f64>().ok());
    let online = match read(root, "bq25890-charger/online").as_deref() {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    };
    if guard.check(percent, online) && park() {
        guard.parked();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_parks_at_the_threshold_and_not_one_percent_above() {
        let mut g = Guard::new(5);
        assert!(!g.check(Some(6.0), Some(false)));
        assert!(g.check(Some(5.0), Some(false)));
        assert!(Guard::new(5).check(Some(3.0), Some(false)));
    }

    #[test]
    fn it_parks_once_per_episode_after_stock_accepts() {
        let mut g = Guard::new(5);
        assert!(g.check(Some(5.0), Some(false)));
        g.parked();
        assert!(!g.check(Some(4.0), Some(false)));
        assert!(!g.check(Some(2.0), Some(false)));
    }

    #[test]
    fn a_park_stock_did_not_accept_is_tried_again() {
        let mut g = Guard::new(5);
        assert!(g.check(Some(4.0), Some(false)));
        assert!(g.check(Some(4.0), Some(false)), "not latched until parked() is called");
    }

    #[test]
    fn a_charger_that_is_online_means_no_park() {
        let mut g = Guard::new(5);
        assert!(!g.check(Some(2.0), Some(true)));
    }

    #[test]
    fn an_unreadable_charger_counts_as_not_charging() {
        let mut g = Guard::new(5);
        assert!(g.check(Some(2.0), None));
    }

    #[test]
    fn an_unreadable_gauge_never_parks_and_does_not_clear_the_latch() {
        let mut g = Guard::new(5);
        assert!(!g.check(None, Some(false)));
        assert!(g.check(Some(3.0), Some(false)));
        g.parked();
        assert!(!g.check(None, Some(false)));
        assert!(!g.check(Some(3.0), Some(false)), "still the same episode");
    }

    #[test]
    fn it_rearms_when_the_charger_comes_online() {
        let mut g = Guard::new(5);
        assert!(g.check(Some(3.0), Some(false)));
        g.parked();
        assert!(!g.check(Some(3.0), Some(true)));
        assert!(g.check(Some(3.0), Some(false)), "a new episode");
    }

    #[test]
    fn it_rearms_five_points_above_the_threshold_and_not_before() {
        let mut g = Guard::new(5);
        assert!(g.check(Some(3.0), Some(false)));
        g.parked();
        assert!(!g.check(Some(9.0), Some(false)));
        assert!(!g.check(Some(3.0), Some(false)), "9 is not high enough to end the episode");
        assert!(!g.check(Some(10.0), Some(false)));
        assert!(g.check(Some(5.0), Some(false)), "10 ended it");
    }

    #[test]
    fn the_percent_parser_takes_one_to_fifty() {
        assert_eq!(parse_percent("5"), Some(5));
        assert_eq!(parse_percent("1"), Some(1));
        assert_eq!(parse_percent("50"), Some(50));
        for bad in ["0", "51", "-1", "5.5", "", "five", "100"] {
            assert_eq!(parse_percent(bad), None, "{bad}");
        }
    }

    fn tree(capacity: Option<&str>, online: Option<&str>) -> std::path::PathBuf {
        let d = crate::test_support::tmpdir();
        std::fs::create_dir_all(d.join("battery")).unwrap();
        std::fs::create_dir_all(d.join("bq25890-charger")).unwrap();
        if let Some(c) = capacity {
            std::fs::write(d.join("battery/capacity"), c).unwrap();
        }
        if let Some(o) = online {
            std::fs::write(d.join("bq25890-charger/online"), o).unwrap();
        }
        d
    }

    #[test]
    fn tick_reads_the_kernel_files_and_parks_once() {
        let root = tree(Some("4\n"), Some("0\n"));
        let mut g = Guard::new(5);
        let mut calls = 0;
        tick(&mut g, &root, &mut || {
            calls += 1;
            true
        });
        tick(&mut g, &root, &mut || {
            calls += 1;
            true
        });
        assert_eq!(calls, 1);
    }

    #[test]
    fn tick_retries_a_park_that_failed() {
        let root = tree(Some("4"), Some("0"));
        let mut g = Guard::new(5);
        let mut calls = 0;
        tick(&mut g, &root, &mut || {
            calls += 1;
            false
        });
        tick(&mut g, &root, &mut || {
            calls += 1;
            true
        });
        tick(&mut g, &root, &mut || {
            calls += 1;
            true
        });
        assert_eq!(calls, 2);
    }

    #[test]
    fn tick_with_a_missing_or_garbled_gauge_or_a_charger_online_does_nothing() {
        for (cap, on) in [(None, Some("0")), (Some("lots"), Some("0")), (Some("2"), Some("1"))] {
            let root = tree(cap, on);
            let mut g = Guard::new(5);
            tick(&mut g, &root, &mut || panic!("must not park"));
        }
    }

    #[test]
    fn tick_with_no_charger_file_and_a_low_gauge_parks() {
        let root = tree(Some("3"), None);
        let mut g = Guard::new(5);
        let mut parked = false;
        tick(&mut g, &root, &mut || {
            parked = true;
            true
        });
        assert!(parked);
    }
}
