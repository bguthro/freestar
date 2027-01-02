// SPDX-License-Identifier: GPL-3.0-or-later
//! Star extraction on the binned luminance plane, with olive-solve's extractor.

use ndarray::Array2;
use tetra3::{CentroidResult, ExtractOptions, Extractor};

/// One star in **original** frame pixels: x right, y down, 0-based, pixel centers at integers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Star {
    pub x: f64,
    pub y: f64,
    pub flux: f64,
}

/// Centroids on the binned plane as `(y, x)`, brightest first, at most `max_stars`, exactly as the extractor gives
/// them: the edge convention, where binned pixel `i` spans `i .. i + 1` and its center is `i + 0.5`. This is the
/// convention tetra3's solver expects (it takes the image center as `width / 2`), so these go to it unchanged.
pub fn extract_binned(plane: &Array2<f32>, max_stars: usize) -> Vec<(f64, f64)> {
    centroids(plane, max_stars, true).iter().map(|c| (c.y, c.x)).collect()
}

/// Stars in original frame pixels, brightest first, at most `max_stars`.
pub fn extract_stars(plane: &Array2<f32>, max_stars: usize) -> Vec<Star> {
    stars(plane, max_stars, true)
}

/// Like [`extract_stars`], but a frame that gives fewer than `min` is extracted again without the extractor's opening step, which erases the
/// small faint blobs of a hazy short frame (3 stars with it, 58 without, on the 0.5 s frames of 2026-12-17). The first pass stands when it is enough,
/// so a clear frame is extracted exactly as before.
pub fn extract_stars_at_least(plane: &Array2<f32>, max_stars: usize, min: usize) -> Vec<Star> {
    let first = stars(plane, max_stars, true);
    if first.len() >= min {
        return first;
    }
    let second = stars(plane, max_stars, false);
    if second.len() > first.len() { second } else { first }
}

fn stars(plane: &Array2<f32>, max_stars: usize, open: bool) -> Vec<Star> {
    centroids(plane, max_stars, open)
        .iter()
        .map(|c| Star { x: to_original(c.x), y: to_original(c.y), flux: c.sum })
        .collect()
}

/// How good a frame is: how many stars the extractor finds and how sharp and round they are. `width` and `elongation` are
/// medians over the stars (width in binned pixels, elongation the extractor's major to minor axis ratio, 1.0 for round) and 0.0
/// when there are no stars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quality {
    pub stars: usize,
    pub width: f64,
    pub elongation: f64,
    /// Every star is there twice, a fixed step apart: the mount jumped during the exposure (see [`doubled`]).
    pub doubled: bool,
}

/// The middle value of `values` (the mean of the two middle ones for an even count), 0.0 for none. Sorts in place.
pub fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    match values.len() {
        0 => 0.0,
        n if n % 2 == 1 => values[n / 2],
        n => (values[n / 2 - 1] + values[n / 2]) / 2.0,
    }
}

/// Whether the brightest stars (binned pixels, brightest first) come in pairs a common step apart: at least 4 pairs sharing one step,
/// taking in half of the stars. Double stars and clusters have their pairs at all sorts of steps; a step under 3 pixels merges into
/// one long star, which the elongation catches.
fn doubled(stars: impl Iterator<Item = (f64, f64)>) -> bool {
    const LOOKED_AT: usize = 40;
    const STEP: std::ops::RangeInclusive<f64> = 3.0..=75.0;
    const SAME: f64 = 1.5;
    const MIN_PAIRS: usize = 4;
    let s: Vec<(f64, f64)> = stars.take(LOOKED_AT).collect();
    let mut steps = Vec::new();
    for (i, a) in s.iter().enumerate() {
        for b in &s[i + 1..] {
            let (mut dy, mut dx) = (b.0 - a.0, b.1 - a.1);
            if dy < 0.0 || (dy == 0.0 && dx < 0.0) {
                (dy, dx) = (-dy, -dx);
            }
            if STEP.contains(&dy.hypot(dx)) {
                steps.push((dy, dx));
            }
        }
    }
    steps.iter().any(|a| {
        let pairs = steps.iter().filter(|b| (a.0 - b.0).hypot(a.1 - b.1) <= SAME).count();
        pairs >= MIN_PAIRS && pairs * 4 >= s.len()
    })
}

