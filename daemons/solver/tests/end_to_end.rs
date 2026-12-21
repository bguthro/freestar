// SPDX-License-Identifier: GPL-3.0-or-later
//! Solves real saved frames. Needs `FREESTAR_SOLVER_FIXTURES`: a directory with `tiles/` (a tile index and its
//! tiles) and `frames/*.fit` (saved frames with the site cards blanked). Not in git.
//!
//! `cargo test --release --test end_to_end -- --ignored --nocapture`
//!
//! With `frames/expected.json` (`{"<file>": {"ra_deg", "dec_deg"}}`, astrometry.net results), exactly the frames it
//! lists must solve with their centers within 10" of it; other frames are skipped and counted (a frame neither solver
//! solves is not a Freestar failure). Without that file, every frame must solve within 0.5° of the header's RA/Dec.
//! Messages carry only separations, never positions.

use std::path::PathBuf;

use freestar_solver::fits::read_frame;
use freestar_solver::solve::{RunOptions, SolveReport, Solver};
use freestar_solver::tiles::angular_sep_deg;

#[test]
#[ignore]
fn solves_real_frame() {
    let root = PathBuf::from(std::env::var("FREESTAR_SOLVER_FIXTURES").expect("set FREESTAR_SOLVER_FIXTURES"));
    let tiles_dir = root.join("tiles");
    let frames_dir = root.join("frames");
    let expected: Option<serde_json::Value> = std::fs::read_to_string(frames_dir.join("expected.json"))
        .ok()
        .map(|t| serde_json::from_str(&t).expect("expected.json is not valid JSON"));
    let mut frames: Vec<PathBuf> = std::fs::read_dir(&frames_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "fit" || e == "fits"))
        .collect();
    frames.sort();
    assert!(!frames.is_empty(), "no frames in {}", frames_dir.display());
    if let Some(e) = expected.as_ref().and_then(|e| e.as_object()) {
        let names: std::collections::HashSet<String> =
            frames.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        let missing: Vec<&String> = e.iter().filter(|(k, v)| !v.is_null() && !names.contains(*k)).map(|(k, _)| k).collect();
        assert!(missing.is_empty(), "expected.json lists solved frames that are not in frames/: {missing:?}");
    }

    let opts = RunOptions { tiles_dir: tiles_dir.clone(), ..Default::default() };
    let mut solver = Solver::new(&tiles_dir).expect("tile index");
    let mut failures = Vec::new();
    let (mut skipped, mut tried) = (0, 0);
    let mut tile_loaded = false;
    for path in &frames {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if expected.as_ref().is_some_and(|e| e.get(&name).is_none()) {
            println!("{name}: not in expected.json, skipped");
            skipped += 1;
            continue;
        }
        tried += 1;
        let report = solver.solve_file(path, &opts);
        // One tile for one field: loaded by the first frame that gets as far as a tile, never again.
        let t_load_ms = match &report {
            SolveReport::Solved(s) => s.t_load_ms,
            SolveReport::Failed(f) => f.t_load_ms,
        };
        if tile_loaded {
            assert_eq!(t_load_ms, 0.0, "{name}: tile reloaded");
        } else if t_load_ms > 0.0 {
            tile_loaded = true;
        }
        let SolveReport::Solved(s) = &report else {
            let SolveReport::Failed(f) = &report else { unreachable!() };
            println!("{name}: FAIL {} stars {} tile {:?} t_load {:.0} ms t_solve {:.0} ms",
                f.reason, f.stars, f.tile, f.t_load_ms, f.t_solve_ms);
            failures.push(format!("{name}: {}", f.reason));
            continue;
        };
        assert!(tile_loaded, "{name}: solved without loading a tile");
        let (want, limit_deg) = match expected.as_ref().and_then(|e| e.get(&name)) {
            Some(e) => ((e["ra_deg"].as_f64().unwrap(), e["dec_deg"].as_f64().unwrap()), 10.0 / 3600.0),
            None => {
                let h = read_frame(path).unwrap().header;
                ((h.ra_deg.expect("header RA"), h.dec_deg.expect("header DEC")), 0.5)
            }
        };
        let sep = angular_sep_deg(s.ra_deg, s.dec_deg, want.0, want.1);
        println!(
            "{name}: ok stars {} matches {} prob {:.2e} rmse {:.2}\" sep {:.1}\" t_extract {:.0} ms t_load {:.0} ms \
             t_solve {:.0} ms",
            s.stars, s.matches, s.prob, s.rmse_arcsec, sep * 3600.0, s.t_extract_ms, s.t_load_ms, s.t_solve_ms
        );
        // These frames carry the mount position as their hint; it lies within a field diagonal and a half of the center.
        if !(s.hint_sep_deg >= 0.0 && s.hint_sep_deg < 1.5) {
            failures.push(format!("{name}: hint_sep_deg {} outside 0..1.5", s.hint_sep_deg));
        }
        if sep > limit_deg {
            failures.push(format!("{name}: center off by {:.1}\" (limit {:.1}\")", sep * 3600.0, limit_deg * 3600.0));
        }
    }
    if expected.is_some() {
        println!("{tried} frames tried, {skipped} skipped (not in expected.json)");
    } else {
        println!("{tried} frames tried (no expected.json: header positions, 0.5 degrees)");
    }
    assert!(tried > 0, "no frames to solve in {}", frames_dir.display());
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Annotation on the frames that solve: every object reported lies inside the frame (original pixels), and tetra3's
/// sky-to-pixel projection (the one annotation relies on) puts the matched catalogue stars back on their centroids
/// and the solved center on the image center. Prints object names and pixel errors only.
#[test]
#[ignore]
fn annotates_real_frame() {
    use freestar_solver::extract::extract_binned;
    use freestar_solver::luma::bin_bayer;
    use ndarray::Array2;
    use tetra3::{SolveOptions, SolveStatus, Solver as Db};

    let root = PathBuf::from(std::env::var("FREESTAR_SOLVER_FIXTURES").expect("set FREESTAR_SOLVER_FIXTURES"));
    let tiles_dir = root.join("tiles");
    let mut frames: Vec<PathBuf> = std::fs::read_dir(root.join("frames"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "fit" || e == "fits"))
        .collect();
    frames.sort();

    let opts = RunOptions { tiles_dir: tiles_dir.clone(), annotate: true, ..Default::default() };
    let mut solver = Solver::new(&tiles_dir).expect("tile index");
    let mut solved = 0;
    for path in &frames {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let SolveReport::Solved(s) = solver.solve_file(path, &opts) else {
            println!("{name}: not solved, skipped");
            continue;
        };
        solved += 1;
        let objects = s.objects.as_ref().expect("--annotate gives an objects list");
        let names: Vec<&str> = objects.iter().map(|o| o.name.as_str()).collect();
        println!("{name}: {} objects {names:?} t_solve {:.0} ms", objects.len(), s.t_solve_ms);
        // How many targets went to tetra3 (about: the solved center stands in for the hint), and how far the nearest
        // catalogue object is from the center.
        let targets = freestar_solver::annotate::near(freestar_solver::annotate::catalog(), s.ra_deg, s.dec_deg, 8.5);
        let nearest = freestar_solver::annotate::catalog()
            .iter()
            .map(|o| angular_sep_deg(s.ra_deg, s.dec_deg, o.ra_deg, o.dec_deg))
            .fold(f64::INFINITY, f64::min);
        println!("{name}: ~{} catalogue objects within 8.5 deg; nearest is {nearest:.2} deg from the center \
                  (field half-diagonal ~0.73 deg)", targets.len());
        for o in objects {
            assert!((0.0..1080.0).contains(&o.x) && (0.0..1920.0).contains(&o.y), "{} outside the frame", o.name);
        }

        // The projection itself, on this frame's solve.
        let frame = read_frame(path).unwrap();
        let plane = bin_bayer(&frame);
        let centroids = extract_binned(&plane, opts.max_stars);
        let mut points = Array2::<f64>::zeros((centroids.len(), 2));
        for (i, &(y, x)) in centroids.iter().enumerate() {
            points[[i, 0]] = y;
            points[[i, 1]] = x;
        }
        let (h, w) = plane.dim();
        let tile = solver.loaded_tile().unwrap().to_string();
        let mut db = Db::load_database(&tiles_dir.join(format!("{tile}.npz"))).unwrap();
        let base = SolveOptions {
            fov_estimate: Some(s.fov_deg),
            fov_max_error: Some(0.2),
            solve_timeout_ms: Some(5000.0),
            return_matches: true,
            ..Default::default()
        };
        let first = db.solve(&points, (h as f64, w as f64), base.clone());
        assert_eq!(first.status, SolveStatus::MatchFound);
        let stars = first.matched_stars.unwrap();
        let cents = first.matched_centroids.unwrap();
        // Targets: the solved center, then every matched star.
        let mut sky = Array2::<f64>::zeros((stars.len() + 1, 2));
        sky[[0, 0]] = s.ra_deg;
        sky[[0, 1]] = s.dec_deg;
        for (i, st) in stars.iter().enumerate() {
            sky[[i + 1, 0]] = st[0];
            sky[[i + 1, 1]] = st[1];
        }
        let second = db.solve(&points, (h as f64, w as f64), SolveOptions { target_sky_coord: Some(sky), ..base });
        let (ty, tx) = (second.target_y.unwrap(), second.target_x.unwrap());
        let center_err = (ty[0].unwrap() - h as f64 / 2.0).hypot(tx[0].unwrap() - w as f64 / 2.0);
        let worst = cents
            .iter()
            .enumerate()
            .map(|(i, c)| (ty[i + 1].unwrap() - c[0]).hypot(tx[i + 1].unwrap() - c[1]))
            .fold(0.0f64, f64::max);
        println!("{name}: center projects {center_err:.3} binned px from the image center; {} matched stars project \
                  at most {worst:.2} binned px from their centroids", cents.len());
        assert!(center_err < 0.5, "{center_err}");
        assert!(worst < 2.0, "{worst}");
    }
    assert!(solved > 0, "no frame solved");
}
