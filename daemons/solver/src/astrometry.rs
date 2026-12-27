// SPDX-License-Identifier: GPL-3.0-or-later
//! Solving with stock's astrometry.net when Freestar has no tile for the sky: `solve-field` is run in stock's root, read in place
//! (nothing of it is copied), on the stars our own extractor found.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Where stock's astrometry.net is, and how to run it.
#[derive(Debug, Clone, PartialEq)]
pub struct Astrometry {
    /// Stock's root (`/run/freestar/stock-world`).
    pub root: PathBuf,
    /// Run `solve-field` inside the root with `chroot` (the unit); false runs `<root>/usr/bin/solve-field` as it is (tests).
    pub chroot: bool,
    /// Longest a solve may take before it is killed.
    pub limit: Duration,
    /// How far from the hint the sky is searched, in degrees: 15 for a hinted solve, 180 for a blind one.
    pub radius_deg: f64,
}

impl Astrometry {
    pub fn stock(root: &Path) -> Astrometry {
        Astrometry { root: root.to_owned(), chroot: true, limit: Duration::from_secs(30), radius_deg: 15.0 }
    }

    /// The same, searching the whole sky.
    pub fn blind(&self) -> Astrometry {
        Astrometry { radius_deg: 180.0, ..self.clone() }
    }
}

/// A scratch directory in stock's `/tmp` (in memory), removed when this goes out of scope.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn card(key: &str, value: &str) -> Vec<u8> {
    // numbers and flags end in column 30, strings start in column 11 (FITS standard)
    if value.starts_with('\'') { format!("{key:<8}= {value:<20}") } else { format!("{key:<8}= {value:>20}") }.into_bytes()
}

/// A FITS file of the stars as a binary table of `X` and `Y` (1-based pixels, as astrometry.net reads them), the brightest first.
fn xyls(stars: &[(f64, f64)]) -> Vec<u8> {
    let block = |cards: Vec<Vec<u8>>| {
        let mut b: Vec<u8> = cards.into_iter().flat_map(|mut c| { c.resize(80, b' '); c }).collect();
        b.extend_from_slice(b"END");
        b.resize(b.len() + 77, b' ');
        b.resize(b.len().div_ceil(2880) * 2880, b' ');
        b
    };
    let mut out = block(vec![card("SIMPLE", "T"), card("BITPIX", "8"), card("NAXIS", "0"), card("EXTEND", "T")]);
    out.extend(block(vec![
        card("XTENSION", "'BINTABLE'"), card("BITPIX", "8"), card("NAXIS", "2"), card("NAXIS1", "16"), card("NAXIS2", &stars.len().to_string()),
        card("PCOUNT", "0"), card("GCOUNT", "1"), card("TFIELDS", "2"), card("TTYPE1", "'X'"), card("TFORM1", "'1D'"), card("TTYPE2", "'Y'"), card("TFORM2", "'1D'"),
    ]));
    let mut data: Vec<u8> = stars.iter().flat_map(|&(x, y)| [(x + 1.0).to_be_bytes(), (y + 1.0).to_be_bytes()].concat()).collect();
    data.resize(data.len().div_ceil(2880) * 2880, 0);
    out.extend(data);
    out
}

fn numbers(text: &str) -> Vec<f64> {
    text.split(',').filter_map(|v| v.trim().parse().ok()).collect()
}

/// The field center and roll in what `solve-field` printed, from `Field center: (RA,Dec) = (x, y) deg.` and
/// `Field rotation angle: up is r degrees E of N`; the roll is `180 - r`, the convention of `freestar-imaging`'s registration.
fn read_output(text: &str, width_px: u32) -> Option<(f64, f64, f64, Option<f64>)> {
    let center = text.lines().find(|l| l.contains("(RA,Dec) = ("))?;
    let v = numbers(center.split("= (").nth(1)?.split(')').next()?);
    let up = text.lines().find_map(|l| l.split("up is ").nth(1)?.split_whitespace().next()?.parse::<f64>().ok());
    // the roll the registration uses is a half turn less what solve-field calls up, kept within half a turn (measured on real frames of one field, 2026-12-22)
    let roll = up.map_or(0.0, |u| (360.0 - u).rem_euclid(360.0) - 180.0);
    match v[..] {
        [ra, dec] => Some((ra, dec, roll, measured_scale(text, width_px))),
        _ => None,
    }
}

