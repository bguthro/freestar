// SPDX-License-Identifier: GPL-3.0-or-later
//! Solving one frame: pick the tile from the hint, extract stars, solve with olive-solve, verify, report.
//!
//! The report carries only the solve's own numbers. No header value (the site keys above all) is ever in it.

use std::path::{Path, PathBuf};
use std::time::Instant;

use ndarray::Array2;
use serde::Serialize;
use tetra3::{SolveOptions, SolveStatus, Solver as Db};

use crate::annotate::{catalog, near, place, Object, Placed};
use crate::astrometry::{self, Astrometry};
use crate::extract::{Detections, Star};
use crate::fits::{read_frame, Frame};
use crate::tiles::{angular_sep_deg, field_width_deg, load_index, Tile, TileError, TileIndex};

/// The tile directory on the unit.
pub const DEFAULT_TILES_DIR: &str = "/boot/Image/freestar/solver";
/// Stars handed to the solver, brightest first.
pub const DEFAULT_MAX_STARS: usize = 60;
/// Below this many stars the solver is not called.
pub const MIN_STARS: usize = 8;
/// Verification: at least this many matched stars.
pub const MIN_MATCHES: usize = 10;
/// Verification: a mismatch probability at most this.
pub const MAX_PROB: f64 = 1e-6;
/// How far the solved field width may stray from the header's estimate, degrees.
pub const FOV_MAX_ERROR_DEG: f64 = 0.2;
/// The solver gives up after this long.
pub const SOLVE_TIMEOUT_MS: f64 = 5000.0;
/// The smallest frame, in pixels on each axis, handed to the extractor; a smaller one is `bad_fits`. olive-solve's
/// extractor panics on binned planes of 8 × 8 and below (16 × 16 frames) and on a 1-row plane; 32 × 32 frames
/// (16 × 16 binned) pass. 64 leaves twice that margin; a real frame is 1080 × 1920.
pub const MIN_FRAME_PX: usize = 64;

/// Whether a match is accepted, and if not, why.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Verdict {
    pub accepted: bool,
    pub reason: Option<&'static str>,
}

/// Accepts a match only if it is not mirrored, has at least [`MIN_MATCHES`] matched stars and a mismatch probability
/// at most [`MAX_PROB`]. The S50's optics do not mirror the sky, so a mirrored match is a false one. `_stars` (the
/// stars extracted) is kept for threshold tuning.
pub fn verify(matches: usize, prob: f64, _stars: usize, mirrored: bool) -> Verdict {
    let reject = |reason| Verdict { accepted: false, reason: Some(reason) };
    if mirrored {
        reject("mirrored")
    } else if matches < MIN_MATCHES {
        reject("too_few_matches")
    } else if prob.is_nan() || prob > MAX_PROB {
        reject("improbable")
    } else {
        Verdict { accepted: true, reason: None }
    }
}

/// What to solve with.
#[derive(Debug, Clone, PartialEq)]
pub struct RunOptions {
    pub tiles_dir: PathBuf,
    /// `(ra_deg, dec_deg)`; overrides the header's `RA`/`DEC`.
    pub hint: Option<(f64, f64)>,
    pub max_stars: usize,
    /// Name the catalog objects in the field (Task 6).
    pub annotate: bool,
    /// Where stock's astrometry.net is: a frame with no tile for its sky is solved with it. Off when `None`.
    pub astrometry: Option<Astrometry>,
    /// Skip the tiles and ask astrometry.net to search the whole sky (for a mount that does not know where it points). Needs `astrometry`.
    pub blind: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions { tiles_dir: PathBuf::from(DEFAULT_TILES_DIR), hint: None, max_stars: DEFAULT_MAX_STARS, annotate: false, astrometry: None, blind: false }
    }
}

