//! Focus: a star-size measure on a frame, a fit of size against focuser position, and the sweep that finds the best position.

use freestar_solver::extract::extract_stars_at_least;
use freestar_solver::fits::Frame;
use freestar_solver::luma::bin_bayer;
use ndarray::Array2;

/// Stars a measure needs to be trusted.
pub const MIN_STARS: usize = 5;
const MAX_STARS: usize = 40;
/// Positions a sweep must measure to fit a curve (`best_position` needs 3).
const MIN_SAMPLES: usize = 3;
/// Half-width of the measuring window on the binned plane (so the window is 2 * 7 + 1 = 15 binned pixels, 30 sensor pixels).
const WINDOW: i64 = 7;
/// How far above the noise around it a star's peak must stand to be measured.
const PEAK_SIGMAS: f32 = 6.0;

/// The half-flux diameter of one star, in sensor pixels, from background-subtracted light in a window around `(x, y)` on the
/// binned plane (pixel centers at integers); `None` at an edge or with no light.
fn hfd(plane: &Array2<f32>, x: f64, y: f64) -> Option<f64> {
    let (h, w) = plane.dim();
    let (cx, cy) = (x.round() as i64, y.round() as i64);
    if cx < WINDOW || cy < WINDOW || cx + WINDOW >= w as i64 || cy + WINDOW >= h as i64 {
        return None;
    }
    // Background: the median of the window's border ring.
    let mut ring = Vec::new();
    for d in -WINDOW..=WINDOW {
        for (px, py) in [(cx + d, cy - WINDOW), (cx + d, cy + WINDOW), (cx - WINDOW, cy + d), (cx + WINDOW, cy + d)] {
            ring.push(plane[[py as usize, px as usize]]);
        }
    }
    ring.sort_by(f32::total_cmp);
    let bg = ring[ring.len() / 2];
    // a blob of noise is not a star: the peak must stand well above the ring's spread (the median absolute deviation, as a sigma)
    let mut spread: Vec<f32> = ring.iter().map(|v| (v - bg).abs()).collect();
    spread.sort_by(f32::total_cmp);
    let floor = bg + PEAK_SIGMAS * 1.4826 * spread[spread.len() / 2];
    let lit = (cy - 1..=cy + 1).flat_map(|py| (cx - 1..=cx + 1).map(move |px| (py, px))).any(|(py, px)| plane[[py as usize, px as usize]] > floor);
    if !lit {
        return None;
    }
    let (mut sum, mut moment) = (0.0f64, 0.0f64);
    for py in cy - WINDOW..=cy + WINDOW {
        for px in cx - WINDOW..=cx + WINDOW {
            let v = (plane[[py as usize, px as usize]] - bg).max(0.0) as f64;
            let r = (((px as f64) - x).powi(2) + ((py as f64) - y).powi(2)).sqrt();
            sum += v;
            moment += v * r;
        }
    }
    (sum > 0.0).then(|| 2.0 * moment / sum * 2.0)
}

/// What a frame says about focus: the median half-flux diameter of its stars (sensor pixels) and how many it measured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measure {
    pub hfd: f64,
    pub stars: usize,
}

/// Measures a frame (GRBG mosaic). `None` with fewer than `MIN_STARS` measurable stars.
pub fn measure(frame: &Frame) -> Option<Measure> {
    let plane = bin_bayer(frame);
    let mut sizes: Vec<f64> = extract_stars_at_least(&plane, MAX_STARS, MIN_STARS)
        .iter()
        .filter_map(|s| hfd(&plane, (s.x - 0.5) / 2.0, (s.y - 0.5) / 2.0))
        .collect();
    if sizes.len() < MIN_STARS {
        eprintln!("focus: {} stars measured, {MIN_STARS} needed", sizes.len()); // D94: why a position was skipped
        return None;
    }
    sizes.sort_by(f64::total_cmp);
    Some(Measure { hfd: sizes[sizes.len() / 2], stars: sizes.len() })
}

