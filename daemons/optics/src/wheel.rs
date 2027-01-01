// SPDX-License-Identifier: GPL-3.0-or-later
//! The S50's filter wheel on `/dev/pwm-gpio-misc` (`docs/specs/drivers/pwm_gpio.md`, "Filter wheel"). Three positions, no sensor: every
//! move starts by driving to a known end, and the position is only remembered. Only channels 8, 9 and 12 are ever touched: channel 7 on
//! the same device powers the mount controller.

use std::path::Path;
use std::time::Duration;

pub const SELECT: u32 = 12;
pub const DRIVE: u32 = 9;
pub const DRIVE_BACK: u32 = 8;

/// A channel of the GPIO device as an output at a level.
pub trait Gpio {
    fn set(&mut self, channel: u32, level: u32) -> Result<(), &'static str>;
    /// Hold the motor's supply on, or let it go. The S50's wheel only turns while the image sensor is powered (seen on the unit,
    /// 2026-12-30): without it the lines toggle and nothing moves.
    fn power(&mut self, on: bool) -> Result<(), &'static str>;
}

/// The sensor driver's devices: writing `power/control` through runtime PM powers the sensor without streaming from it.
const SENSOR: &str = "/sys/bus/i2c/drivers/imx462";

fn sensor_power(driver: &Path, on: bool) -> Result<(), &'static str> {
    let mut found = false;
    for device in std::fs::read_dir(driver).map_err(|_| "no sensor to power the wheel")?.flatten() {
        let control = device.path().join("power/control");
        if control.is_file() {
            std::fs::write(control, if on { "on" } else { "auto" }).map_err(|_| "cannot power the sensor for the wheel")?;
            found = true;
        }
    }
    found.then_some(()).ok_or("no sensor to power the wheel")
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
        self.gpio.power(true)?;
        let driven = self.drive(pulses);
        let off = self.gpio.power(false);
        driven.and(off)?;
        self.position = Some(target);
        Ok(())
    }

    /// Lets the motor and the sensor's power go, after a daemon that died in a move.
    pub fn release(&mut self) -> Result<(), &'static str> {
        let released = self.gpio.set(DRIVE, 0).and(self.gpio.set(DRIVE_BACK, 0));
        released.and(self.gpio.power(false))
    }

    fn drive(&mut self, pulses: &[(u32, u32)]) -> Result<(), &'static str> {
        for &(select, direction) in pulses {
            let result = self.pulse(select, direction);
            // Released whatever happened: the motor is never left driven.
            let released = self.gpio.set(DRIVE, 0).and(self.gpio.set(DRIVE_BACK, 0));
            result.and(released)?;
        }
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
    fn power(&mut self, on: bool) -> Result<(), &'static str> {
        sensor_power(Path::new(SENSOR), on)
    }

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
        fn power(&mut self, on: bool) -> Result<(), &'static str> {
            self.log.push(format!("power {}", if on { "on" } else { "off" }));
            if self.fail_at == Some(self.log.len() - 1) {
                Err("power failed")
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
            (0, vec!["power on", "12 0", "9 0", "8 1", "9 0", "8 0", "power off"]),
            (1, vec!["power on", "12 0", "9 1", "8 0", "9 0", "8 0", "12 1", "9 1", "8 0", "9 0", "8 0", "power off"]),
            (2, vec!["power on", "12 0", "9 1", "8 0", "9 0", "8 0", "12 1", "9 0", "8 1", "9 0", "8 0", "power off"]),
        ] {
            let mut w = rig(None);
            w.move_to(target).unwrap();
            assert_eq!(w.gpio.log, want, "to {target}");
            assert_eq!(w.position(), Some(target));
        }
    }

    #[test]
    fn the_sensor_is_powered_around_a_move_and_released_after_a_failed_one() {
        // the wheel's motor is dead unless the sensor has power
        let mut w = rig(None);
        w.move_to(0).unwrap();
        assert_eq!((w.gpio.log.first().unwrap().as_str(), w.gpio.log.last().unwrap().as_str()), ("power on", "power off"));
        w.gpio.log.clear();
        w.gpio.fail_at = Some(2);
        assert!(w.move_to(2).is_err());
        assert_eq!(w.gpio.log.last().unwrap(), "power off");
    }

    #[test]
    fn a_wheel_that_cannot_be_powered_is_not_driven_and_says_so() {
        let mut w = rig(Some(0));
        assert!(w.move_to(1).is_err());
        assert_eq!((w.gpio.log, w.position), (vec!["power on".to_string()], None));
    }

    #[test]
    fn sensor_power_is_held_through_runtime_pm() {
        let d = std::env::temp_dir().join(format!("freestar-sensor-power-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("5-001a/power")).unwrap();
        std::fs::write(d.join("5-001a/power/control"), "auto").unwrap();
        sensor_power(&d, true).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("5-001a/power/control")).unwrap(), "on");
        sensor_power(&d, false).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("5-001a/power/control")).unwrap(), "auto");
        std::fs::remove_dir_all(&d).unwrap();
        assert!(sensor_power(&d, true).is_err(), "no sensor: not silently a success");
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
        w.gpio.fail_at = Some(3);
        assert!(w.move_to(2).is_err());
        assert_eq!(w.gpio.log[w.gpio.log.len() - 3..], ["9 0", "8 0", "power off"]);
        assert_eq!(w.position(), None);
    }

    #[test]
    fn release_lets_the_motor_and_the_sensor_go_without_moving() {
        let mut w = rig(None);
        w.release().unwrap();
        assert_eq!(w.gpio.log, ["9 0", "8 0", "power off"]);
    }

    #[test]
    fn the_waits_are_stocks() {
        let w = Wheel::new(Fake::default());
        assert_eq!((w.select_wait, w.drive_wait), (Duration::from_millis(200), Duration::from_millis(440)));
    }
}