/// A solved frame.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Solved {
    pub ok: bool,
    pub file: String,
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub roll_deg: f64,
    pub fov_deg: f64,
    pub scale_arcsec_per_px: f64,
    pub stars: usize,
    pub matches: usize,
    pub prob: f64,
    pub rmse_arcsec: f64,
    /// Great-circle distance from the hint (`--hint`, else the header's `RA`/`DEC`) to the solved center, degrees.
    /// Not a verdict: a caller that trusts its hint (the mount position) can treat a large value as a wrong hint.
    pub hint_sep_deg: f64,
    pub tile: String,
    pub t_extract_ms: f64,
    pub t_load_ms: f64,
    pub t_solve_ms: f64,
    /// The catalog objects in the field, with `--annotate` only (the key is absent without it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objects: Option<Vec<Placed>>,
}

/// A frame that did not solve. `reason` is one of the `REASON_*` strings; `tile` is `null` when no tile was chosen.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Failed {
    pub ok: bool,
    pub file: String,
    pub reason: &'static str,
    pub stars: usize,
    pub tile: Option<String>,
    pub t_extract_ms: f64,
    pub t_load_ms: f64,
    pub t_solve_ms: f64,
}

/// One JSON line per frame.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum SolveReport {
    Solved(Solved),
    Failed(Failed),
}

impl SolveReport {
    pub fn ok(&self) -> bool {
        matches!(self, SolveReport::Solved(_))
    }

    /// The failure reason, `None` when solved.
    pub fn reason(&self) -> Option<&'static str> {
        match self {
            SolveReport::Solved(_) => None,
            SolveReport::Failed(f) => Some(f.reason),
        }
    }

    /// One line of JSON.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a report always serializes")
    }

    fn set_file(&mut self, file: String) {
        match self {
            SolveReport::Solved(s) => s.file = file,
            SolveReport::Failed(f) => f.file = file,
        }
    }
}

/// The solver for one process: the tile index, and the one tile loaded so far.
pub struct Solver {
    tiles_dir: PathBuf,
    index: TileIndex,
    loaded: Option<(Tile, Db)>,
}

impl Solver {
    /// Reads `tiles_dir/tiles.json`. No tile is loaded until a frame needs one.
    pub fn new(tiles_dir: &Path) -> Result<Solver, TileError> {
        let index = load_index(tiles_dir)?;
        Ok(Solver { tiles_dir: tiles_dir.to_path_buf(), index, loaded: None })
    }