/// The position of least star size from `(position, hfd)` samples: a least-squares parabola on the samples, whose vertex must
/// lie inside the sampled range; `None` for fewer than 3 samples, a parabola that opens downward, or a vertex outside.
pub fn best_position(samples: &[(f64, f64)]) -> Option<f64> {
    if samples.len() < 3 {
        return None;
    }
    let n = samples.len() as f64;
    let mean_x = samples.iter().map(|s| s.0).sum::<f64>() / n;
    let (mut sxx, mut sxy, mut sx3, mut sx4, mut sx2y) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let mean_y = samples.iter().map(|s| s.1).sum::<f64>() / n;
    for &(x, y) in samples {
        let (u, v) = (x - mean_x, y - mean_y);
        sxx += u * u;
        sxy += u * v;
        sx3 += u * u * u;
        sx4 += u * u * u * u;
        sx2y += u * u * v;
    }
    // y = a u^2 + b u + c on centered u; with the mean of u^2 removed from the quadratic column.
    let mean_u2 = sxx / n;
    let s22 = sx4 - n * mean_u2 * mean_u2;
    let s12 = sx3;
    let s2y = sx2y;
    let det = sxx * s22 - s12 * s12;
    if det.abs() < 1e-12 {
        return None;
    }
    let a = (sxx * s2y - s12 * sxy) / det;
    let b = (s22 * sxy - s12 * s2y) / det;
    if a <= 0.0 {
        return None;
    }
    let vertex = mean_x - b / (2.0 * a);
    let (lo, hi) = samples.iter().fold((f64::MAX, f64::MIN), |(l, h), s| (l.min(s.0), h.max(s.0)));
    (vertex >= lo && vertex <= hi).then_some(vertex)
}

/// A focuser the sweep drives: positions are in its own steps.
pub trait Focuser {
    fn position(&mut self) -> Result<i64, &'static str>;
    fn move_to(&mut self, position: i64) -> Result<(), &'static str>;
}

/// Under the hand-over the focuser is `freestar-optics`'s.
impl Focuser for freestar_optics::client::Client {
    fn position(&mut self) -> Result<i64, &'static str> {
        Self::position(self).ok_or("focuser")
    }
    fn move_to(&mut self, position: i64) -> Result<(), &'static str> {
        self.move_and_wait(position)
    }
}

impl<F: Focuser + ?Sized> Focuser for Box<F> {
    fn position(&mut self) -> Result<i64, &'static str> {
        (**self).position()
    }
    fn move_to(&mut self, position: i64) -> Result<(), &'static str> {
        (**self).move_to(position)
    }
}

/// How far past a position an upward move goes before it comes back (stock goes 80 to 120 steps past; the gears have play).
const PLAY: i64 = 80;

/// Moves from `from` to `to`, and always arrives from above: an upward move goes `PLAY` steps past first.
fn arrive(focuser: &mut dyn Focuser, from: i64, to: i64) -> Result<(), &'static str> {
    if to > from {
        focuser.move_to((to + PLAY).min(crate::focuser::MAX_POSITION))?;
    }
    focuser.move_to(to)
}

/// Why a sweep gave up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FocusError {
    Focuser(&'static str),
    /// A frame at this position had too few stars to measure.
    NoStars(i64),
    /// The samples do not bottom out inside the sweep (the best position is outside it, or the curve is flat).
    NoMinimum,
    Stopped,
}

/// The result of a sweep.
#[derive(Debug, Clone, PartialEq)]
pub struct Sweep {
    pub best: i64,
    pub samples: Vec<(i64, f64)>,
}