/// Arcseconds a pixel from `Field size: W x H <unit>`.
fn measured_scale(text: &str, width_px: u32) -> Option<f64> {
    let mut words = text.lines().find_map(|l| l.split("Field size: ").nth(1))?.split_whitespace();
    let (width, unit) = (words.next()?.parse::<f64>().ok()?, words.nth(2)?);
    let arcsec = match unit {
        "degrees" => 3600.0,
        "arcminutes" => 60.0,
        "arcseconds" => 1.0,
        _ => return None,
    };
    Some(width * arcsec / f64::from(width_px))
}

/// `(ra_deg, dec_deg, roll_deg, scale_arcsec_px)` of the field center, J2000, or a failure reason (`no_tile`: not runnable here; `no_match`).
/// `stars` are `(x, y)` in 0-based pixels, brightest first; `hint` is `(ra_deg, dec_deg)`, J2000.
pub fn solve(a: &Astrometry, stars: &[(f64, f64)], size: (u32, u32), hint: (f64, f64), scale_arcsec_px: f64) -> Result<(f64, f64, f64, f64), &'static str> {
    static N: AtomicU32 = AtomicU32::new(0);
    let name = format!("freestar-astro-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
    let scratch = Scratch(a.root.join("tmp").join(&name));
    std::fs::create_dir_all(&scratch.0).map_err(|_| "no_tile")?;
    std::fs::write(scratch.0.join("stars.xyls"), xyls(stars)).map_err(|_| "no_tile")?;
    // where the scratch directory is as solve-field sees it
    let there = if a.chroot { Path::new("/tmp").join(&name) } else { scratch.0.clone() };
    let out = std::fs::File::create(scratch.0.join("out")).map_err(|_| "no_tile")?;
    let (lo, hi) = (scale_arcsec_px * 0.85, scale_arcsec_px * 1.15);
    let mut cmd = if a.chroot {
        let mut c = Command::new("chroot");
        c.arg(&a.root).arg("/usr/bin/solve-field");
        c
    } else {
        Command::new(a.root.join("usr/bin/solve-field"))
    };
    // our star list is already extracted and brightest first: skipping solve-field's own line removal and uniformising takes a solve from 8 s to 0.7 s
    cmd.args(["--no-plots", "--overwrite", "--no-remove-lines", "--uniformize", "0", "--cpulimit", "20", "--scale-units", "arcsecperpix", "-N", "none", "--corr", "none", "--rdls", "none", "--match", "none", "--index-xyls", "none", "--solved", "none"])
        .arg("-D").arg(&there)
        .args(["-w", &size.0.to_string(), "-e", &size.1.to_string(), "-3", &hint.0.to_string(), "-4", &hint.1.to_string(), "-5", &a.radius_deg.to_string()])
        .args(["-L", &format!("{lo:.3}"), "-H", &format!("{hi:.3}")])
        .arg(there.join("stars.xyls"))
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|_| "no_tile")?;
    let t0 = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t0.elapsed() < a.limit => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("no_match");
            }
        }
    }
    std::fs::read_to_string(scratch.0.join("out")).ok().and_then(|t| read_output(&t, size.0)).map(|(ra, dec, roll, scale)| (ra, dec, roll, scale.unwrap_or(scale_arcsec_px))).ok_or("no_match")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const GOOD: &str = "echo 'Field center: (RA,Dec) = (10.5, 41.25) deg.'\necho 'Field rotation angle: up is 12.5 degrees E of N'";

    /// A root whose `solve-field` is `body`; it saves the star file it was given as `seen.xyls` beside itself.
    fn root(name: &str, body: &str) -> Astrometry {
        let root = std::env::temp_dir().join(format!("freestar-astro-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("usr/bin")).unwrap();
        std::fs::create_dir_all(root.join("tmp")).unwrap();
        let script = root.join("usr/bin/solve-field");
        std::fs::write(&script, format!("#!/bin/sh\nfor a; do last=$a; done\ncp \"$last\" \"$(dirname \"$0\")/seen.xyls\"\necho \"$@\" > \"$(dirname \"$0\")/args\"\n{body}\n")).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        Astrometry { root, chroot: false, limit: Duration::from_secs(5), radius_deg: 15.0 }
    }

    fn stars() -> Vec<(f64, f64)> {
        (0..30).map(|i| (100.0 + f64::from(i) * 10.0, 200.0 + f64::from(i))).collect()
    }

    #[test]
    fn solve_fields_rotation_is_turned_into_the_roll_the_registration_uses_and_stays_within_half_a_turn() {
        // measured on real frames of one field (2026-12-22): the star pattern turns between two frames as the roll does, and the roll is 180 - up
        for (up, roll) in [(0.0, 180.0), (90.0, 90.0), (180.0, 0.0), (-90.0, -90.0), (-170.0, -10.0), (170.0, 10.0), (3.0742, 176.9258)] {
            let a = root("up", &format!("echo 'Field center: (RA,Dec) = (1, 2) deg.'\necho 'Field rotation angle: up is {up} degrees E of N'"));
            let got = solve(&a, &stars(), (1080, 1920), (1.0, 2.0), 2.4).unwrap().2;
            assert!((got - roll).abs() < 1e-9 || (got.abs() - 180.0).abs() < 1e-9 && (roll.abs() - 180.0).abs() < 1e-9, "up {up}: {got} not {roll}");
        }
    }

    #[test]
    fn the_scale_is_the_one_solve_field_measured() {
        // a mosaic of tiles given the optics' nominal scale doubled its stars: seen on the sky 2026-12-27
        for (size, scale) in [("0.71275 x 1.2671 degrees", 2.3758), ("42.765 x 76.027 arcminutes", 2.3758)] {
            let a = root("size", &format!("{GOOD}\necho 'Field size: {size}'"));
            let got = solve(&a, &stars(), (1080, 1920), (10.0, 41.0), 2.4).unwrap().3;
            assert!((got - scale).abs() < 1e-3, "{size}: {got}");
        }
        let a = root("nosize", GOOD);
        assert_eq!(solve(&a, &stars(), (1080, 1920), (10.0, 41.0), 2.4).unwrap().3, 2.4, "none printed: the nominal scale");
    }

    #[test]
    fn a_field_center_and_rotation_are_read_from_solve_fields_output() {
        let a = root("good", GOOD);
        let got = solve(&a, &stars(), (1080, 1920), (10.0, 41.0), 2.4).unwrap();
        assert_eq!(got, (10.5, 41.25, 167.5, 2.4), "up is 12.5 degrees E of N is a stack roll of 180 - 12.5");
        let seen = std::fs::read(a.root.join("usr/bin/seen.xyls")).unwrap();
        let text = String::from_utf8_lossy(&seen);
        assert!(text.contains("XTENSION= 'BINTABLE'") && text.contains("NAXIS2  =                   30"), "{}", &text[..text.len().min(600)]);
        assert_eq!(seen.len() % 2880, 0);
        let args = std::fs::read_to_string(a.root.join("usr/bin/args")).unwrap();
        assert!(args.contains("--no-remove-lines") && args.contains("--uniformize 0"), "the star list is ours already: {args}");
        assert!(args.contains("-w 1080") && args.contains("-e 1920") && args.contains("-3 10") && args.contains("-4 41"), "{args}");
        assert_eq!(std::fs::read_dir(a.root.join("tmp")).unwrap().count(), 0, "the scratch directory is removed");
    }

    #[test]
    fn no_solution_in_the_output_is_no_match_and_leaves_nothing_behind() {
        let a = root("none", "echo 'Did not solve (or no WCS file was written).'");
        assert_eq!(solve(&a, &stars(), (1080, 1920), (10.0, 41.0), 2.4), Err("no_match"));
        assert_eq!(std::fs::read_dir(a.root.join("tmp")).unwrap().count(), 0);
    }

    #[test]
    fn a_solve_field_that_is_not_there_is_no_tile() {
        let mut a = root("missing", GOOD);
        std::fs::remove_file(a.root.join("usr/bin/solve-field")).unwrap();
        a.limit = Duration::from_secs(1);
        assert_eq!(solve(&a, &stars(), (1080, 1920), (10.0, 41.0), 2.4), Err("no_tile"));
    }

    #[test]
    fn a_solve_that_runs_past_the_limit_is_killed() {
        let mut a = root("slow", "sleep 20");
        a.limit = Duration::from_millis(400);
        let t = Instant::now();
        assert_eq!(solve(&a, &stars(), (1080, 1920), (10.0, 41.0), 2.4), Err("no_match"));
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
        assert_eq!(std::fs::read_dir(a.root.join("tmp")).unwrap().count(), 0);
    }
}