    /// As `new`, for a unit that may have no tiles at all: a missing `tiles.json` is an index with no tiles (every frame is then
    /// `no_tile`, or goes to astrometry.net where that is on). An index that is there but cannot be read is still an error.
    pub fn new_or_empty(tiles_dir: &Path) -> Result<Solver, TileError> {
        // only "not found" means no tiles: `exists()` is also false for a permission or I/O error and a dangling link
        match std::fs::symlink_metadata(tiles_dir.join("tiles.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Solver::new(tiles_dir),
        }
        let index = crate::tiles::TileIndex { version: crate::tiles::INDEX_VERSION, catalog: String::new(), mag_limit: 0.0, fov_min_deg: 0.0, fov_max_deg: 0.0, tiles: Vec::new() };
        Ok(Solver { tiles_dir: tiles_dir.to_path_buf(), index, loaded: None })
    }

    /// The id of the tile loaded now, if any.
    pub fn loaded_tile(&self) -> Option<&str> {
        self.loaded.as_ref().map(|(t, _)| t.id.as_str())
    }

    /// Reads and solves one file; an unreadable or unsupported file is `bad_fits`. `file` in the report is the
    /// path's base name.
    pub fn solve_file(&mut self, path: &Path, opts: &RunOptions) -> SolveReport {
        let mut report = match read_frame(path) {
            Ok(frame) => self.solve_frame(&frame, opts),
            Err(_) => failed("bad_fits", 0, None, Times::default()),
        };
        report.set_file(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        report
    }

    /// Solves one frame. `file` in the report is empty; [`Solver::solve_file`] fills it in.
    ///
    /// Order: hint (`--hint`, else the header's `RA`/`DEC`), tile, stars, then the tile load and the solve, so a
    /// frame with no hint, no tile or few stars never pays for a load.
    pub fn solve_frame(&mut self, frame: &Frame, opts: &RunOptions) -> SolveReport {
        self.solve_with(frame, None, opts)
    }

    /// As [`Solver::solve_frame`], with the frame's stars already found (`det` made for at least `opts.max_stars`): the frame is not binned and
    /// searched again. The report is the same.
    pub fn solve_detected(&mut self, frame: &Frame, det: &Detections, opts: &RunOptions) -> SolveReport {
        debug_assert!(det.max() >= opts.max_stars, "the detections were made for fewer stars than the solve wants");
        self.solve_with(frame, Some(det), opts)
    }

    fn solve_with(&mut self, frame: &Frame, det: Option<&Detections>, opts: &RunOptions) -> SolveReport {
        let mut times = Times::default();
        let header_hint = match (frame.header.ra_deg, frame.header.dec_deg) {
            (Some(ra), Some(dec)) => Some((ra, dec)),
            _ => None,
        };
        let Some((ra, dec)) = opts.hint.or(header_hint) else {
            return failed("no_hint", 0, None, times);
        };
        let hint = (ra, dec);
        let width_deg = field_width_deg(&frame.header, frame.width);
        let radius = field_radius_deg(width_deg, frame.width, frame.height);
        if opts.blind {
            return match &opts.astrometry {
                Some(a) => by_astrometry(&a.blind(), frame, det, opts.max_stars, hint, width_deg),
                None => failed("no_tile", 0, None, times),
            };
        }
        let Some(tile) = self.pick_tile(ra, dec, radius) else {
            return match &opts.astrometry {
                Some(a) => by_astrometry(a, frame, det, opts.max_stars, hint, width_deg),
                None => failed("no_tile", 0, None, times),
            };
        };
        let tile_id = Some(tile.id.clone());
        if frame.width < MIN_FRAME_PX || frame.height < MIN_FRAME_PX {
            return failed("bad_fits", 0, tile_id, times);
        }

        let t0 = Instant::now();
        let owned;
        let det = match det {
            Some(d) => d,
            None => {
                owned = Detections::new(frame, opts.max_stars);
                &owned
            }
        };
        let centroids = det.binned(opts.max_stars);
        times.extract = ms(t0);
        let stars = centroids.len();
        if stars < MIN_STARS {
            return failed("too_few_stars", stars, tile_id, times);
        }

        if self.loaded_tile() != Some(tile.id.as_str()) {
            self.loaded = None; // free the old tile before reading the next
            let t0 = Instant::now();
            let db = Db::load_database(&self.tiles_dir.join(&tile.file));
            times.load = ms(t0);
            match db {
                Ok(db) => self.loaded = Some((tile, db)),
                Err(_) => return failed("tile_load_failed", stars, tile_id, times),
            }
        }
        let (tile, db) = self.loaded.as_mut().expect("loaded above");

        let mut points = Array2::<f64>::zeros((stars, 2));
        for (i, &(y, x)) in centroids.iter().enumerate() {
            points[[i, 0]] = y;
            points[[i, 1]] = x;
        }
        let (h, w) = det.plane().dim();
        // With --annotate, the catalog objects within the tile's radius of the hint, for tetra3 to project.
        let targets = if opts.annotate { near(catalog(), ra, dec, tile.radius_deg) } else { Vec::new() };
        let options = SolveOptions {
            fov_estimate: Some(width_deg),
            fov_max_error: Some(FOV_MAX_ERROR_DEG),
            solve_timeout_ms: Some(SOLVE_TIMEOUT_MS),
            attitude_hint: None,
            target_sky_coord: sky_coords(&targets),
            ..Default::default()
        };
        let t0 = Instant::now();
        let solution = db.solve(&points, (h as f64, w as f64), options);
        times.solve = ms(t0);
        let tile_id = Some(tile.id.clone());

        if solution.status != SolveStatus::MatchFound {
            return failed(status_reason(&solution.status), stars, tile_id, times);
        }
        let (Some(ra), Some(dec), Some(roll), Some(fov)) = (solution.ra, solution.dec, solution.roll, solution.fov)
        else {
            return failed("no_match", stars, tile_id, times);
        };
        let matches = solution.matches.unwrap_or(0);
        let prob = solution.prob.unwrap_or(f64::NAN);
        let verdict = verify(matches, prob, stars, solution.is_mirrored);
        if let Some(reason) = verdict.reason.filter(|_| !verdict.accepted) {
            return failed(reason, stars, tile_id, times);
        }
        let objects = opts.annotate.then(|| match (&solution.target_y, &solution.target_x) {
            (Some(ty), Some(tx)) => place(&targets, ty, tx, frame.width, frame.height),
            _ => Vec::new(),
        });
        SolveReport::Solved(Solved {
            ok: true,
            file: String::new(),
            ra_deg: ra,
            dec_deg: dec,
            roll_deg: roll,
            fov_deg: fov,
            scale_arcsec_per_px: fov * 3600.0 / frame.width as f64,
            stars,
            matches,
            prob,
            // olive-solve gives the RMS error in arcseconds already.
            rmse_arcsec: solution.rmse.unwrap_or(f64::NAN),
            hint_sep_deg: angular_sep_deg(hint.0, hint.1, ra, dec),
            tile: tile.id.clone(),
            t_extract_ms: times.extract,
            t_load_ms: times.load,
            t_solve_ms: times.solve,
            objects,
        })
    }

    /// The loaded tile while it still holds the whole field; otherwise the index's nearest tile that does.
    fn pick_tile(&self, ra: f64, dec: f64, field_radius: f64) -> Option<Tile> {
        if let Some((tile, _)) = &self.loaded {
            if angular_sep_deg(ra, dec, tile.ra_deg, tile.dec_deg) + field_radius <= tile.radius_deg {
                return Some(tile.clone());
            }
        }
        self.index.choose(ra, dec, field_radius).cloned()
    }
}

/// Per-frame timings, milliseconds; zero for a step not run.
#[derive(Debug, Clone, Copy, Default)]
struct Times {
    extract: f64,
    load: f64,
    solve: f64,
}

fn ms(t0: Instant) -> f64 {
    t0.elapsed().as_secs_f64() * 1000.0
}

/// A frame with no tile, solved by stock's astrometry.net on the stars our extractor finds.
fn by_astrometry(a: &Astrometry, frame: &Frame, det: Option<&Detections>, max_stars: usize, hint: (f64, f64), width_deg: f64) -> SolveReport {
    let mut times = Times::default();
    if frame.width < MIN_FRAME_PX || frame.height < MIN_FRAME_PX {
        return failed("bad_fits", 0, None, times);
    }
    let t0 = Instant::now();
    let owned;
    let det = match det {
        Some(d) => d,
        None => {
            owned = Detections::new(frame, max_stars);
            &owned
        }
    };
    let mut stars = det.stars_at_least(max_stars, MIN_STARS);
    times.extract = ms(t0);
    if stars.len() < MIN_STARS {
        return failed("too_few_stars", stars.len(), None, times);
    }
    let scale = width_deg * 3600.0 / frame.width as f64;
    let solve = |stars: &[Star]| {
        let points: Vec<(f64, f64)> = stars.iter().map(|s| (s.x, s.y)).collect();
        astrometry::solve(a, &points, (frame.width as u32, frame.height as u32), hint, scale)
    };
    let t0 = Instant::now();
    let mut solved = solve(&stars);
    if solved == Err("no_match") {
        // the opening step also drops sharp faint stars, and a sparse list may not match (seen 2026-12-27: 15 stars of some 60)
        let more = det.stars_at_least(max_stars, stars.len() + 1);
        if more.len() > stars.len() {
            stars = more;
            solved = solve(&stars);
        }
    }
    times.solve = ms(t0);
    match solved {
        Ok((ra, dec, roll, scale)) => SolveReport::Solved(Solved {
            ok: true,
            file: String::new(),
            ra_deg: ra,
            dec_deg: dec,
            roll_deg: roll,
            fov_deg: scale * frame.width as f64 / 3600.0,
            scale_arcsec_per_px: scale,
            stars: stars.len(),
            matches: 0,
            prob: f64::NAN,
            rmse_arcsec: f64::NAN,
            hint_sep_deg: angular_sep_deg(hint.0, hint.1, ra, dec),
            tile: "astrometry.net".to_owned(),
            t_extract_ms: times.extract,
            t_load_ms: times.load,
            t_solve_ms: times.solve,
            objects: None,
        }),
        Err(reason) => failed(reason, stars.len(), None, times),
    }
}

fn failed(reason: &'static str, stars: usize, tile: Option<String>, times: Times) -> SolveReport {
    SolveReport::Failed(Failed {
        ok: false,
        file: String::new(),
        reason,
        stars,
        tile,
        t_extract_ms: times.extract,
        t_load_ms: times.load,
        t_solve_ms: times.solve,
    })
}

/// `objects` as tetra3's `target_sky_coord`: N × 2, RA and Dec in degrees. `None` when there are none.
fn sky_coords(objects: &[&Object]) -> Option<Array2<f64>> {
    if objects.is_empty() {
        return None;
    }
    let mut coords = Array2::<f64>::zeros((objects.len(), 2));
    for (i, o) in objects.iter().enumerate() {
        coords[[i, 0]] = o.ra_deg;
        coords[[i, 1]] = o.dec_deg;
    }
    Some(coords)
}

/// The field's half-diagonal in degrees, from its width in degrees and its size in pixels.
pub fn field_radius_deg(width_deg: f64, width_px: usize, height_px: usize) -> f64 {
    width_deg / 2.0 * (1.0f64).hypot(height_px as f64 / width_px as f64)
}

/// The reason for a solver status other than a match.
fn status_reason(status: &SolveStatus) -> &'static str {
    match status {
        SolveStatus::Timeout => "timeout",
        SolveStatus::TooFew => "too_few_stars",
        SolveStatus::NoMatch | SolveStatus::Cancelled | SolveStatus::MatchFound => "no_match",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fits::test_util::{card, fits_bytes};

    fn tmp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("freestar-solve-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A tile directory whose index holds one tile, `file` not necessarily present.
    fn tiles_dir(name: &str, ra: f64, dec: f64) -> PathBuf {
        let dir = tmp_dir(name);
        let json = format!(
            r#"{{"version": 1, "catalog": "Gaia DR3", "mag_limit": 12.0, "fov_min_deg": 0.6, "fov_max_deg": 1.4,
            "tiles": [{{"id": "n8-0001", "ra_deg": {ra}, "dec_deg": {dec}, "radius_deg": 8.5,
            "file": "n8-0001.npz"}}]}}"#
        );
        std::fs::write(dir.join("tiles.json"), json).unwrap();
        dir
    }

    /// A blank 1080 × 1920 frame file with the given extra cards.
    fn frame_file(dir: &Path, name: &str, extra: &[String]) -> PathBuf {
        let mut cards = vec![
            card("SIMPLE", "T"),
            card("BITPIX", "16"),
            card("NAXIS", "2"),
            card("NAXIS1", "1080"),
            card("NAXIS2", "1920"),
            card("BZERO", "32768"),
            "BAYERPAT= 'GRBG'".to_string(),
            card("FOCALLEN", "250.0"),
            card("XPIXSZ", "2.9"),
        ];
        cards.extend(extra.iter().cloned());
        let refs: Vec<&str> = cards.iter().map(String::as_str).collect();
        let path = dir.join(name);
        std::fs::write(&path, fits_bytes(&refs, &vec![-32000; 1080 * 1920])).unwrap();
        path
    }

    fn opts(dir: &Path) -> RunOptions {
        RunOptions { tiles_dir: dir.to_path_buf(), ..Default::default() }
    }

    fn keys(json: &str) -> Vec<String> {
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    }

    #[test]
    fn verify_accepts_good() {
        assert!(verify(25, 1e-9, 60, false).accepted);
        assert_eq!(verify(25, 1e-9, 60, false).reason, None);
    }

    #[test]
    fn verify_rejects_few_matches() {
        assert_eq!(verify(9, 1e-12, 60, false), Verdict { accepted: false, reason: Some("too_few_matches") });
    }

    #[test]
    fn verify_rejects_improbable() {
        assert_eq!(verify(30, 1e-3, 60, false), Verdict { accepted: false, reason: Some("improbable") });
        assert_eq!(verify(30, f64::NAN, 60, false).reason, Some("improbable"));
    }

    #[test]
    fn verify_rejects_mirrored() {
        // The S50's optics do not mirror the sky, so an opposite-parity match is false however good it looks.
        assert_eq!(verify(38, 1e-20, 60, true), Verdict { accepted: false, reason: Some("mirrored") });
    }

    #[test]
    fn report_failure_shape() {
        let report = SolveReport::Failed(Failed {
            ok: false,
            file: "a.fit".into(),
            reason: "no_tile",
            stars: 0,
            tile: None,
            t_extract_ms: 0.0,
            t_load_ms: 0.0,
            t_solve_ms: 0.0,
        });
        let json = report.to_json();
        let mut want = ["ok", "file", "reason", "stars", "tile", "t_extract_ms", "t_load_ms", "t_solve_ms"];
        want.sort();
        assert_eq!(keys(&json), want);
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["reason"], "no_tile");
        assert!(v["tile"].is_null());
    }

