//! The running stacker: a per-pixel Welford mean with sigma-clipped rejection once a pixel has four samples. The first four go in
//! unclipped, so the brightest of them is remembered and taken out again at the fourth if the other three disown it.
//!
//! Resident state is a mean, a sum of squared deviations and a count per pixel and channel (about 62 MB for a
//! 1080 x 1920 frame; the early peaks add 12 MB until the eighth frame), plus the frame being added. Missing (NaN) pixels are not counted.

use crate::sharpen::sky_of;
use crate::debayer::Rgb;

/// What a stack run did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub frames: u32,
    /// Pixel samples (over all channels) dropped as outliers.
    pub rejected: u64,
}

/// A pixel is clipped only once it has this many samples.
const MIN_SAMPLES: u16 = 4;
/// The early peaks are kept for this many frames. Past it only pixels that drift into view late still lack samples, and they go unguarded.
const PEAK_FRAMES: u32 = 8;
/// Until the frame noise is measured, no pixel is clipped; a deviation under this many ADU never is.
const ABS_FLOOR: f32 = 2.0;
/// With streaks kept, a pixel's brightest sample is shown if it stands this many spreads above the stacked value. Well over the
/// clip: among hundreds of frames, plain noise passes 3.5 spreads in many pixels.
const STREAK_SIGMA: f32 = 5.0;

#[derive(Clone)]
pub struct Stacker {
    width: usize,
    height: usize,
    kappa: f32,
    mean: [Vec<f32>; 3],
    m2: [Vec<f32>; 3],
    n: [Vec<u16>; 3],
    /// The brightest of a pixel's first `MIN_SAMPLES` samples: a satellite or plane that no clipping had yet seen.
    /// Whole numbers, 0 for none; empty after `PEAK_FRAMES`.
    peak: [Vec<u16>; 3],
    /// Every pixel's brightest sample, clipped or not, in whole numbers (12 MB for a frame); empty unless streaks are kept.
    brightest: [Vec<u16>; 3],
    counts: Counts,
    /// The first frame, kept until the second arrives to measure the frame noise from their difference.
    first: Option<Rgb>,
    /// Per-channel frame noise (robust sigma of the difference of two frames over root two); the spread never goes below it.
    noise: Option<[f32; 3]>,
}

impl Stacker {
    /// A copy that can only be finished (`finish_covered`): the mean, the counts and the sizes, not the spread planes or the kept first frame,
    /// which finishing never reads and which are over half of the memory of the stack (review R24). Adding a frame to it panics.
    pub fn for_finish(&self) -> Stacker {
        Stacker { width: self.width, height: self.height, kappa: self.kappa, mean: self.mean.clone(), m2: Default::default(), peak: Default::default(), brightest: Default::default(), n: self.n.clone(), counts: self.counts, first: None, noise: self.noise }
    }

    pub fn new(width: usize, height: usize, kappa: f32) -> Stacker {
        let plane = || vec![0f32; width * height];
        let cnt = || vec![0u16; width * height];
        Stacker {
            width,
            height,
            kappa,
            mean: [plane(), plane(), plane()],
            m2: [plane(), plane(), plane()],
            n: [cnt(), cnt(), cnt()],
            peak: [cnt(), cnt(), cnt()],
            brightest: Default::default(),
            counts: Counts::default(),
            first: None,
            noise: None,
        }
    }

    /// Shows what the clip takes out: the finished picture has each pixel's brightest sample where it stands far above the stacked
    /// value (satellites, planes, meteors). Set before the first frame is added.
    pub fn keep_streaks(&mut self) {
        let plane = || vec![0u16; self.width * self.height];
        self.brightest = [plane(), plane(), plane()];
    }