/// The quality of a frame's binned plane, from the same extraction `extract_stars` does.
pub fn plane_quality(plane: &Array2<f32>, max_stars: usize) -> Quality {
    let found = centroids(plane, max_stars, true);
    let mut width: Vec<f64> = found.iter().map(|c| (c.m2_xx + c.m2_yy).sqrt()).collect();
    let mut elongation: Vec<f64> = found.iter().map(|c| c.axis_ratio).collect();
    Quality { stars: found.len(), width: median(&mut width), elongation: median(&mut elongation), doubled: doubled(found.iter().map(|c| (c.y, c.x))) }
}

/// The quality of a Bayer frame (see [`plane_quality`]).
pub fn frame_quality(frame: &crate::fits::Frame, max_stars: usize) -> Quality {
    plane_quality(&crate::luma::bin_bayer(frame), max_stars)
}

/// What a frame's one extraction gives, for everything that wants its stars (the quality gate, the solver, the registration): the frame is
/// binned and searched once, for up to `max` stars with the opening step, and each user takes what it needs from them. The extractor sorts by
/// flux and then cuts to `max_returned`, so the brightest `n` of these are what an extraction for `n` stars gives (`detections_match_...` tests it).
pub struct Detections {
    plane: Array2<f32>,
    found: Vec<Found>,
    max: usize,
}

/// The extractor's numbers for one star that the users of [`Detections`] read.
#[derive(Clone, Copy)]
struct Found {
    x: f64,
    y: f64,
    sum: f64,
    m2_xx: f64,
    m2_yy: f64,
    axis_ratio: f64,
}

/// Smallest binned side the star extractor accepts.
const MIN_BINNED: usize = 64;

impl Detections {
    /// Bins `frame` and extracts up to `max` stars. A frame with a binned side under 64 pixels has none (the extractor panics on one; only a test's frame is that small).
    pub fn new(frame: &crate::fits::Frame, max: usize) -> Detections {
        Detections::from_plane(crate::luma::bin_bayer(frame), max)
    }

    /// As [`Detections::new`], from a binned plane.
    pub fn from_plane(plane: Array2<f32>, max: usize) -> Detections {
        let (h, w) = plane.dim();
        let found = if h < MIN_BINNED || w < MIN_BINNED {
            Vec::new()
        } else {
            centroids(&plane, max, true).iter().map(|c| Found { x: c.x, y: c.y, sum: c.sum, m2_xx: c.m2_xx, m2_yy: c.m2_yy, axis_ratio: c.axis_ratio }).collect()
        };
        Detections { plane, found, max }
    }

    /// How many stars it was asked to find at most.
    pub fn max(&self) -> usize {
        self.max
    }

    /// The binned luminance plane.
    pub fn plane(&self) -> &Array2<f32> {
        &self.plane
    }

    /// The quality of the frame over every star found (what `frame_quality(frame, max)` gives).
    pub fn quality(&self) -> Quality {
        let mut width: Vec<f64> = self.found.iter().map(|c| (c.m2_xx + c.m2_yy).sqrt()).collect();
        let mut elongation: Vec<f64> = self.found.iter().map(|c| c.axis_ratio).collect();
        Quality { stars: self.found.len(), width: median(&mut width), elongation: median(&mut elongation), doubled: doubled(self.found.iter().map(|c| (c.y, c.x))) }
    }

    /// The brightest `n` as `(y, x)` on the binned plane (what `extract_binned(plane, n)` gives). `n` over `max` gives all there are.
    pub fn binned(&self, n: usize) -> Vec<(f64, f64)> {
        self.found.iter().take(n).map(|c| (c.y, c.x)).collect()
    }

    /// The brightest `n` in original pixels (what `extract_stars(plane, n)` gives).
    pub fn stars(&self, n: usize) -> Vec<Star> {
        self.found.iter().take(n).map(|c| Star { x: to_original(c.x), y: to_original(c.y), flux: c.sum }).collect()
    }

    /// As `extract_stars_at_least(plane, n, min)`: when the first `n` are fewer than `min`, the frame is searched again without the opening step
    /// (the one pass more is made only then).
    pub fn stars_at_least(&self, n: usize, min: usize) -> Vec<Star> {
        let first = self.stars(n);
        if first.len() >= min {
            return first;
        }
        let (h, w) = self.plane.dim();
        if h < MIN_BINNED || w < MIN_BINNED {
            return first;
        }
        let second = stars(&self.plane, n, false);
        if second.len() > first.len() { second } else { first }
    }
}