    #[test]
    fn report_success_shape() {
        let report = SolveReport::Solved(Solved {
            ok: true,
            file: "a.fit".into(),
            ra_deg: 1.0,
            dec_deg: 2.0,
            roll_deg: 3.0,
            fov_deg: 0.7,
            scale_arcsec_per_px: 2.3,
            stars: 60,
            matches: 30,
            prob: 1e-12,
            rmse_arcsec: 1.5,
            hint_sep_deg: 0.4,
            tile: "n8-0001".into(),
            t_extract_ms: 1.0,
            t_load_ms: 2.0,
            t_solve_ms: 3.0,
            objects: None,
        });
        let mut want = [
            "ok", "file", "ra_deg", "dec_deg", "roll_deg", "fov_deg", "scale_arcsec_per_px", "stars", "matches",
            "prob", "rmse_arcsec", "hint_sep_deg", "tile", "t_extract_ms", "t_load_ms", "t_solve_ms",
        ];
        want.sort();
        assert_eq!(keys(&report.to_json()), want);
    }

    fn solved_with(objects: Option<Vec<Placed>>) -> SolveReport {
        SolveReport::Solved(Solved {
            ok: true,
            file: "a.fit".into(),
            ra_deg: 1.0,
            dec_deg: 2.0,
            roll_deg: 3.0,
            fov_deg: 0.7,
            scale_arcsec_per_px: 2.3,
            stars: 60,
            matches: 30,
            prob: 1e-12,
            rmse_arcsec: 1.5,
            hint_sep_deg: 0.4,
            tile: "n8-0001".into(),
            t_extract_ms: 1.0,
            t_load_ms: 2.0,
            t_solve_ms: 3.0,
            objects,
        })
    }

