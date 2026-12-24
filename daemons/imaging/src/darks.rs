//! The dark library, in stock's layout: `<album>/darklibrary/<N>s/MasterDark_<count>_<exposure>s_<temp>C_<stamp>.fit`.

use crate::calibrate::Mosaic;
use crate::error::StackError;
use std::path::{Path, PathBuf};

/// One master dark in the library.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub count: u32,
    pub exposure_s: f64,
    pub temp_c: f64,
}

pub const DIR: &str = "darklibrary";

/// `MasterDark_5_10.0s_17.4C_20261211-212221.fit` into its parts.
pub fn parse_name(name: &str) -> Option<(u32, f64, f64)> {
    let stem = name.strip_suffix(".fit")?.strip_prefix("MasterDark_")?;
    let mut p = stem.split('_');
    let count = p.next()?.parse().ok()?;
    let exposure = p.next()?.strip_suffix('s')?.parse().ok()?;
    let temp = p.next()?.strip_suffix('C')?.parse().ok()?;
    p.next()?;
    Some((count, exposure, temp))
}

pub fn master_name(count: u32, exposure_s: f64, temp_c: f64, stamp: &str) -> String {
    // Stock writes one decimal (`10.0`); a short exposure keeps up to three so 10 ms is not `0.0`.
    let mut e = format!("{exposure_s:.3}");
    while e.ends_with('0') && !e.ends_with(".0") {
        e.pop();
    }
    format!("MasterDark_{count}_{e}s_{temp_c:.1}C_{stamp}.fit")
}

/// The folder an exposure's darks live in: `10s` for 10 s, `500ms` below a second.
pub fn folder_for(exposure_s: f64) -> String {
    if exposure_s >= 1.0 && exposure_s.fract() == 0.0 {
        format!("{}s", exposure_s as u64)
    } else {
        format!("{}ms", (exposure_s * 1000.0).round() as u64)
    }
}

/// Every master dark under `<album>/darklibrary`, sorted by exposure, then temperature.
pub fn list(album: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    let Ok(dirs) = std::fs::read_dir(album.join(DIR)) else { return out };
    for d in dirs.flatten() {
        let Ok(files) = std::fs::read_dir(d.path()) else { continue };
        for f in files.flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            if let Some((count, exposure_s, temp_c)) = parse_name(&name) {
                out.push(Entry { path: f.path(), count, exposure_s, temp_c });
            }
        }
    }
    out.sort_by(|a, b| a.exposure_s.total_cmp(&b.exposure_s).then(a.temp_c.total_cmp(&b.temp_c)));
    out
}

/// The `GAIN` a master was made at, from its FITS header; None when the file or the key cannot be read.
fn gain_of(path: &Path) -> Option<u32> {
    freestar_solver::fits::read_frame(path).ok()?.header.gain
}

/// The master dark for `exposure_s` and `gain` nearest `temp_c` (any, when the temperature is unknown: the newest by name). A master whose
/// header gain is readable and different is never picked, however close its temperature; one whose gain cannot be read stays eligible.
pub fn pick(album: &Path, exposure_s: f64, temp_c: Option<f64>, gain: u32) -> Option<Entry> {
    ordered(album, exposure_s, temp_c, gain).into_iter().next()
}

/// The first master `pick` would take that can also be read, with its pixels: a half-written master is skipped for the next nearest, and
/// is never the answer to "is there a dark" (review R12).
pub fn pick_readable(album: &Path, exposure_s: f64, temp_c: Option<f64>, gain: u32) -> Option<(Entry, Mosaic)> {
    ordered(album, exposure_s, temp_c, gain).into_iter().find_map(|e| read(&e.path).map(|m| (e, m)))
}

/// The masters for `exposure_s` and `gain`, nearest `temp_c` first (newest name first when the temperature is unknown).
fn ordered(album: &Path, exposure_s: f64, temp_c: Option<f64>, gain: u32) -> Vec<Entry> {
    let mut same: Vec<Entry> = list(album)
        .into_iter()
        .filter(|e| (e.exposure_s - exposure_s).abs() < 0.0005)
        .filter(|e| gain_of(&e.path).is_none_or(|g| g == gain))
        .collect();
    match temp_c {
        Some(t) => same.sort_by(|a, b| (a.temp_c - t).abs().total_cmp(&(b.temp_c - t).abs())),
        None => same.sort_by(|a, b| b.path.file_name().cmp(&a.path.file_name())),
    }
    same
}

/// The FITS bytes of a master dark mosaic, stock orientation: `FILTER` `dark`, the count, exposure, gain and sensor temperature.
pub fn to_bytes(m: &Mosaic, count: u32, exposure_s: f64, gain: u32, temp_c: f64) -> Vec<u8> {
    master_bytes(m, count, exposure_s, gain, Some(temp_c), "Freestar darks", "dark")
}

