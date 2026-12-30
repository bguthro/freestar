// SPDX-License-Identifier: GPL-3.0-or-later
//! The S50's filter wheel on `/dev/pwm-gpio-misc` (`docs/specs/drivers/pwm_gpio.md`, "Filter wheel"). Three positions, no sensor: every
//! move starts by driving to a known end, and the position is only remembered. Only channels 8, 9 and 12 are ever touched: channel 7 on
//! the same device powers the mount controller.

use std::time::Duration;

pub const SELECT: u32 = 12;
pub const DRIVE: u32 = 9;
pub const DRIVE_BACK: u32 = 8;

/// A channel of the GPIO device as an output at a level.
pub trait Gpio {
    fn set(&mut self, channel: u32, level: u32) -> Result<(), &'static str>;
}

pub struct Wheel<G: Gpio> {
    gpio: G,
    position: Option<u32>,
    pub select_wait: Duration,
    pub drive_wait: Duration,
}

impl<G: Gpio> Wheel<G> {
    pub fn new(gpio: G) -> Self {
        Wheel { gpio, position: None, select_wait: Duration::from_millis(200), drive_wait: Duration::from_millis(440) }
    }

    /// Where the last completed move left it: 0 dark, 1 IR-cut, 2 light-pollution. `None` before the first one and after a failed one.
    pub fn position(&self) -> Option<u32> {
        self.position
    }

    pub fn move_to(&mut self, target: u32) -> Result<(), &'static str> {
        let pulses: &[(u32, u32)] = match target {
            0 => &[(0, 0)],
            1 => &[(0, 1), (1, 1)],
            2 => &[(0, 1), (1, 0)],
            _ => return Err("no such wheel position"),
        };
        self.position = None;
        for &(select, direction) in pulses {
            let result = self.pulse(select, direction);
            // Released whatever happened: the motor is never left driven.
            let released = self.gpio.set(DRIVE, 0).and(self.gpio.set(DRIVE_BACK, 0));
            result.and(released)?;
        }
        self.position = Some(target);
        Ok(())
    }

    fn pulse(&mut self, select: u32, direction: u32) -> Result<(), &'static str> {
        self.gpio.set(SELECT, select)?;
        std::thread::sleep(self.select_wait);
        self.gpio.set(DRIVE, direction)?;
        self.gpio.set(DRIVE_BACK, 1 - direction)?;
        std::thread::sleep(self.drive_wait);
        Ok(())
    }
}

/// The `pwm-gpio` driver's device node.
pub struct PwmGpio(std::fs::File);

// SET_MODE and SET_LEVEL of docs/specs/drivers/pwm_gpio.md: magic 'C' (0x43), an index and a value, 8 bytes.
const SET_MODE: u32 = 0x4008_4302;
const SET_LEVEL: u32 = 0x4008_4308;

impl PwmGpio {
    pub fn open(path: &str) -> Result<PwmGpio, &'static str> {
        std::fs::OpenOptions::new().read(true).write(true).open(path).map(PwmGpio).map_err(|_| "wheel device not available")
    }
}

impl Gpio for PwmGpio {
    fn set(&mut self, channel: u32, level: u32) -> Result<(), &'static str> {
        use std::os::fd::AsRawFd;
        for (request, value) in [(SET_MODE, 1), (SET_LEVEL, level)] {
            let arg = [channel, value];
            // SAFETY: the request takes two u32, which `arg` is.
            if unsafe { libc::ioctl(self.0.as_raw_fd(), request as _, arg.as_ptr()) } < 0 {
                return Err("wheel ioctl failed");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        log: Vec<String>,
        /// The write (counted from 0) that fails.
        fail_at: Option<usize>,
    }
    impl Gpio for Fake {
        fn set(&mut self, channel: u32, level: u32) -> Result<(), &'static str> {
            self.log.push(format!("{channel} {level}"));
            if self.fail_at == Some(self.log.len() - 1) {
                Err("write failed")
            } else {
                Ok(())
            }
        }
    }

    fn rig(fail_at: Option<usize>) -> Wheel<Fake> {
        let mut w = Wheel::new(Fake { log: vec![], fail_at });
        w.select_wait = Duration::ZERO;
        w.drive_wait = Duration::ZERO;
        w
    }

    #[test]
    fn each_target_runs_its_pulses() {
        for (target, want) in [
            (0, vec!["12 0", "9 0", "8 1", "9 0", "8 0"]),
            (1, vec!["12 0", "9 1", "8 0", "9 0", "8 0", "12 1", "9 1", "8 0", "9 0", "8 0"]),
            (2, vec!["12 0", "9 1", "8 0", "9 0", "8 0", "12 1", "9 0", "8 1", "9 0", "8 0"]),
        ] {
            let mut w = rig(None);
            w.move_to(target).unwrap();
            assert_eq!(w.gpio.log, want, "to {target}");
            assert_eq!(w.position(), Some(target));
        }
    }

    #[test]
    fn a_position_over_2_is_refused_before_anything_is_driven() {
        let mut w = rig(None);
        assert!(w.move_to(3).is_err());
        assert!(w.gpio.log.is_empty());
    }

    #[test]
    fn a_failed_write_releases_the_motor_and_forgets_the_position() {
        let mut w = rig(None);
        w.move_to(1).unwrap();
        w.gpio.log.clear();
        w.gpio.fail_at = Some(2);
        assert!(w.move_to(2).is_err());
        assert_eq!(w.gpio.log[w.gpio.log.len() - 2..], ["9 0", "8 0"]);
        assert_eq!(w.position(), None);
    }

    #[test]
    fn the_waits_are_stocks() {
        let w = Wheel::new(Fake::default());
        assert_eq!((w.select_wait, w.drive_wait), (Duration::from_millis(200), Duration::from_millis(440)));
    }
}