    /// Adds a frame already on the reference grid. A frame of another size is ignored (the caller refuses it first).
    pub fn add(&mut self, frame: &Rgb) {
        if frame.width != self.width || frame.height != self.height {
            return;
        }
        self.counts.frames += 1;
        if self.noise.is_none() {
            match self.first.take() {
                None => self.first = Some(frame.clone()),
                Some(first) => self.noise = Some(frame_noise(&first, frame)),
            }
        }
        // a thread a channel: they share nothing, and this was most of a stack step on one core
        let (kappa, noise) = (self.kappa, self.noise);
        let [m0, m1, m2] = &mut self.mean;
        let [s0, s1, s2] = &mut self.m2;
        let [n0, n1, n2] = &mut self.n;
        let [p0, p1, p2] = &mut self.peak;
        let [b0, b1, b2] = &mut self.brightest; // empty planes unless streaks are kept
        let channels = [(m0, s0, n0, p0, b0), (m1, s1, n1, p1, b1), (m2, s2, n2, p2, b2)];
        self.counts.rejected += std::thread::scope(|scope| {
            let work: Vec<_> = channels
                .into_iter()
                .enumerate()
                .map(|(c, (mean, m2, n, peak, brightest))| {
                    let (values, noise) = (&frame.planes[c], noise.map(|x| x[c]));
                    scope.spawn(move || add_channel(values, kappa, noise, mean, m2, n, peak, brightest))
                })
                .collect();
            work.into_iter().map(|t| t.join().expect("a channel's thread")).sum::<u64>()
        });
        if self.counts.frames >= PEAK_FRAMES {
            self.peak = Default::default();
        }
    }

    /// The stacked frame (a pixel with no sample is NaN) and what was done.
    pub fn finish(self) -> (Rgb, Counts) {
        self.finish_covered(0.0)
    }

    /// As `finish`, and a pixel with fewer samples than `min_cover` of the frames added is NaN too (the edges where
    /// the frames do not overlap).
    // the pixel loop indexes several planes at once
    #[allow(clippy::needless_range_loop)]
    pub fn finish_covered(self, min_cover: f32) -> (Rgb, Counts) {
        let need = ((self.counts.frames as f32 * min_cover).ceil() as u32).max(1);
        let mut planes = self.mean;
        if let (Some(noise), false) = (self.noise, self.brightest[0].is_empty()) {
            for i in 0..self.width * self.height {
                let above = |c: usize| {
                    let n = self.n[c][i];
                    n >= MIN_SAMPLES && f32::from(self.brightest[c][i]) - planes[c][i] > STREAK_SIGMA * (self.m2[c][i] / (n - 1) as f32).sqrt().max(noise[c]).max(ABS_FLOOR)
                };
                let lit = [above(0), above(1), above(2)];
                // in one color only it is the sensor's own (a warm pixel, a spike of noise), not something in the sky
                if lit.iter().filter(|&&l| l).count() >= 2 {
                    for c in (0..3).filter(|&c| lit[c]) {
                        planes[c][i] = f32::from(self.brightest[c][i]);
                    }
                }
            }
        }
        for (plane, n) in planes.iter_mut().zip(&self.n) {
            for (v, &k) in plane.iter_mut().zip(n) {
                if (k as u32) < need {
                    *v = f32::NAN;
                }
            }
        }
        (Rgb { width: self.width, height: self.height, planes }, self.counts)
    }
}

/// One channel of `Stacker::add`: the samples rejected.
#[allow(clippy::too_many_arguments)]
fn add_channel(values: &[f32], kappa: f32, noise: Option<f32>, mean: &mut [f32], m2: &mut [f32], count: &mut [u16], peak: &mut [u16], brightest: &mut [u16]) -> u64 {
    let mut rejected = 0;
    for (i, &v) in values.iter().enumerate() {
        if v.is_nan() {
            continue;
        }
        if let Some(b) = brightest.get_mut(i) {
            *b = (*b).max((v + 0.5) as u16);
        }
        let n = count[i];
        if let (true, Some(noise)) = (n >= MIN_SAMPLES, noise) {
            let sd = (m2[i] / (n - 1) as f32).sqrt().max(noise).max(ABS_FLOOR);
            if (v - mean[i]).abs() > kappa * sd {
                rejected += 1;
                continue;
            }
        }
        let n1 = n + 1;
        let d = v - mean[i];
        mean[i] += d / n1 as f32;
        m2[i] += d * (v - mean[i]);
        count[i] = n1;
        if n1 <= MIN_SAMPLES && !peak.is_empty() {
            // rounded, and saturating at 0, which is never taken for an outlier
            peak[i] = peak[i].max((v + 0.5) as u16);
            if let (true, Some(noise)) = (n1 == MIN_SAMPLES, noise) {
                rejected += drop_outlying_peak(kappa, noise, &mut mean[i], &mut m2[i], &mut count[i], &mut peak[i]);
            }
        }
    }
    rejected
}

