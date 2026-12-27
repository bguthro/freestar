// SPDX-License-Identifier: GPL-3.0-or-later
//! A hinted frame with no tile for its sky is solved by stock's astrometry.net, and never when a tile exists.

use freestar_solver::astrometry::Astrometry;
use freestar_solver::fits::{Frame, Header};
use freestar_solver::solve::{RunOptions, SolveReport, Solver};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("freestar-fallback-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// An index with one tile, around (0, 60) (its file does not exist, so a frame there fails to load it).
fn tiles(d: &std::path::Path) {
    std::fs::write(
        d.join("tiles.json"),
        r#"{"version": 1, "catalog": "Gaia DR3", "mag_limit": 12.0, "fov_min_deg": 0.6, "fov_max_deg": 1.4,
        "tiles": [{"id": "n8-0001", "ra_deg": 0.0, "dec_deg": 60.0, "radius_deg": 8.5, "file": "n8-0001.npz"}]}"#,
    )
    .unwrap();
}

/// A `solve-field` that answers a field at (200.5, -30.25) and notes that it ran.
fn astrometry(d: &std::path::Path) -> Astrometry {
    let root = d.join("stock");
    std::fs::create_dir_all(root.join("usr/bin")).unwrap();
    std::fs::create_dir_all(root.join("tmp")).unwrap();
    let script = root.join("usr/bin/solve-field");
    std::fs::write(&script, "#!/bin/sh\ntouch \"$(dirname \"$0\")/ran\"\necho \"$@\" > \"$(dirname \"$0\")/args\"\necho 'Field center: (RA,Dec) = (200.5, -30.25) deg.'\necho 'Field rotation angle: up is 3 degrees E of N'\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    Astrometry { root, chroot: false, limit: Duration::from_secs(5), radius_deg: 15.0 }
}

/// 960 x 540 sensor pixels with a grid of bright stars on a quiet background.
fn frame() -> Frame {
    let (w, h) = (960usize, 540usize);
    let mut pixels = vec![400u16; w * h];
    let mut seed = 12345u32;
    for p in pixels.iter_mut() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *p += ((seed >> 24) % 7) as u16;
    }
    for i in 0..30usize {
        let (cx, cy) = (60 + (i % 6) * 150, 60 + (i / 6) * 90);
        for dy in -6i32..=6 {
            for dx in -6i32..=6 {
                let v = 9000.0 * (-f64::from(dx * dx + dy * dy) / 6.0).exp();
                let idx = (cy as i32 + dy) as usize * w + (cx as i32 + dx) as usize;
                pixels[idx] = pixels[idx].saturating_add(v as u16);
            }
        }
    }
    Frame { width: w, height: h, pixels, header: Header { bayer: Some("GRBG".into()), ..Header::default() } }
}

fn opts(d: &std::path::Path, hint: (f64, f64), a: Option<Astrometry>) -> RunOptions {
    RunOptions { tiles_dir: d.to_path_buf(), hint: Some(hint), astrometry: a, ..RunOptions::default() }
}

#[test]
fn a_frame_with_no_tile_is_solved_by_astrometry_when_it_is_on() {
    let d = dir("on");
    tiles(&d);
    let a = astrometry(&d);
    let mut s = Solver::new(&d).unwrap();
    let SolveReport::Solved(got) = s.solve_frame(&frame(), &opts(&d, (200.0, -30.0), Some(a.clone()))) else { panic!("not solved") };
    assert_eq!((got.ra_deg, got.dec_deg, got.roll_deg), (200.5, -30.25, 177.0), "up is 3 degrees E of N");
    assert_eq!(got.tile, "astrometry.net");
    assert!(got.stars >= 8);
    assert!(a.root.join("usr/bin/ran").exists());
    assert!(std::fs::read_to_string(a.root.join("usr/bin/args")).unwrap().contains("-5 15"), "a hinted solve searches 15 degrees");
}

#[test]
fn without_it_a_frame_with_no_tile_is_no_tile_as_before() {
    let d = dir("off");
    tiles(&d);
    let mut s = Solver::new(&d).unwrap();
    assert_eq!(s.solve_frame(&frame(), &opts(&d, (200.0, -30.0), None)).reason(), Some("no_tile"));
}

#[test]
fn a_frame_that_has_a_tile_never_calls_astrometry() {
    let d = dir("tile");
    tiles(&d);
    let a = astrometry(&d);
    let mut s = Solver::new(&d).unwrap();
    // the tile is there but its file is not: the failure is the tile's, and astrometry is not asked
    assert_eq!(s.solve_frame(&frame(), &opts(&d, (0.0, 60.0), Some(a.clone()))).reason(), Some("tile_load_failed"));
    assert!(!a.root.join("usr/bin/ran").exists());
}

