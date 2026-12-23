// SPDX-License-Identifier: GPL-3.0-or-later
//! "Do not disturb" (`dark_mode`) under the hand-over: stock switches the lamps off in its views, and while the camera is handed over the
//! views are ours, so the front does it. `docs/superpowers/specs/2026-12-23-dark-mode-lamps-design.md`.
use crate::backend::{call, CALL_TIMEOUT};
use crate::events::Hub;
use serde_json::{json, Value};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

/// The lamps: the power lamp's mode, and the level of each battery lamp that is a plain output (`None`: left alone).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Saved {
    pub(crate) power: String,
    pub(crate) battery: [Option<u32>; 4],
}

pub(crate) trait Lamps {
    fn read(&mut self) -> Option<Saved>;
    fn write(&mut self, s: &Saved);
}

/// One pass. While `dark`, the lamps are written off every time (stock runs underneath and may light them); what they were is kept in
/// `state`, which also restores them after a restart.
pub(crate) fn tick(lamps: &mut dyn Lamps, dark: bool, state: &Path) {
    let kept: Option<Saved> = std::fs::read(state).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if dark {
        let Some(was) = kept.or_else(|| {
            let was = lamps.read()?;
            // without the file the lamps could not be restored after a restart, so they are left on
            std::fs::write(state, serde_json::to_vec(&was).ok()?).ok()?;
            Some(was)
        }) else {
            return;
        };
        lamps.write(&Saved { power: "0".into(), battery: was.battery.map(|level| level.map(|_| 0)) });
    } else if let Some(was) = kept {
        lamps.write(&was);
        let _ = std::fs::remove_file(state);
    }
}

pub(crate) fn daemons_working(stack: Option<&Value>, view: Option<&Value>) -> bool {
    stack.is_some_and(|s| s["state"] == "working") || view.is_some_and(|v| v["View"]["state"] == "working")
}

/// `pwrled_gpio` and channels 1 to 4 of `pwm_gpio` (`docs/specs/drivers/`).
struct Devices {
    gpio: File,
}

const POWER: &str = "/dev/pwrled-misc";
const GPIO: &str = "/dev/pwm-gpio-misc";
const GET_MODE: u32 = 0x8008_4301;
const GET_LEVEL: u32 = 0x4008_4307;
const SET_LEVEL: u32 = 0x4008_4308;
/// The `pwm_gpio` mode of a plain output.
const OUTPUT: u32 = 1;

impl Devices {
    fn ioctl(&self, request: u32, index: u32, value: u32) -> Option<u32> {
        let mut arg = [index, value];
        // SAFETY: each of these three requests reads or writes exactly two u32 (the driver's work_mode and gpio_level)
        let r = unsafe { libc::ioctl(self.gpio.as_raw_fd(), request as _, arg.as_mut_ptr()) };
        (r == 0).then_some(arg[1])
    }
}

impl Lamps for Devices {
    fn read(&mut self) -> Option<Saved> {
        let mut power = String::new();
        File::open(POWER).ok()?.take(20).read_to_string(&mut power).ok()?;
        let battery = [1, 2, 3, 4].map(|i| if self.ioctl(GET_MODE, i, 0) == Some(OUTPUT) { self.ioctl(GET_LEVEL, i, 0) } else { None });
        Some(Saved { power: power.trim().to_owned(), battery })
    }

    fn write(&mut self, s: &Saved) {
        // the driver compares the whole payload, so no newline
        let _ = OpenOptions::new().write(true).open(POWER).and_then(|mut f| f.write_all(s.power.as_bytes()));
        for (i, level) in (1..).zip(s.battery) {
            if let Some(level) = level {
                self.ioctl(SET_LEVEL, i, level);
            }
        }
    }
}

const EVERY: Duration = Duration::from_secs(2);

/// The thread's body. Returns at once where the lamp devices are not there (the host).
pub(crate) fn run(flag: PathBuf, stack: PathBuf, view: PathBuf, state: PathBuf, hub: Arc<Hub>) {
    let Ok(gpio) = OpenOptions::new().read(true).write(true).open(GPIO) else { return };
    let mut lamps = Devices { gpio };
    loop {
        std::thread::sleep(EVERY);
        let ask = |socket: &Path, method: &str| call(socket, method, &json!({}), CALL_TIMEOUT).ok().and_then(|r| r.get("result").cloned());
        let observing = flag.exists()
            && (hub.goto_running.load(Ordering::SeqCst)
                || hub.initializing.load(Ordering::SeqCst)
                || hub.restarting()
                || daemons_working(ask(&stack, "get_stack_state").as_ref(), ask(&view, "get_view_state").as_ref()));
        let dark = observing
            && hub.stock.get().and_then(|s| crate::initialize::stock_call(*s, "get_setting", json!({}))).is_some_and(|v| v["dark_mode"] == true);
        tick(&mut lamps, dark, &state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Fake {
        now: Saved,
        writes: usize,
    }

    impl Lamps for Fake {
        fn read(&mut self) -> Option<Saved> {
            Some(self.now.clone())
        }
        fn write(&mut self, s: &Saved) {
            self.now = s.clone();
            self.writes += 1;
        }
    }

    fn lit() -> Saved {
        Saved { power: "3".into(), battery: [Some(1), Some(1), Some(0), None] }
    }

    fn state_file(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("freestar-lamps-{tag}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn dark_saves_and_switches_off_again_and_again_and_then_restores() {
        let file = state_file("cycle");
        let mut l = Fake { now: lit(), writes: 0 };
        tick(&mut l, false, &file);
        assert_eq!((l.writes, file.exists()), (0, false), "nothing to do while not observing");
        tick(&mut l, true, &file);
        assert_eq!(l.now, Saved { power: "0".into(), battery: [Some(0), Some(0), Some(0), None] });
        l.now = lit(); // stock writes them back
        tick(&mut l, true, &file);
        assert_eq!(l.now.power, "0", "off again, and what was saved is not overwritten by stock's");
        tick(&mut l, false, &file);
        assert_eq!((l.now.clone(), file.exists()), (lit(), false));
    }

    #[test]
    fn what_a_front_that_died_left_dark_is_restored() {
        let file = state_file("restart");
        tick(&mut Fake { now: lit(), writes: 0 }, true, &file);
        let mut after = Fake { now: Saved { power: "0".into(), battery: [Some(0); 4] }, writes: 0 };
        tick(&mut after, false, &file);
        assert_eq!(after.now, lit());
    }

    #[test]
    fn a_view_runs_when_either_daemon_says_working() {
        let idle = json!({"state": "cancel"});
        let view = |s: &str| json!({"View": {"state": s}});
        assert!(!daemons_working(Some(&idle), Some(&view("cancel"))));
        assert!(daemons_working(Some(&idle), Some(&view("working"))));
        assert!(daemons_working(Some(&json!({"state": "working"})), None));
        assert!(!daemons_working(None, None));
    }
}