/// Takes the pixel's brightest early sample back out of the mean if it lies outside the clip of the others: 1 when it did.
fn drop_outlying_peak(kappa: f32, noise: f32, mean: &mut f32, m2: &mut f32, count: &mut u16, peak: &mut u16) -> u64 {
    let (n, top) = (f32::from(*count), f32::from(*peak));
    let rest = (*mean * n - top) / (n - 1.0);
    let spread = (*m2 - (top - *mean) * (top - rest)).max(0.0);
    let sd = (spread / (n - 2.0)).sqrt().max(noise).max(ABS_FLOOR);
    if !(top > 0.0 && top - rest > kappa * sd) {
        return 0;
    }
    (*mean, *m2, *count) = (rest, spread, *count - 1);
    // the others have been judged; only what comes now can be the peak of the next look
    *peak = 0;
    1
}

/// Per channel: the robust sigma of `b - a` over the pixels present in both, over root two.
fn frame_noise(a: &Rgb, b: &Rgb) -> [f32; 3] {
    let mut out = [0f32; 3];
    for (c, o) in out.iter_mut().enumerate() {
        let mut d: Vec<f32> = a.planes[c].iter().zip(&b.planes[c]).filter(|(x, y)| !x.is_nan() && !y.is_nan()).map(|(x, y)| y - x).collect();
        if d.is_empty() {
            continue;
        }
        let mid = d.len() / 2;
        let med = *d.select_nth_unstable_by(mid, |x, y| x.total_cmp(y)).1;
        let mut dev: Vec<f32> = d.iter().map(|v| (v - med).abs()).collect();
        let mad = *dev.select_nth_unstable_by(mid, |x, y| x.total_cmp(y)).1;
        *o = 1.4826 * mad / std::f32::consts::SQRT_2;
    }
    out
}