/// The FITS bytes of any master mosaic (a dark, a bias, a flat): `filter` is its `FILTER` card, and the temperature card is left out when unknown.
pub fn master_bytes(m: &Mosaic, count: u32, exposure_s: f64, gain: u32, temp_c: Option<f64>, creator: &str, filter: &str) -> Vec<u8> {
    let card = |s: String| format!("{s:<80}");
    let int = |k: &str, v: i64, c: &str| card(format!("{k:<8}= {v:>20} / {c}"));
    let flt = |k: &str, v: f64, c: &str| {
        let mut t = format!("{v}");
        if !t.contains('.') && !t.contains('e') {
            t.push('.');
        }
        card(format!("{k:<8}= {t:>20} / {c}"))
    };
    let st = |k: &str, v: &str, c: &str| card(format!("{k:<8}= {:<20} / {c}", format!("'{v:<8}'")));
    let mut cards = vec![
        card(format!("{:<8}= {:>20} / {}", "SIMPLE", "T", "file does conform to FITS standard")),
        int("BITPIX", 16, "number of bits per data pixel"),
        int("NAXIS", 2, "number of data axes"),
        int("NAXIS1", m.width as i64, "length of data axis 1"),
        int("NAXIS2", m.height as i64, "length of data axis 2"),
        int("BZERO", 32768, "offset data range to that of unsigned short"),
        int("BSCALE", 1, "default scaling factor"),
        st("CREATOR", creator, "Capture software"),
        int("XBINNING", 1, "Camera X Bin"),
        int("YBINNING", 1, "Camera Y Bin"),
        int("STACKCNT", count as i64, "Stack frames"),
        flt("EXPOSURE", exposure_s, "Exposure time in seconds"),
        flt("EXPTIME", exposure_s, "Exposure time in seconds"),
        st("FILTER", filter, "Filter used when taking image"),
        st("BAYERPAT", "GRBG", "Bayer pattern"),
        int("GAIN", gain as i64, "Gain Value"),
    ];
    if let Some(t) = temp_c {
        cards.push(flt("CCD-TEMP", t, "sensor temperature in C"));
    }
    let mut out = Vec::new();
    for c in &cards {
        out.extend_from_slice(c.as_bytes());
    }
    out.extend_from_slice(format!("{:<80}", "END").as_bytes());
    out.resize(out.len().div_ceil(2880) * 2880, b' ');
    for &v in &m.data {
        out.extend_from_slice(&((v as i32 - 32768) as i16).to_be_bytes());
    }
    out.resize(out.len().div_ceil(2880) * 2880, 0);
    out
}

/// The four color sites of a dark read the same (equal on every master measured); light reaches them unequally through the filters.
/// Light strong enough to clip them all leaves them equal, so a dark is also never above a quarter of full scale (masters read about 480).
pub fn has_light(m: &Mosaic) -> bool {
    let medians = [(0, 0), (0, 1), (1, 0), (1, 1)].map(|(x, y)| {
        let mut site: Vec<u16> = m.data.chunks(m.width).skip(y).step_by(2).flat_map(|row| row.iter().skip(x).step_by(2).copied()).collect();
        let mid = site.len() / 2;
        *site.select_nth_unstable(mid).1
    });
    let (low, high) = (medians.iter().min().unwrap(), medians.iter().max().unwrap());
    *high > 16384 || high - low > 32
}

/// Writes the master as a new file in its exposure's folder; the name relative to the album.
pub fn write_master(album: &Path, m: &Mosaic, count: u32, exposure_s: f64, gain: u32, temp_c: f64, stamp: &str) -> Result<String, StackError> {
    let dir = album.join(DIR).join(folder_for(exposure_s));
    std::fs::create_dir_all(&dir).map_err(|_| StackError::WriteFailed)?;
    let name = master_name(count, exposure_s, temp_c, stamp);
    crate::fits::write_new(&dir.join(&name), &to_bytes(m, count, exposure_s, gain, temp_c))?;
    Ok(format!("{DIR}/{}/{name}", folder_for(exposure_s)))
}