    #[test]
    fn annotate_off_has_no_objects_key() {
        let v: serde_json::Value = serde_json::from_str(&solved_with(None).to_json()).unwrap();
        assert!(v.get("objects").is_none());
        // With --annotate the key is there even when no object is in the field.
        let v: serde_json::Value = serde_json::from_str(&solved_with(Some(vec![])).to_json()).unwrap();
        assert_eq!(v["objects"], serde_json::json!([]));
        let one = Placed { name: "NGC6514".into(), kind: "Neb".into(), ra_deg: 270.7, dec_deg: -23.0, x: 5.0, y: 6.0 };
        let v: serde_json::Value = serde_json::from_str(&solved_with(Some(vec![one])).to_json()).unwrap();
        assert_eq!(v["objects"][0]["name"], "NGC6514");
        assert_eq!(v["objects"][0]["type"], "Neb");
        assert_eq!(v["objects"][0]["x"], 5.0);
    }

    #[test]
    fn missing_index_is_an_error() {
        let dir = tmp_dir("noindex");
        assert!(Solver::new(&dir).is_err());
        assert!(Solver::new(&dir.join("absent")).is_err());
        std::fs::write(dir.join("tiles.json"), "not json").unwrap();
        assert!(Solver::new(&dir).is_err());
    }