/// Scales red and blue so their medians (the sky) equal green's, which is what stock's stacks do: the sky comes out neutral and a
/// star's red and blue light is multiplied with it. (Until 2026-12-24 the channels were shifted: equal medians, but the stars kept
/// the sensor's raw color, red at half of stock's.) A sky within the noise of zero has no ratio worth scaling by and is shifted
/// instead, with a mix of the two in between; the scale is held within `MAX_BALANCE` either way and a shift makes up the rest, so
/// the color never jumps from one snapshot to the next. Missing pixels are left missing.
pub fn balance_background(img: &mut Rgb) {
    /// The most a channel is scaled by, either way (the skies measured needed 1.4 to 2.2).
    const MAX_BALANCE: f32 = 5.0;
    /// How far above zero, in noise widths, a median starts to count for the scale, and from where it counts fully.
    const FROM: f32 = 2.0;
    const FULL: f32 = 6.0;
    let Some((g, g_noise)) = sky_of(&img.planes[1]) else { return };
    for c in [0, 2] {
        let Some((m, noise)) = sky_of(&img.planes[c]) else { continue };
        // the trust in the ratio: 0 for a median at or near zero, 1 for one far above its noise
        let trust = |m: f32, noise: f32| if m <= 0.0 { 0.0 } else { ((m / noise.max(1e-6) - FROM) / (FULL - FROM)).clamp(0.0, 1.0) };
        let w = trust(m, noise).min(trust(g, g_noise));
        let scale = if w > 0.0 { 1.0 + w * ((g / m).clamp(1.0 / MAX_BALANCE, MAX_BALANCE) - 1.0) } else { 1.0 };
        let shift = g - m * scale;
        img.planes[c].iter_mut().for_each(|v| *v = *v * scale + shift);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(w: usize, h: usize, v: f32) -> Rgb {
        Rgb { width: w, height: h, planes: [vec![v; w * h], vec![v; w * h], vec![v; w * h]] }
    }

    #[test]
    fn the_mean_of_equal_frames_is_the_frame() {
        let mut s = Stacker::new(3, 2, 3.0);
        for _ in 0..5 {
            s.add(&flat(3, 2, 1234.0));
        }
        let (out, counts) = s.finish();
        assert!(out.planes.iter().all(|p| p.iter().all(|&v| v == 1234.0)));
        assert_eq!(counts, Counts { frames: 5, rejected: 0 });
    }

    #[test]
    fn noisy_frames_average_to_their_mean() {
        let mut s = Stacker::new(2, 2, 3.0);
        for k in 0..6 {
            s.add(&flat(2, 2, 1000.0 + [-3.0, 3.0][k % 2]));
        }
        let (out, counts) = s.finish();
        assert!(out.planes[0].iter().all(|&v| (v - 1000.0).abs() < 1e-3));
        assert_eq!(counts.rejected, 0, "ordinary noise is not rejected");
    }

    #[test]
    fn one_bright_pixel_in_one_frame_of_seven_does_not_show() {
        let mut s = Stacker::new(4, 4, 3.0);
        for k in 0..7 {
            let mut f = flat(4, 4, 1000.0 + (k % 3) as f32);
            if k == 5 {
                f.planes[1][6] = 60000.0; // a satellite trail pixel
            }
            s.add(&f);
        }
        let (out, counts) = s.finish();
        assert!((out.planes[1][6] - 1001.0).abs() < 1.0, "got {}", out.planes[1][6]);
        assert!((out.planes[1][5] - 1001.0).abs() < 1.0, "the neighbor is untouched");
        assert_eq!(counts.rejected, 1);
    }

    #[test]
    fn a_trail_in_any_of_the_first_four_frames_is_taken_out_again() {
        for bad in 0..4 {
            let mut s = Stacker::new(4, 4, 3.5);
            for k in 0..20 {
                let mut f = flat(4, 4, 1000.0 + (k % 3) as f32);
                if k == bad {
                    f.planes[1][6] = 60000.0; // a satellite trail pixel
                }
                s.add(&f);
            }
            let (out, counts) = s.finish();
            assert!((out.planes[1][6] - 1001.0).abs() < 1.0, "trail in frame {bad}: got {}", out.planes[1][6]);
            assert_eq!(counts.rejected, 1, "trail in frame {bad}");
        }
    }

    #[test]
    fn the_early_peaks_are_given_back_after_the_eighth_frame() {
        let mut s = Stacker::new(2, 1, 3.5);
        let mut late = flat(2, 1, 100.0);
        for c in 0..3 {
            late.planes[c][1] = f32::NAN; // a pixel that drifts into view only later
        }
        for k in 0..8 {
            assert!(!s.peak[0].is_empty(), "held before frame {k}");
            s.add(&late);
        }
        assert!(s.peak.iter().all(|p| p.capacity() == 0), "freed, not only cleared");
        for _ in 0..5 {
            s.add(&flat(2, 1, 100.0));
        }
        let (out, _) = s.finish();
        assert_eq!(out.planes[0], vec![100.0, 100.0]);
    }

    #[test]
    fn a_pixel_missing_in_some_frames_is_the_mean_of_the_rest_and_never_seen_is_missing() {
        let mut s = Stacker::new(2, 1, 3.0);
        for k in 0..4 {
            let mut f = flat(2, 1, 100.0 + 10.0 * k as f32);
            f.planes[0][0] = f32::NAN; // missing everywhere
            if k < 2 {
                f.planes[2][1] = f32::NAN; // missing in the first two
            }
            s.add(&f);
        }
        let (out, _) = s.finish();
        assert!(out.planes[0][0].is_nan());
        assert!((out.planes[2][1] - 125.0).abs() < 1e-3, "mean of 120 and 130");
        assert!((out.planes[2][0] - 115.0).abs() < 1e-3);
    }

    /// Deterministic roughly-Gaussian noise (sum of uniforms).
    fn noisy(w: usize, h: usize, base: f32, sd: f32, seed: &mut u64) -> Rgb {
        let mut next = || {
            *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((*seed >> 33) as f32) / (1u64 << 31) as f32
        };
        let mut plane = || (0..w * h).map(|_| base + sd * ((0..12).map(|_| next()).sum::<f32>() - 6.0)).collect::<Vec<f32>>();
        Rgb { width: w, height: h, planes: [plane(), plane(), plane()] }
    }

    #[test]
    fn gaussian_frame_noise_is_almost_never_clipped_and_averages_down() {
        let mut seed = 7;
        let mut s = Stacker::new(60, 60, 3.5);
        for _ in 0..12 {
            s.add(&noisy(60, 60, 1000.0, 30.0, &mut seed));
        }
        let (out, counts) = s.finish();
        let total = 12 * 3 * 3600;
        assert!(counts.rejected * 100 < total as u64, "rejected {} of {total}", counts.rejected);
        let m = out.planes[1].iter().sum::<f32>() / 3600.0;
        let sd = (out.planes[1].iter().map(|v| (v - m).powi(2)).sum::<f32>() / 3600.0).sqrt();
        assert!(sd < 30.0 / 3.0, "stacked sd {sd} should be near 30/sqrt(12) = 8.7");
    }

    #[test]
    fn balance_scales_each_channel_to_greens_sky_and_leaves_missing_alone() {
        // a sky of 100, 200 and 50 in red, green and blue, with one star 200 above it in each, and a missing pixel in red
        let mut img = Rgb { width: 4, height: 1, planes: [vec![100.0, 100.0, 300.0, f32::NAN], vec![200.0, 200.0, 400.0, 200.0], vec![50.0, 50.0, 250.0, 50.0]] };
        balance_background(&mut img);
        // the sky is neutral, and the star's light is scaled with its channel: stock's stacks do this (red and blue stars come out
        // 2.2 and 1.4 times ours on the same frames, the ratio of the green sky to theirs; `stack-color.md`)
        assert_eq!(img.planes[0][..3], [200.0, 200.0, 600.0]);
        assert!(img.planes[0][3].is_nan());
        assert_eq!(img.planes[1], vec![200.0, 200.0, 400.0, 200.0]);
        assert_eq!(img.planes[2], vec![200.0, 200.0, 1000.0, 200.0]);
    }

    #[test]
    fn a_channel_with_no_sky_to_scale_by_is_shifted_as_before() {
        // a sky at or under zero (a dark over-subtracted) or far from green's has no ratio worth trusting
        let mut img = Rgb { width: 2, height: 1, planes: [vec![0.0, 10.0], vec![200.0, 210.0], vec![1.0, 2.0]] };
        balance_background(&mut img);
        assert_eq!(img.planes[0], vec![200.0, 210.0]);
        assert_eq!(img.planes[2], vec![209.0, 210.0]);
    }

    /// A dim sky read a hair to either side of the largest scale must not change a star's color.
    #[test]
    fn the_balance_does_not_jump_at_the_largest_scale() {
        let star_red = |sky: f32| {
            let mut img = Rgb { width: 3, height: 1, planes: [vec![sky, sky, 100.0], vec![5.0, 5.0, 100.0], vec![5.0, 5.0, 100.0]] };
            balance_background(&mut img);
            assert!((img.planes[0][0] - 5.0).abs() < 1e-3, "the sky is neutral");
            img.planes[0][2]
        };
        let (under, over) = (star_red(1.01), star_red(0.99));
        assert!((under - over).abs() < 0.05 * under, "{under} and {over}");
    }

    /// A median within the noise of zero says nothing about a ratio: the channel is shifted, not multiplied.
    #[test]
    fn a_sky_within_the_noise_of_zero_is_shifted_not_scaled() {
        let red = vec![-2.0, 0.0, 1.0, 2.0, 4.0];
        let green = vec![3.0, 4.0, 5.0, 6.0, 7.0];
        let mut img = Rgb { width: 5, height: 1, planes: [red, green.clone(), green] };
        balance_background(&mut img);
        assert_eq!(img.planes[0], vec![2.0, 4.0, 5.0, 6.0, 8.0]);
    }

    #[test]
    fn a_copy_for_finishing_gives_the_same_picture_without_the_spread_planes() {
        let mut s = Stacker::new(4, 2, 3.0);
        for k in 0..4 {
            s.add(&flat(4, 2, 100.0 + k as f32));
        }
        let copy = s.for_finish();
        assert!(copy.m2.iter().all(Vec::is_empty) && copy.peak.iter().all(Vec::is_empty) && copy.first.is_none());
        let (a, ca) = copy.finish_covered(0.5);
        let (b, cb) = s.finish_covered(0.5);
        assert_eq!((a.planes, ca.frames), (b.planes, cb.frames));
    }

    #[test]
    fn a_frame_of_another_size_is_not_added() {
        let mut s = Stacker::new(2, 2, 3.0);
        s.add(&flat(3, 2, 5.0));
        let (_, counts) = s.finish();
        assert_eq!(counts.frames, 0);
    }

    #[test]
    fn finish_covered_masks_pixels_seen_in_too_few_frames() {
        let mut s = Stacker::new(4, 1, 3.5);
        let a = flat(4, 1, 100.0);
        let mut b = flat(4, 1, 100.0);
        // The last pixel is only in the first of four frames.
        for c in 0..3 {
            b.planes[c][3] = f32::NAN;
        }
        s.add(&a);
        for _ in 0..3 {
            s.add(&b);
        }
        let (out, _) = s.finish_covered(0.5);
        assert!(out.planes[1][3].is_nan());
        assert!(!out.planes[1][0].is_nan());
    }

    /// A field with a little noise, one pixel of one frame lit far above it in these colors.
    fn streaked(keep: bool, lit_frame: usize, colors: &[usize]) -> Vec<f32> {
        let mut s = Stacker::new(8, 4, 3.5);
        if keep {
            s.keep_streaks();
        }
        for f in 0..40 {
            let mut img = flat(8, 4, 1000.0);
            for p in &mut img.planes {
                p.iter_mut().enumerate().for_each(|(i, v)| *v += ((i * 7 + f * 13) % 11) as f32 - 5.0);
            }
            if f == lit_frame {
                colors.iter().for_each(|&c| img.planes[c][9] = 5000.0);
            }
            s.add(&img);
        }
        s.finish().0.planes[1].clone()
    }

    #[test]
    fn streaks_are_shown_over_the_clean_stack_and_noise_is_not() {
        for lit_frame in [0, 20] {
            assert!((streaked(false, lit_frame, &[0, 1, 2])[9] - 1000.0).abs() < 6.0, "the plain stack takes it out");
            let p = streaked(true, lit_frame, &[0, 1, 2]);
            assert_eq!(p[9], 5000.0, "lit in frame {lit_frame}");
            assert!(p.iter().enumerate().all(|(i, &v)| i == 9 || (v - 1000.0).abs() < 3.0), "{p:?}");
        }
    }

    #[test]
    fn a_sample_far_above_in_one_color_only_is_not_a_streak() {
        // a warm pixel of the sensor lies under one color of the mosaic; a satellite lights more than one
        assert!((streaked(true, 20, &[1])[9] - 1000.0).abs() < 6.0);
        assert_eq!(streaked(true, 20, &[1, 2])[9], 5000.0);
    }
}