/// Reads a master back as a mosaic.
pub fn read(path: &Path) -> Option<Mosaic> {
    let f = freestar_solver::fits::read_frame(path).ok()?;
    Some(Mosaic { width: f.width, height: f.height, data: f.pixels })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("freestar-darks-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn light_that_saturates_every_color_site_is_still_light() {
        let m = |v: u16| Mosaic { width: 4, height: 2, data: vec![v; 8] };
        assert!(has_light(&m(65535)));
        assert!(!has_light(&m(480)));
    }

    #[test]
    fn names_round_trip_and_stock_names_parse() {
        assert_eq!(parse_name("MasterDark_5_10.0s_17.4C_20261211-212221.fit"), Some((5, 10.0, 17.4)));
        assert_eq!(parse_name("MasterDark_5_10.0s_-2.4C_20261211-212221.fit"), Some((5, 10.0, -2.4)));
        assert_eq!(parse_name("MasterDark_5_10.0s_17.4C_20261211-212221.jpg"), None);
        assert_eq!(parse_name("Stacked_5_10.0s_17.4C_x.fit"), None);
        assert_eq!(master_name(5, 10.0, 17.44, "20261212-010101"), "MasterDark_5_10.0s_17.4C_20261212-010101.fit");
        assert_eq!(master_name(5, 0.01, 1.0, "s"), "MasterDark_5_0.01s_1.0C_s.fit");
        assert_eq!((folder_for(10.0), folder_for(0.5), folder_for(2.5)), ("10s".into(), "500ms".into(), "2500ms".into()));
    }

    #[test]
    fn a_written_master_is_listed_picked_by_temperature_and_read_back() {
        let a = album("lib");
        let m = Mosaic { width: 4, height: 2, data: vec![100, 200, 300, 400, 500, 600, 700, 65535] };
        for (t, s) in [(5.0, "20261212-000001"), (20.0, "20261212-000002")] {
            write_master(&a, &m, 5, 10.0, 2, t, s).unwrap();
        }
        write_master(&a, &m, 5, 2.0, 2, 10.0, "20261212-000003").unwrap();
        let all = list(&a);
        assert_eq!(all.iter().map(|e| (e.exposure_s, e.temp_c)).collect::<Vec<_>>(), vec![(2.0, 10.0), (10.0, 5.0), (10.0, 20.0)]);
        assert_eq!(pick(&a, 10.0, Some(17.0), 2).unwrap().temp_c, 20.0);
        assert_eq!(pick(&a, 10.0, Some(8.0), 2).unwrap().temp_c, 5.0);
        assert!(pick(&a, 10.0, None, 2).is_some());
        assert!(pick(&a, 3.0, Some(10.0), 2).is_none(), "no dark of that exposure");
        let back = read(&pick(&a, 2.0, None, 2).unwrap().path).unwrap();
        assert_eq!((back.width, back.height, back.data), (4, 2, m.data.clone()));
        assert_eq!(write_master(&a, &m, 5, 10.0, 2, 5.0, "20261212-000001"), Err(StackError::Exists));
        std::fs::remove_dir_all(&a).unwrap();
    }

    #[test]
    fn a_master_at_another_gain_is_never_picked_even_when_its_temperature_is_nearer() {
        let a = album("gain");
        let m = Mosaic { width: 4, height: 2, data: vec![1, 2, 3, 4, 5, 6, 7, 8] };
        write_master(&a, &m, 5, 10.0, 80, 5.0, "20261212-000001").unwrap();
        write_master(&a, &m, 5, 10.0, 28, 20.0, "20261212-000002").unwrap();
        assert_eq!(pick(&a, 10.0, Some(19.0), 80).unwrap().temp_c, 5.0, "the 20 C master is at gain 28");
        assert_eq!(pick(&a, 10.0, Some(19.0), 28).unwrap().temp_c, 20.0);
        assert!(pick(&a, 10.0, None, 80).is_some());
        assert!(pick(&a, 10.0, Some(19.0), 120).is_none(), "no master at that gain: no dark, not a wrong one");
        std::fs::remove_dir_all(&a).unwrap();
    }

    #[test]
    fn a_master_whose_gain_cannot_be_read_stays_eligible() {
        let a = album("nogain");
        let dir = a.join(DIR).join("10s");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("MasterDark_5_10.0s_7.0C_20261212-000001.fit"), b"not a fits file").unwrap();
        assert_eq!(pick(&a, 10.0, Some(7.0), 80).unwrap().temp_c, 7.0);
        std::fs::remove_dir_all(&a).unwrap();
    }

    #[test]
    fn a_master_that_cannot_be_read_is_skipped_for_the_next_nearest_and_never_counts_as_a_dark() {
        // review R12: a half-written master (power lost during the write) was picked, "has a dark" was answered, and every stack at that
        // exposure then ran without one while the front never retook it
        let a = album("broken");
        let m = Mosaic { width: 4, height: 2, data: vec![1, 2, 3, 4, 5, 6, 7, 8] };
        write_master(&a, &m, 5, 10.0, 80, 20.0, "20261212-000002").unwrap();
        let dir = a.join(DIR).join("10s");
        std::fs::write(dir.join("MasterDark_5_10.0s_17.0C_20261212-000001.fit"), b"half a master").unwrap();
        assert_eq!(pick(&a, 10.0, Some(17.0), 80).unwrap().temp_c, 17.0, "the plain pick still names the nearest file");
        let (e, got) = pick_readable(&a, 10.0, Some(17.0), 80).unwrap();
        assert_eq!((e.temp_c, got.data), (20.0, m.data.clone()), "the readable master, not the nearer broken one");
        std::fs::remove_file(&e.path).unwrap();
        assert!(pick_readable(&a, 10.0, Some(17.0), 80).is_none(), "only a broken master left: no dark");
        std::fs::remove_dir_all(&a).unwrap();
    }

    #[test]
    fn a_missing_library_lists_nothing() {
        assert!(list(Path::new("/nonexistent-freestar-album")).is_empty());
    }
}