/// Sweeps `start..=end` in `step`s (any order the caller gives: `start` may exceed `end`), grabbing a frame at each position,
/// fits the star size, moves to the best position and returns it. The focuser is left at the start position on failure.
pub fn sweep(
    focuser: &mut impl Focuser,
    mut grab: impl FnMut() -> Result<Frame, &'static str>,
    start: i64,
    end: i64,
    step: i64,
    stopped: impl Fn() -> bool,
    mut on_point: impl FnMut(&[(i64, f64)]),
) -> Result<Sweep, FocusError> {
    let origin = focuser.position().map_err(FocusError::Focuser)?;
    let mut at = origin;
    let mut go = |focuser: &mut dyn Focuser, to: i64| {
        let r = arrive(focuser, at, to);
        at = to;
        r
    };
    let step = step.abs().max(1) * if end >= start { 1 } else { -1 };
    let mut samples = Vec::new();
    let mut first_unmeasured = None;
    let mut p = start;
    let outcome = loop {
        if stopped() {
            break Err(FocusError::Stopped);
        }
        if let Err(e) = go(focuser, p) {
            break Err(FocusError::Focuser(e));
        }
        match grab().map_err(FocusError::Focuser) {
            // a stop cuts the camera connection, so a grab that fails after one is the stop, not a failing camera
            Err(_) if stopped() => break Err(FocusError::Stopped),
            Err(e) => break Err(e),
            // far from focus a sparse field's few stars spread out and fade: that position is skipped, and the fit uses the rest
            Ok(f) => match measure(&f) {
                None => {
                    first_unmeasured.get_or_insert(p);
                }
                Some(m) => {
                    samples.push((p, m.hfd));
                    on_point(&samples.iter().map(|&(p, h)| (p, h)).collect::<Vec<_>>());
                }
            },
        }
        if p == end || (step > 0 && p + step > end) || (step < 0 && p + step < end) {
            break Ok(());
        }
        p += step;
    };
    let done = outcome.and_then(|()| {
        if let (Some(p), true) = (first_unmeasured, samples.len() < MIN_SAMPLES) {
            return Err(FocusError::NoStars(p));
        }
        let pts: Vec<(f64, f64)> = samples.iter().map(|&(p, h)| (p as f64, h)).collect();
        best_position(&pts).map(|b| b.round() as i64).ok_or(FocusError::NoMinimum)
    });
    match done {
        Ok(best) => {
            go(focuser, best).map_err(FocusError::Focuser)?;
            Ok(Sweep { best, samples })
        }
        Err(e) => {
            let _ = go(focuser, origin);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freestar_solver::fits::Header;

    const W: usize = 400;
    const H: usize = 300;

    /// A GRBG mosaic of Gaussian stars of the given sigma (sensor pixels) on a noisy sky.
    fn field(sigma: f64, seed: u64) -> Frame {
        let mut px = vec![0f64; W * H];
        let mut s = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let mut next = move || {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 33) as f64 / (1u64 << 31) as f64
        };
        let stars: Vec<(f64, f64)> = (0..30).map(|_| (40.0 + next() * (W as f64 - 80.0), 40.0 + next() * (H as f64 - 80.0))).collect();
        for (i, &(sx, sy)) in stars.iter().enumerate() {
            let amp = 6000.0 / (sigma * sigma) * (1.0 + (i % 3) as f64 * 0.5);
            for y in (sy as i64 - 20)..(sy as i64 + 20) {
                for x in (sx as i64 - 20)..(sx as i64 + 20) {
                    let d2 = (x as f64 - sx).powi(2) + (y as f64 - sy).powi(2);
                    px[y as usize * W + x as usize] += amp * (-d2 / (2.0 * sigma * sigma)).exp();
                }
            }
        }
        let pixels = px.iter().map(|v| (500.0 + v + (next() - 0.5) * 8.0).clamp(0.0, 65535.0) as u16).collect();
        Frame { width: W, height: H, pixels, header: Header { bayer: Some("GRBG".into()), ..Header::default() } }
    }

    // D94: the short focus frames of a sparse field; the extractor's opening step erases small faint stars
    #[test]
    fn small_faint_stars_are_still_measured() {
        let mut f = field(1.5, 1);
        let mut seed = 7u64;
        for (i, p) in f.pixels.iter_mut().enumerate() {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let (x, y) = ((i % W) as f64, (i / W) as f64);
            let mut v = 500.0 + ((seed >> 60) as f64 - 7.5);
            for k in 0..12 {
                let (sx, sy) = (60.0 + (k % 4) as f64 * 91.0, 60.0 + (k / 4) as f64 * 91.0);
                v += 60.0 * (-((x - sx).powi(2) + (y - sy).powi(2)) / (2.0 * 1.0 * 1.0)).exp();
            }
            *p = v as u16;
        }
        assert!(freestar_solver::extract::extract_stars(&bin_bayer(&f), MAX_STARS).len() < MIN_STARS, "the premise: the usual extraction misses them");
        assert!(measure(&f).is_some());
    }

    #[test]
    fn noise_alone_is_not_a_measure_even_without_the_opening_step() {
        for seed in 1..=20u64 {
            let mut f = field(1.5, 1);
            let mut s = seed;
            for p in f.pixels.iter_mut() {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                *p = 480 + (0..4).map(|k| ((s >> (40 + 6 * k)) & 15) as u16).sum::<u16>();
            }
            assert_eq!(measure(&f), None, "seed {seed}");
        }
    }

    #[test]
    fn star_size_grows_as_a_frame_goes_out_of_focus() {
        let sharp = measure(&field(1.5, 1)).unwrap();
        let soft = measure(&field(3.0, 1)).unwrap();
        let blur = measure(&field(5.0, 1)).unwrap();
        assert!(sharp.stars >= MIN_STARS);
        assert!(sharp.hfd < soft.hfd && soft.hfd < blur.hfd, "{sharp:?} {soft:?} {blur:?}");
    }

    #[test]
    fn a_blank_frame_cannot_be_measured() {
        let f = Frame { width: W, height: H, pixels: vec![500; W * H], header: Header { bayer: Some("GRBG".into()), ..Header::default() } };
        assert_eq!(measure(&f), None);
    }

    #[test]
    fn the_parabola_vertex_is_found_inside_the_samples_only() {
        let pts: Vec<(f64, f64)> = (0..9).map(|i| (100.0 + 10.0 * i as f64, 2.0 + 0.01 * (100.0 + 10.0 * i as f64 - 137.0).powi(2))).collect();
        assert!((best_position(&pts).unwrap() - 137.0).abs() < 0.01);
        let outside: Vec<(f64, f64)> = (0..9).map(|i| (100.0 + 10.0 * i as f64, 2.0 + 0.01 * (100.0 + 10.0 * i as f64 - 300.0).powi(2))).collect();
        assert_eq!(best_position(&outside), None, "the minimum lies beyond the sweep");
        assert_eq!(best_position(&pts[..2]), None);
        let down: Vec<(f64, f64)> = pts.iter().map(|&(x, y)| (x, -y)).collect();
        assert_eq!(best_position(&down), None);
    }

    /// A focuser whose position the test's camera can see.
    struct Fake {
        at: std::rc::Rc<std::cell::Cell<i64>>,
        moves: Vec<i64>,
    }
    impl Fake {
        fn new(at: i64) -> Fake {
            Fake { at: std::rc::Rc::new(std::cell::Cell::new(at)), moves: vec![] }
        }
    }
    impl Focuser for Fake {
        fn position(&mut self) -> Result<i64, &'static str> {
            Ok(self.at.get())
        }
        fn move_to(&mut self, p: i64) -> Result<(), &'static str> {
            self.at.set(p);
            self.moves.push(p);
            Ok(())
        }
    }

    #[test]
    fn a_sweep_finds_the_focus_and_leaves_the_focuser_there() {
        let mut f = Fake::new(1500);
        let at = f.at.clone();
        let result = sweep(&mut f, || Ok(field(1.5 + (at.get() - 1000).abs() as f64 / 150.0, 7)), 700, 1300, 100, || false, |_| {}).unwrap();
        assert!((result.best - 1000).abs() <= 25, "{result:?}");
        assert_eq!(result.samples.len(), 7);
        assert_eq!((f.at.get(), *f.moves.last().unwrap()), (result.best, result.best));
    }

    #[test]
    fn a_sweep_reaches_every_position_from_above_and_reports_each_point() {
        // the gears have play: stock goes 80 to 120 steps past a position and comes back, so each one is reached from above
        for origin in [1500, 600] {
            let mut f = Fake::new(origin);
            let at = f.at.clone();
            let mut seen = Vec::new();
            let result = sweep(&mut f, || Ok(field(1.5 + (at.get() - 1000).abs() as f64 / 150.0, 7)), 700, 1300, 100, || false, |pts| seen.push(pts.len())).unwrap();
            assert_eq!(seen, (1..=7).collect::<Vec<_>>(), "the curve after every sample, growing by one");
            let landed: Vec<i64> = result.samples.iter().map(|s| s.0).chain([result.best]).collect();
            for (i, m) in f.moves.iter().enumerate().filter(|(_, m)| landed.contains(m)) {
                let before = if i == 0 { origin } else { f.moves[i - 1] };
                assert!(before > *m, "move {i} to {m} came from {before}, below it: {:?}", f.moves);
            }
            assert!(f.moves.iter().all(|m| (0..=2600).contains(m)), "{:?}", f.moves);
        }
    }

    #[test]
    fn a_sweep_in_a_sparse_field_goes_on_past_positions_where_the_stars_are_too_faint_to_measure() {
        // far from focus the few stars spread out and fade below the measure's minimum: those positions are skipped, not fatal
        let blank = || Frame { width: W, height: H, pixels: vec![500; W * H], header: Header { bayer: Some("GRBG".into()), ..Header::default() } };
        let mut f = Fake::new(1500);
        let at = f.at.clone();
        let grab = || Ok(if (at.get() - 1000).abs() > 250 { blank() } else { field(1.5 + (at.get() - 1000).abs() as f64 / 150.0, 7) });
        let mut seen = Vec::new();
        let result = sweep(&mut f, grab, 700, 1300, 100, || false, |pts| seen.push(pts.len())).unwrap();
        assert!((result.best - 1000).abs() <= 25, "{result:?}");
        assert_eq!(result.samples.len(), 5, "only the measurable positions are samples");
        assert_eq!(seen, vec![1, 2, 3, 4, 5]);
        // two measurable positions are too few to trust
        let mut g = Fake::new(1500);
        let at2 = g.at.clone();
        let two = || Ok(if (at2.get() - 1000).abs() > 50 { blank() } else { field(2.0, 7) });
        assert_eq!(sweep(&mut g, two, 700, 1300, 100, || false, |_| {}), Err(FocusError::NoStars(700)));
        assert_eq!(g.at.get(), 1500);
    }

    #[test]
    fn a_stop_that_cuts_the_camera_mid_exposure_is_a_stop_not_a_camera_failure() {
        // review R20: the stop cuts the camera connection, so the grab in flight fails; the sweep reported that failure, and the app showed
        // `AutoFocus fail` instead of a cancel
        let mut f = Fake::new(1500);
        let cut = std::cell::Cell::new(false);
        let grab = || {
            cut.set(true);
            Err("camera")
        };
        assert_eq!(sweep(&mut f, grab, 700, 1300, 100, || cut.get(), |_| {}), Err(FocusError::Stopped));
        assert_eq!(f.at.get(), 1500);
        assert_eq!(sweep(&mut f, || Err("camera"), 700, 1300, 100, || false, |_| {}), Err(FocusError::Focuser("camera")), "a real failure stays one");
    }

    #[test]
    fn a_sweep_that_cannot_find_the_minimum_or_is_stopped_puts_the_focuser_back() {
        let mut f = Fake::new(1500);
        let at = f.at.clone();
        // The focus lies beyond the swept range: size falls all the way to the end.
        let r = sweep(&mut f, || Ok(field(1.5 + (2000 - at.get()) as f64 / 200.0, 3)), 700, 1300, 100, || false, |_| {});
        assert_eq!(r, Err(FocusError::NoMinimum));
        assert_eq!(f.at.get(), 1500);
        assert_eq!(sweep(&mut f, || Ok(field(2.0, 3)), 700, 1300, 100, || true, |_| {}), Err(FocusError::Stopped));
        assert_eq!(f.at.get(), 1500);
        let blank = || Ok(Frame { width: W, height: H, pixels: vec![500; W * H], header: Header::default() });
        assert_eq!(sweep(&mut f, blank, 700, 1300, 100, || false, |_| {}), Err(FocusError::NoStars(700)));
        assert_eq!(f.at.get(), 1500);
    }
}
