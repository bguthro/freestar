//! The bias and flat masters: `<album>/calibration/bias.fit`, `flat_IR.fit` and `flat_LP.fit`, one of each, and the enable flags the
//! app sets (`calib.json` beside them).

use crate::calibrate::Mosaic;
use crate::error::StackError;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const DIR: &str = "calibration";
const FLAGS: &str = "calib.json";

/// A calibration master; the names are the `type` values of stock's `CreateCalibFrame` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bias,
    FlatIr,
    FlatLp,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Bias, Kind::FlatIr, Kind::FlatLp];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Bias => "bias",
            Kind::FlatIr => "flat_IR",
            Kind::FlatLp => "flat_LP",
        }
    }

    /// The flat for the filter in place.
    pub fn flat(lp: bool) -> Kind {
        if lp { Kind::FlatLp } else { Kind::FlatIr }
    }

    /// The master's name relative to the album.
    pub fn file(self) -> String {
        format!("{DIR}/{}.fit", self.name())
    }
}

/// Writes the master of `kind`, in place of the one before it (by a rename, so a reader never sees half a file); its name relative to
/// the album.
pub fn write(album: &Path, kind: Kind, m: &Mosaic, count: u32, exposure_s: f64, gain: u32) -> Result<String, StackError> {
    let path = album.join(kind.file());
    std::fs::create_dir_all(album.join(DIR)).map_err(|_| StackError::WriteFailed)?;
    let part = PathBuf::from(format!("{}.part", path.display()));
    let filter = if kind == Kind::Bias { "bias" } else { "flat" };
    std::fs::write(&part, crate::darks::master_bytes(m, count, exposure_s, gain, None, "Freestar calib", filter))
        .and_then(|()| std::fs::rename(&part, &path))
        .map_err(|_| StackError::WriteFailed)?;
    Ok(kind.file())
}

/// The master of `kind`, if there is one that reads.
pub fn read(album: &Path, kind: Kind) -> Option<Mosaic> {
    crate::darks::read(&album.join(kind.file()))
}

/// Removes every master. A master or a folder that is not there is not an error.
pub fn remove_all(album: &Path) -> Result<(), StackError> {
    for kind in Kind::ALL {
        match std::fs::remove_file(album.join(kind.file())) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(StackError::WriteFailed),
            _ => {}
        }
    }
    Ok(())
}

/// Which calibration frames a stack uses, as `set_calib_frame` left them. All on until one is switched off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enabled {
    pub dark: bool,
    pub bias: bool,
    pub flat: bool,
}

impl Enabled {
    /// The stored flags; a missing or unreadable file, or a missing flag, reads as on.
    pub fn load(album: &Path) -> Enabled {
        let v: Value = std::fs::read_to_string(album.join(DIR).join(FLAGS)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        let on = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(true);
        Enabled { dark: on("dark"), bias: on("bias"), flat: on("flat") }
    }

    pub fn save(&self, album: &Path) -> Result<(), StackError> {
        std::fs::create_dir_all(album.join(DIR)).map_err(|_| StackError::WriteFailed)?;
        std::fs::write(album.join(DIR).join(FLAGS), json!({"dark": self.dark, "bias": self.bias, "flat": self.flat}).to_string()).map_err(|_| StackError::WriteFailed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("freestar-calib-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_new_master_replaces_the_old_one_under_its_fixed_name() {
        let a = album("replace");
        assert!(read(&a, Kind::Bias).is_none());
        let m = |v: u16| Mosaic { width: 4, height: 2, data: vec![v; 8] };
        assert_eq!(write(&a, Kind::Bias, &m(480), 9, 0.001, 80).unwrap(), "calibration/bias.fit");
        write(&a, Kind::Bias, &m(500), 9, 0.001, 80).unwrap();
        assert_eq!(read(&a, Kind::Bias).unwrap(), m(500));
        assert_eq!(write(&a, Kind::flat(true), &m(20000), 9, 0.02, 80).unwrap(), "calibration/flat_LP.fit");
        assert_eq!(Kind::flat(false).file(), "calibration/flat_IR.fit");
        assert!(read(&a, Kind::FlatIr).is_none(), "the other filter has no flat");
        let mut left: Vec<String> = std::fs::read_dir(a.join(DIR)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into()).collect();
        left.sort();
        assert_eq!(left, vec!["bias.fit", "flat_LP.fit"], "no part file is left behind");
        let head = String::from_utf8_lossy(&std::fs::read(a.join("calibration/flat_LP.fit")).unwrap()[..2880]).to_string();
        assert!(head.contains("FILTER  = 'flat    '") && head.contains("STACKCNT=                    9") && !head.contains("CCD-TEMP"), "{head}");
        std::fs::remove_dir_all(&a).unwrap();
    }

    #[test]
    fn removing_every_master_leaves_the_flags_and_a_missing_library_is_no_error() {
        let a = album("remove");
        assert_eq!(remove_all(&a), Ok(()));
        let m = Mosaic { width: 2, height: 2, data: vec![1; 4] };
        for k in Kind::ALL {
            write(&a, k, &m, 9, 0.01, 80).unwrap();
        }
        Enabled { dark: true, bias: true, flat: false }.save(&a).unwrap();
        assert_eq!(remove_all(&a), Ok(()));
        assert!(Kind::ALL.iter().all(|k| read(&a, *k).is_none()));
        assert!(!Enabled::load(&a).flat);
        std::fs::remove_dir_all(&a).unwrap();
    }

    #[test]
    fn the_flags_are_on_until_switched_off_and_a_broken_file_reads_as_on() {
        let a = album("flags");
        let all = Enabled { dark: true, bias: true, flat: true };
        assert_eq!(Enabled::load(&a), all);
        let off = Enabled { dark: false, bias: true, flat: false };
        off.save(&a).unwrap();
        assert_eq!(Enabled::load(&a), off);
        std::fs::write(a.join(DIR).join(FLAGS), "{not json").unwrap();
        assert_eq!(Enabled::load(&a), all);
        std::fs::write(a.join(DIR).join(FLAGS), r#"{"flat": false, "bias": "yes"}"#).unwrap();
        assert_eq!(Enabled::load(&a), Enabled { dark: true, bias: true, flat: false });
        std::fs::remove_dir_all(&a).unwrap();
    }
}