    /// Only a missing index is "no tiles"; one that is there and cannot be read is an error.
    #[test]
    fn an_unreadable_index_is_not_an_empty_one() {
        let dir = tmp_dir("unreadable");
        assert!(Solver::new_or_empty(&dir).is_ok());
        std::os::unix::fs::symlink(dir.join("gone"), dir.join("tiles.json")).unwrap();
        assert!(Solver::new_or_empty(&dir).is_err());
    }

    #[test]
    fn output_never_contains_site_values() {
        // The only tile is far from the frame's RA/Dec.
        let dir = tiles_dir("site", 0.0, 60.0);
        let path = frame_file(&dir, "site.fit", &[
            card("SITELAT", "12.3456"),
            card("SITELONG", "65.4321"),
            card("RA", "271.1357"),
            card("DEC", "-23.9753"),
        ]);
        let mut solver = Solver::new(&dir).unwrap();
        let report = solver.solve_file(&path, &opts(&dir));
        let json = report.to_json();
        for value in ["12.3456", "65.4321", "271.1357", "-23.9753"] {
            assert!(!json.contains(value), "a header value leaked");
        }
        assert_eq!(report.reason(), Some("no_tile"));
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["file"], "site.fit");
    }

    #[test]
    fn missing_radec_is_no_hint() {
        let dir = tiles_dir("nohint", 270.0, -24.0);
        let no_ra = frame_file(&dir, "nora.fit", &[card("DEC", "-24.0")]);
        let no_dec = frame_file(&dir, "nodec.fit", &[card("RA", "270.0")]);
        let mut solver = Solver::new(&dir).unwrap();
        assert_eq!(solver.solve_file(&no_ra, &opts(&dir)).reason(), Some("no_hint"));
        assert_eq!(solver.solve_file(&no_dec, &opts(&dir)).reason(), Some("no_hint"));
    }

    #[test]
    fn hint_overrides_header() {
        // No RA/Dec in the header, but --hint inside the tile: gets past no_hint and no_tile.
        let dir = tiles_dir("hint", 270.0, -24.0);
        let path = frame_file(&dir, "hint.fit", &[]);
        let mut solver = Solver::new(&dir).unwrap();
        let o = RunOptions { hint: Some((271.0, -24.0)), ..opts(&dir) };
        assert_eq!(solver.solve_file(&path, &o).reason(), Some("too_few_stars"));
        // A hint outside every tile wins over a header inside one.
        let inside = frame_file(&dir, "inside.fit", &[card("RA", "270.0"), card("DEC", "-24.0")]);
        let o = RunOptions { hint: Some((90.0, 40.0)), ..opts(&dir) };
        assert_eq!(solver.solve_file(&inside, &o).reason(), Some("no_tile"));
    }

    #[test]
    fn few_stars_short_circuits() {
        // The tile's file does not exist: reaching the load would be tile_load_failed.
        let dir = tiles_dir("few", 270.0, -24.0);
        let path = frame_file(&dir, "blank.fit", &[card("RA", "270.5"), card("DEC", "-24.0")]);
        let mut solver = Solver::new(&dir).unwrap();
        let report = solver.solve_file(&path, &opts(&dir));
        assert_eq!(report.reason(), Some("too_few_stars"));
        let SolveReport::Failed(f) = report else { panic!("solved a blank frame") };
        assert_eq!(f.t_solve_ms, 0.0);
        assert_eq!(f.t_load_ms, 0.0);
        assert_eq!(f.stars, 0);
        assert_eq!(f.tile.as_deref(), Some("n8-0001"));
    }

    #[test]
    fn bad_file_is_bad_fits() {
        let dir = tiles_dir("bad", 270.0, -24.0);
        let path = dir.join("bad.fit");
        std::fs::write(&path, b"not a fits file").unwrap();
        let mut solver = Solver::new(&dir).unwrap();
        let report = solver.solve_file(&path, &opts(&dir));
        assert_eq!(report.reason(), Some("bad_fits"));
        let v: serde_json::Value = serde_json::from_str(&report.to_json()).unwrap();
        assert_eq!(v["file"], "bad.fit");
    }

    /// Noise plus a grid of 20 Gaussian stars, with a hint inside the tile: enough stars to reach the tile load.
    fn spots_frame(dir: &std::path::Path) -> std::path::PathBuf {
        let mut seed = 0x5eed_u64;
        let mut data: Vec<i16> = (0..1080 * 1920)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                -32000 + (seed >> 59) as i16 // background 768 plus 0..31
            })
            .collect();
        for k in 0..20 {
            let (cx, cy) = (100 + (k % 5) * 200, 150 + (k / 5) * 400);
            for y in cy - 10..cy + 10 {
                for x in cx - 10..cx + 10 {
                    let r2 = ((x as f64 - cx as f64).powi(2) + (y as f64 - cy as f64).powi(2)) / (2.0 * 3.0 * 3.0);
                    data[y * 1080 + x] += (5000.0 * (-r2).exp()) as i16;
                }
            }
        }
        let cards = [
            card("SIMPLE", "T"),
            card("BITPIX", "16"),
            card("NAXIS", "2"),
            card("NAXIS1", "1080"),
            card("NAXIS2", "1920"),
            card("BZERO", "32768"),
            card("RA", "270.0"),
            card("DEC", "-24.0"),
        ];
        let refs: Vec<&str> = cards.iter().map(String::as_str).collect();
        let path = dir.join("spots.fit");
        std::fs::write(&path, fits_bytes(&refs, &data)).unwrap();
        path
    }

    #[test]
    fn missing_tile_file_is_tile_load_failed() {
        let dir = tiles_dir("loadfail", 270.0, -24.0);
        let path = spots_frame(&dir);
        let mut solver = Solver::new(&dir).unwrap();
        let report = solver.solve_file(&path, &opts(&dir));
        assert_eq!(report.reason(), Some("tile_load_failed"));
        let SolveReport::Failed(f) = report else { unreachable!() };
        assert!(f.stars >= MIN_STARS, "{}", f.stars);
        assert_eq!(f.t_solve_ms, 0.0);
    }

    #[test]
    fn a_solve_with_the_stars_already_found_reports_what_a_solve_that_finds_them_does() {
        let dir = tiles_dir("detected", 270.0, -24.0);
        let (spots, blank) = (spots_frame(&dir), frame_file(&dir, "blank.fit", &[card("RA", "270.5"), card("DEC", "-24.0")]));
        for path in [spots, blank] {
            let frame = crate::fits::read_frame(&path).unwrap();
            let o = opts(&dir);
            let mut solver = Solver::new(&dir).unwrap();
            let (SolveReport::Failed(a), SolveReport::Failed(b)) =
                (solver.solve_frame(&frame, &o), solver.solve_detected(&frame, &Detections::new(&frame, o.max_stars), &o))
            else {
                panic!("a frame with no tile file solved")
            };
            assert_eq!((a.reason, a.stars, a.tile), (b.reason, b.stars, b.tile), "{}", path.display());
        }
    }

    #[test]
    fn field_radius_is_half_diagonal() {
        let r = field_radius_deg(0.7178, 1080, 1920);
        assert!((r - 0.7178 / 2.0 * (1.0f64 + (1920.0f64 / 1080.0).powi(2)).sqrt()).abs() < 1e-12);
        assert!(r > 0.7 && r < 0.75, "{r}");
    }

    #[test]
    fn status_reasons() {
        assert_eq!(status_reason(&SolveStatus::Timeout), "timeout");
        assert_eq!(status_reason(&SolveStatus::NoMatch), "no_match");
        assert_eq!(status_reason(&SolveStatus::Cancelled), "no_match");
        assert_eq!(status_reason(&SolveStatus::TooFew), "too_few_stars");
    }
}
