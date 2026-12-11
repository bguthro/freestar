// SPDX-License-Identifier: GPL-3.0-or-later
//! Solves real saved frames. Needs `FREESTAR_SOLVER_FIXTURES`: a directory with `tiles/` (a tile index and its
//! tiles) and `frames/*.fit` (saved frames with the site cards blanked). Not in git.
//!
//! `cargo test --release --test end_to_end -- --ignored --nocapture`
//!
//! Each frame must solve with its centre within 10" of `frames/expected.json` (`{"<file>": {"ra_deg", "dec_deg"}}`,
//! astrometry.net results) or, without that file, within 0.5° of the header's RA/Dec. Messages carry only
//! separations, never positions.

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

    let opts = RunOptions { tiles_dir: tiles_dir.clone(), ..Default::default() };
    let mut solver = Solver::new(&tiles_dir).expect("tile index");
    let mut failures = Vec::new();
    for (i, path) in frames.iter().enumerate() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let report = solver.solve_file(path, &opts);
        let SolveReport::Solved(s) = &report else {
            let SolveReport::Failed(f) = &report else { unreachable!() };
            println!("{name}: FAIL {} stars {} tile {:?} t_load {:.0} ms t_solve {:.0} ms",
                f.reason, f.stars, f.tile, f.t_load_ms, f.t_solve_ms);
            failures.push(format!("{name}: {}", f.reason));
            continue;
        };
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
        if sep > limit_deg {
            failures.push(format!("{name}: centre off by {:.1}\" (limit {:.1}\")", sep * 3600.0, limit_deg * 3600.0));
        }
        // One tile for one field: loaded on the first frame only.
        if i == 0 {
            assert!(s.t_load_ms > 0.0, "{name}: first frame should load the tile");
        } else {
            assert_eq!(s.t_load_ms, 0.0, "{name}: tile reloaded");
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