/// An edge-convention binned coordinate to an original pixel coordinate (centers at integers): binned center
/// `x_bin = x_edge - 0.5`, then `x_orig = 2 * x_bin + 0.5`, since binned pixel `i` covers original pixels `2i` and
/// `2i + 1`.
pub fn to_original(edge: f64) -> f64 {
    2.0 * (edge - 0.5) + 0.5
}

/// The extractor's detection threshold, in noise sigmas. Chosen on 2026-12-11 against astrometry.net on the 611 saved
/// frames: sigma 3 matched 416 of 594 reference solves within 10″, sigma 2 matched 589, with zero false solves either
/// way. Sigma 3 found too few stars in these sparse 10 s frames.
pub const EXTRACT_SIGMA: f64 = 2.0;

/// The extractor's centroids, brightest first (it sorts by sum and truncates to `max_returned`).
fn centroids(plane: &Array2<f32>, max_stars: usize, open: bool) -> Vec<CentroidResult> {
    let options = ExtractOptions {
        sigma: EXTRACT_SIGMA as f32,
        binary_open: open,
        max_area: Some(200),
        min_area: Some(3),
        max_returned: Some(max_stars),
        ..Default::default()
    };
    Extractor::new().extract(plane, options).centroids
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny deterministic generator: a 64-bit LCG with Box-Muller for normal deviates.
    struct Rng(u64);

    impl Rng {
        fn uniform(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        }

        fn normal(&mut self) -> f64 {
            let (u1, u2) = (self.uniform(), self.uniform());
            (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
        }
    }

    /// Binned positions `(x, y)`, center-at-integer, and peaks; off-integer so a half-pixel slip shows.
    const STARS: [(f64, f64, f64); 5] = [
        (123.3, 401.7, 2000.0),
        (700.6, 88.2, 1500.0),
        (480.45, 270.85, 1000.0),
        (215.8, 150.35, 800.0),
        (860.2, 460.6, 600.0),
    ];

    /// A 540 × 960 plane: noise (mean 100, sigma 5) plus five Gaussian stars (sigma 1.5).
    fn synthetic_plane() -> Array2<f32> {
        plane_with(&STARS)
    }

    /// A 540 × 960 plane: noise (mean 100, sigma 5) plus the given Gaussian stars (sigma 1.5).
    fn plane_with(stars: &[(f64, f64, f64)]) -> Array2<f32> {
        plane_with_sigma(stars, 1.5, 1.5)
    }

    /// As `plane_with`, with the stars' sigma along x and along y given (unequal: a trail).
    fn plane_with_sigma(stars: &[(f64, f64, f64)], sigma_x: f64, sigma_y: f64) -> Array2<f32> {
        let mut rng = Rng(0x5eed_f00d);
        let mut plane = Array2::<f32>::zeros((540, 960));
        for ((y, x), v) in plane.indexed_iter_mut() {
            let mut value = 100.0 + 5.0 * rng.normal();
            for &(sx, sy, peak) in stars {
                let r2 = (x as f64 - sx).powi(2) / (sigma_x * sigma_x) + (y as f64 - sy).powi(2) / (sigma_y * sigma_y);
                value += peak * (-r2 / 2.0).exp();
            }
            *v = value as f32;
        }
        plane
    }


    /// Twenty small faint stars (sigma 0.8 binned pixels, peak 40 on noise sigma 5), as a hazy 0.5 s frame has: the extractor's opening step
    /// erases blobs this small.
    fn small_faint_stars() -> Array2<f32> {
        let mut rng = Rng(0x0bad_cafe);
        let stars: Vec<(f64, f64, f64)> = (0..20).map(|_| (20.0 + 900.0 * rng.uniform(), 20.0 + 500.0 * rng.uniform(), 25.0)).collect();
        let mut plane = plane_with(&[]);
        for &(sx, sy, peak) in &stars {
            for y in (sy as usize - 4)..(sy as usize + 5) {
                for x in (sx as usize - 4)..(sx as usize + 5) {
                    let r2 = (x as f64 - sx).powi(2) + (y as f64 - sy).powi(2);
                    plane[[y, x]] += (peak * (-r2 / (2.0 * 0.7 * 0.7)).exp()) as f32;
                }
            }
        }
        plane
    }

    /// A plane of noise with `count` stars of varied brightness and size at random places, from `seed`.
    fn random_field(seed: u64, count: usize) -> Array2<f32> {
        let mut rng = Rng(seed);
        let mut plane = Array2::<f32>::zeros((540, 960));
        for v in plane.iter_mut() {
            *v = (100.0 + 5.0 * rng.normal()) as f32;
        }
        for _ in 0..count {
            let (sx, sy) = (10.0 + 940.0 * rng.uniform(), 10.0 + 520.0 * rng.uniform());
            let (peak, sigma) = (30.0 + 3000.0 * rng.uniform().powi(2), 0.8 + 1.8 * rng.uniform());
            for y in (sy as usize - 6)..(sy as usize + 7) {
                for x in (sx as usize - 6)..(sx as usize + 7) {
                    let r2 = (x as f64 - sx).powi(2) + (y as f64 - sy).powi(2);
                    plane[[y, x]] += (peak * (-r2 / (2.0 * sigma * sigma)).exp()) as f32;
                }
            }
        }
        plane
    }

    #[test]
    fn detections_match_what_each_separate_extraction_gives_for_sparse_and_crowded_fields() {
        // one extraction for 100 stars stands in for the quality gate's (100), the solver's and the registration's (60), and a count of 40
        for (seed, count) in [(1u64, 0usize), (2, 3), (3, 12), (4, 40), (5, 70), (6, 150), (7, 400), (8, 90)] {
            let plane = random_field(seed, count);
            let det = Detections::from_plane(plane.clone(), 100);
            assert_eq!(det.quality(), plane_quality(&plane, 100), "quality, seed {seed}");
            for n in [1, 8, 40, 60, 100] {
                assert_eq!(det.binned(n), extract_binned(&plane, n), "binned {n}, seed {seed}");
                assert_eq!(det.stars(n), extract_stars(&plane, n), "stars {n}, seed {seed}");
            }
            for (n, min) in [(60, 8), (60, 100), (100, 30)] {
                assert_eq!(det.stars_at_least(n, min), extract_stars_at_least(&plane, n, min), "at least {n}/{min}, seed {seed}");
            }
        }
    }

    #[test]
    fn a_hazy_frame_that_needs_the_second_pass_gives_the_same_stars() {
        let plane = small_faint_stars();
        let det = Detections::from_plane(plane.clone(), 100);
        assert_eq!(det.stars_at_least(60, 8), extract_stars_at_least(&plane, 60, 8));
        assert!(det.stars_at_least(60, 8).len() > det.stars(60).len(), "the fixture must need the second pass");
    }

    #[test]
    fn a_frame_too_small_for_the_extractor_has_no_stars_instead_of_a_panic() {
        let det = Detections::from_plane(Array2::<f32>::zeros((30, 40)), 100);
        assert_eq!((det.stars(60).len(), det.binned(60).len(), det.quality().stars), (0, 0, 0));
        assert!(det.stars_at_least(60, 8).is_empty());
    }

    #[test]
    fn a_round_star_field_measures_round() {
        let q = plane_quality(&synthetic_plane(), 100);
        assert_eq!(q.stars, 5);
        assert!(q.elongation < 1.2, "{q:?}");
        assert!(q.width > 1.5 && q.width < 5.0, "{q:?}");
    }

    #[test]
    fn a_trailed_star_field_is_more_elongated_and_wider() {
        let round = plane_quality(&synthetic_plane(), 100);
        let trailed = plane_quality(&plane_with_sigma(&STARS, 1.5, 3.5), 100);
        assert_eq!(trailed.stars, 5, "{trailed:?}");
        assert!(trailed.elongation > 1.5 * round.elongation, "{trailed:?} vs {round:?}");
        assert!(trailed.width > 1.5 * round.width, "{trailed:?} vs {round:?}");
    }

    // D06: a jump of the mount mid-exposure shows every star twice, each still round and narrow
    #[test]
    fn a_field_seen_twice_is_doubled_and_a_field_seen_once_is_not() {
        let twice: Vec<(f64, f64, f64)> = STARS.iter().flat_map(|&(x, y, f)| [(x, y, f), (x + 14.0, y - 9.0, f * 0.7)]).collect();
        let q = plane_quality(&plane_with(&twice), 100);
        assert!(q.doubled, "{q:?}");
        assert!(!plane_quality(&synthetic_plane(), 100).doubled);
        for seed in 1..=50 {
            assert!(!plane_quality(&random_field(seed, 80), 100).doubled, "seed {seed}");
        }
    }

    #[test]
    fn an_empty_frame_has_no_stars_and_zeroes() {
        assert_eq!(plane_quality(&plane_with(&[]), 100), Quality { stars: 0, width: 0.0, elongation: 0.0, doubled: false });
    }

    #[test]
    fn the_median_is_the_middle_value_and_zero_for_nothing() {
        assert_eq!(median(&mut [3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&mut [4.0, 1.0, 2.0, 3.0]), 2.5);
        assert_eq!(median(&mut []), 0.0);
    }

    #[test]
    fn a_frame_of_small_faint_stars_gets_a_second_look_without_the_opening_step() {
        let plane = small_faint_stars();
        assert!(extract_stars(&plane, 60).len() < 8, "the premise: the usual extraction misses them");
        let found = extract_stars_at_least(&plane, 60, 8);
        assert!(found.len() >= 8, "{} found", found.len());
    }

    #[test]
    fn a_frame_with_enough_stars_is_extracted_as_before() {
        let plane = synthetic_plane();
        assert_eq!(extract_stars_at_least(&plane, 10, 3), extract_stars(&plane, 10));
    }

    #[test]
    fn finds_synthetic_stars() {
        let plane = synthetic_plane();

        let binned = extract_binned(&plane, 10);
        assert_eq!(binned.len(), 5, "{binned:?}");
        for (&(y, x), &(sx, sy, _)) in binned.iter().zip(&STARS) {
            assert!((x - (sx + 0.5)).abs() < 0.3 && (y - (sy + 0.5)).abs() < 0.3, "({y}, {x}) vs ({sy}, {sx})");
        }

        let stars = extract_stars(&plane, 10);
        assert_eq!(stars.len(), 5, "{stars:?}");
        for (star, &(sx, sy, _)) in stars.iter().zip(&STARS) {
            let (ex, ey) = (2.0 * sx + 0.5, 2.0 * sy + 0.5);
            assert!((star.x - ex).abs() < 0.6 && (star.y - ey).abs() < 0.6, "{star:?} vs ({ex}, {ey})");
        }
        assert!(stars.windows(2).all(|w| w[0].flux >= w[1].flux), "{stars:?}");
    }

    /// A faint star, binned `(x, y)` and peak: about 5 noise sigmas at its peak, which on this plane the extractor
    /// finds at sigma 2 but misses at sigma 3 (its threshold-plus-opening needs the neighbors above threshold too).
    /// The sparse 10 s frames are full of these.
    const FAINT: (f64, f64, f64) = (330.4, 330.6, 26.0);

    #[test]
    fn finds_a_faint_star() {
        // Alone, as in a sparse frame: bright stars raise the extractor's global RMS, and so its threshold.
        let plane = plane_with(&[FAINT]);

        let (sx, sy, _) = FAINT;
        let (ex, ey) = (2.0 * sx + 0.5, 2.0 * sy + 0.5);
        let found = extract_stars(&plane, 20);
        assert!(
            found.iter().any(|s| (s.x - ex).abs() < 2.0 && (s.y - ey).abs() < 2.0),
            "faint star at ({ex}, {ey}) not found in {found:?}"
        );
    }

    #[test]
    fn caps_star_count() {
        let plane = synthetic_plane();
        assert_eq!(extract_stars(&plane, 3).len(), 3);
        assert_eq!(extract_binned(&plane, 3).len(), 3);
    }

    #[test]
    fn the_cap_keeps_the_brightest_stars() {
        let plane = synthetic_plane();
        let all = extract_stars(&plane, 100);
        assert!(all.len() > 3, "the synthetic plane needs more than three stars");
        let capped = extract_stars(&plane, 3);
        let fluxes = |s: &[Star]| s.iter().map(|s| s.flux).collect::<Vec<_>>();
        assert_eq!(fluxes(&capped), fluxes(&all[..3]), "the three kept are the three brightest, in order");
    }

    #[test]
    fn blank_plane_has_no_stars() {
        let plane = Array2::<f32>::from_elem((540, 960), 100.0);
        assert!(extract_stars(&plane, 10).is_empty());
        assert!(extract_binned(&plane, 10).is_empty());
    }
}