#[test]
fn a_frame_with_too_few_stars_is_not_sent_to_astrometry() {
    let d = dir("few");
    tiles(&d);
    let a = astrometry(&d);
    let mut s = Solver::new(&d).unwrap();
    let mut blank = frame();
    blank.pixels = vec![400; blank.width * blank.height];
    assert_eq!(s.solve_frame(&blank, &opts(&d, (200.0, -30.0), Some(a.clone()))).reason(), Some("too_few_stars"));
    assert!(!a.root.join("usr/bin/ran").exists());
}

#[test]
fn a_blind_solve_skips_the_tile_and_asks_astrometry_to_search_the_whole_sky() {
    let d = dir("blind");
    tiles(&d);
    let a = astrometry(&d);
    let mut s = Solver::new(&d).unwrap();
    // a hint inside the tile: a hinted solve would try the tile (and fail to load it), a blind one must not
    let blind = RunOptions { blind: true, ..opts(&d, (0.0, 60.0), Some(a.clone())) };
    let SolveReport::Solved(got) = s.solve_frame(&frame(), &blind) else { panic!("not solved") };
    assert_eq!((got.ra_deg, got.dec_deg), (200.5, -30.25));
    assert_eq!(got.tile, "astrometry.net");
    assert!(std::fs::read_to_string(a.root.join("usr/bin/args")).unwrap().contains("-5 180"));
}

#[test]
fn a_blind_solve_without_astrometry_is_no_tile() {
    let d = dir("blind-off");
    tiles(&d);
    let mut s = Solver::new(&d).unwrap();
    let blind = RunOptions { blind: true, ..opts(&d, (0.0, 60.0), None) };
    assert_eq!(s.solve_frame(&frame(), &blind).reason(), Some("no_tile"));
}

/// A unit that has no tiles at all (none were built for it) still solves, by astrometry.net alone.
#[test]
fn with_no_tile_index_at_all_every_frame_goes_to_astrometry() {
    let d = dir("noindex");
    let a = astrometry(&d);
    assert!(Solver::new(&d).is_err(), "the strict constructor still wants an index");
    let mut s = Solver::new_or_empty(&d).unwrap();
    let SolveReport::Solved(got) = s.solve_frame(&frame(), &opts(&d, (200.0, -30.0), Some(a))) else { panic!("not solved") };
    assert_eq!(got.tile, "astrometry.net");
    assert_eq!(s.solve_frame(&frame(), &opts(&d, (200.0, -30.0), None)).reason(), Some("no_tile"), "and without astrometry.net it is no_tile");
}

/// An index that is there but cannot be read is still an error: only a missing one means "no tiles".
#[test]
fn a_broken_index_is_not_taken_for_no_tiles() {
    let d = dir("brokenindex");
    std::fs::write(d.join("tiles.json"), "not json").unwrap();
    assert!(Solver::new_or_empty(&d).is_err());
    tiles(&d);
    assert!(Solver::new_or_empty(&d).is_ok(), "a good index is read as before");
}


/// Seen on the unit (2026-12-27): sharp stars are lost to the extractor's opening step, the 15 that were left did not match, and the 55
/// there to be had would have.
#[test]
fn a_list_astrometry_cannot_match_is_tried_again_with_the_stars_the_opening_step_drops() {
    let d = dir("retry");
    tiles(&d);
    let a = astrometry(&d);
    std::fs::write(
        a.root.join("usr/bin/solve-field"),
        "#!/bin/sh\nfor a; do last=$a; done\nn=$(tr -s ' ' < \"$last\" | grep -a -o 'NAXIS2 = [0-9]*' | tail -1 | cut -d' ' -f3)\n[ \"$n\" -gt 40 ] || exit 0\necho 'Field center: (RA,Dec) = (200.5, -30.25) deg.'\n",
    )
    .unwrap();
    let mut f = frame();
    // the big stars turned down (bright ones raise the threshold over everything else), and sharp faint ones between them
    for p in f.pixels.iter_mut().filter(|p| **p > 406) {
        *p = 400 + (*p - 400) / 45;
    }
    for i in 0..25usize {
        let (x, y) = (135 + (i % 5) * 150, 105 + (i / 5) * 90);
        for dy in -5i32..=5 {
            for dx in -5i32..=5 {
                f.pixels[(y as i32 + dy) as usize * f.width + (x as i32 + dx) as usize] += (25.0 * (-f64::from(dx * dx + dy * dy) / (2.0 * 1.4 * 1.4)).exp()) as u16;
            }
        }
    }
    let mut s = Solver::new(&d).unwrap();
    let SolveReport::Solved(got) = s.solve_frame(&f, &opts(&d, (200.0, -30.0), Some(a))) else { panic!("not solved") };
    assert!(got.stars > 40, "{}", got.stars);
}
