//! The sensor temperature, from the MPU-6500 IMU (`iio:device1` on the unit): stock's own source for `get_sensor_temperature`
//! and the temperature in its dark-library names. The SoC's thermal zone reads about 15 C higher and does not track it.
//!
//! `in_temp_raw` fails with EBUSY while the IIO buffer is on, and stock leaves the buffer on. A reader therefore switches the buffer
//! off, reads, and puts it back as it found it. Only call this while the stock imager is not running: it owns the IMU.
use std::io;
use std::path::{Path, PathBuf};

/// The IIO device's files, by name relative to its directory (a test supplies its own).
pub trait Files {
    fn read(&self, rel: &str) -> io::Result<String>;
    fn write(&self, rel: &str, value: &str) -> io::Result<()>;
}

/// A real IIO device directory.
pub struct Dir(pub PathBuf);

impl Files for Dir {
    fn read(&self, rel: &str) -> io::Result<String> {
        std::fs::read_to_string(self.0.join(rel))
    }
    fn write(&self, rel: &str, value: &str) -> io::Result<()> {
        std::fs::write(self.0.join(rel), value)
    }
}

/// The IIO device named `mpu6500` under `root` (`/sys/bus/iio/devices`).
pub fn find(root: &Path) -> Option<PathBuf> {
    std::fs::read_dir(root).ok()?.flatten().map(|e| e.path()).find(|p| std::fs::read_to_string(p.join("name")).is_ok_and(|n| n.trim() == "mpu6500"))
}

fn number(r: io::Result<String>) -> Option<f64> {
    r.ok()?.trim().parse().ok()
}

/// Degrees C: `(raw + offset) x scale / 1000`, checked on the unit 2026-12-12 against stock's own reading. None when anything cannot be read, or the
/// result is not a plausible temperature.
pub fn temperature(f: &dyn Files) -> Option<f64> {
    let (scale, offset) = (number(f.read("in_temp_scale"))?, number(f.read("in_temp_offset"))?);
    let raw = match f.read("in_temp_raw") {
        Ok(s) => s.trim().parse::<f64>().ok()?,
        Err(e) if e.raw_os_error() == Some(libc::EBUSY) => {
            let was = f.read("buffer/enable").ok()?;
            f.write("buffer/enable", "0").ok()?;
            let r = number(f.read("in_temp_raw"));
            // Always put the buffer back, whether or not the read worked.
            let _ = f.write("buffer/enable", was.trim());
            r?
        }
        Err(_) => return None,
    };
    let c = (raw + offset) * scale / 1000.0;
    (-40.0..=125.0).contains(&c).then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// An IIO directory whose `in_temp_raw` is busy while the buffer is on, as the unit's is.
    struct Fake {
        files: RefCell<HashMap<String, String>>,
        log: RefCell<Vec<String>>,
        busy_when_on: bool,
        fail_buffer_write: bool,
    }

    fn fake(raw: &str) -> Fake {
        let files = [("in_temp_scale", "2.995178"), ("in_temp_offset", "7011"), ("in_temp_raw", raw), ("buffer/enable", "1")];
        Fake { files: RefCell::new(files.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()), log: RefCell::new(vec![]), busy_when_on: true, fail_buffer_write: false }
    }

    impl Files for Fake {
        fn read(&self, rel: &str) -> io::Result<String> {
            self.log.borrow_mut().push(format!("read {rel}"));
            let files = self.files.borrow();
            if rel == "in_temp_raw" && self.busy_when_on && files["buffer/enable"] == "1" {
                return Err(io::Error::from_raw_os_error(libc::EBUSY));
            }
            files.get(rel).cloned().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
        }
        fn write(&self, rel: &str, value: &str) -> io::Result<()> {
            self.log.borrow_mut().push(format!("write {rel}={value}"));
            if self.fail_buffer_write {
                return Err(io::Error::from_raw_os_error(libc::EACCES));
            }
            self.files.borrow_mut().insert(rel.to_string(), value.to_string());
            Ok(())
        }
    }

    #[test]
    fn it_reads_the_temperature_the_way_stock_does() {
        // Seen on the unit 2026-12-12: raw 1175 is 24.52 C, between stock's own 24.50 and 24.57.
        let t = temperature(&fake("1175\n")).unwrap();
        assert!((t - 24.52).abs() < 0.01, "{t}");
    }

    #[test]
    fn a_busy_buffer_is_switched_off_for_the_read_and_put_back() {
        let f = fake("1175");
        assert!(temperature(&f).is_some());
        assert_eq!(f.files.borrow()["buffer/enable"], "1", "left as it was found");
        let writes: Vec<String> = f.log.borrow().iter().filter(|l| l.starts_with("write")).cloned().collect();
        assert_eq!(writes, ["write buffer/enable=0", "write buffer/enable=1"]);
    }

    #[test]
    fn a_buffer_that_was_off_is_not_touched() {
        let f = fake("1175");
        f.files.borrow_mut().insert("buffer/enable".into(), "0".into());
        assert!(temperature(&f).is_some());
        assert!(f.log.borrow().iter().all(|l| !l.starts_with("write")), "{:?}", f.log.borrow());
    }

    #[test]
    fn a_buffer_that_cannot_be_switched_off_gives_no_reading_and_no_guess() {
        let mut f = fake("1175");
        f.fail_buffer_write = true;
        assert_eq!(temperature(&f), None);
    }

    #[test]
    fn a_failed_read_still_puts_the_buffer_back() {
        let f = fake("not a number");
        assert_eq!(temperature(&f), None);
        assert_eq!(f.files.borrow()["buffer/enable"], "1");
    }

    #[test]
    fn other_errors_and_implausible_values_give_nothing() {
        let f = fake("1175");
        f.files.borrow_mut().remove("in_temp_scale");
        assert_eq!(temperature(&f), None);
        for raw in ["-30000", "200000"] {
            assert_eq!(temperature(&fake(raw)), None, "{raw}");
        }
    }

    #[test]
    fn the_device_is_found_by_its_name() {
        let root = std::env::temp_dir().join(format!("freestar-iio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (dev, name) in [("iio:device0", "ak09915"), ("iio:device1", "mpu6500")] {
            std::fs::create_dir_all(root.join(dev)).unwrap();
            std::fs::write(root.join(dev).join("name"), format!("{name}\n")).unwrap();
        }
        assert_eq!(find(&root), Some(root.join("iio:device1")));
        assert_eq!(find(Path::new("/nonexistent-freestar-iio")), None);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
