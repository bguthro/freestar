//! The running stacker: a per-pixel Welford mean with sigma-clipped rejection once a pixel has three samples.
//!
//! Resident state is a mean, a sum of squared deviations and a count per pixel and channel (about 62 MB for a
//! 1080 x 1920 frame), plus the frame being added. Missing (NaN) pixels are not counted.

use crate::debayer::Rgb;

/// What a stack run did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub frames: u32,
    /// Pixel samples (over all channels) dropped as outliers.
    pub rejected: u64,
}

/// A deviation of at least this many ADU is needed to reject, whatever the measured spread (a flat region has none).
const SIGMA_FLOOR: f32 = 2.0;

pub struct Stacker {
    width: usize,
    height: usize,
    kappa: f32,
    mean: [Vec<f32>; 3],
    m2: [Vec<f32>; 3],
    n: [Vec<u16>; 3],
    counts: Counts,
}

impl Stacker {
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
            counts: Counts::default(),
        }
    }

    /// Adds a frame already on the reference grid. A frame of another size is ignored (the caller refuses it first).
    pub fn add(&mut self, frame: &Rgb) {
        if frame.width != self.width || frame.height != self.height {
            return;
        }
        self.counts.frames += 1;
        for c in 0..3 {
            for (i, &v) in frame.planes[c].iter().enumerate() {
                if v.is_nan() {
                    continue;
                }
                let n = self.n[c][i];
                if n >= 3 {
                    let sd = (self.m2[c][i] / (n - 1) as f32).sqrt().max(SIGMA_FLOOR);
                    if (v - self.mean[c][i]).abs() > self.kappa * sd {
                        self.counts.rejected += 1;
                        continue;
                    }
                }
                let n1 = n + 1;
                let d = v - self.mean[c][i];
                self.mean[c][i] += d / n1 as f32;
                self.m2[c][i] += d * (v - self.mean[c][i]);
                self.n[c][i] = n1;
            }
        }
    }

    /// The stacked frame (a pixel with no sample is NaN) and what was done.
    pub fn finish(self) -> (Rgb, Counts) {
        let mut planes = self.mean;
        for (plane, n) in planes.iter_mut().zip(&self.n) {
            for (v, &k) in plane.iter_mut().zip(n) {
                if k == 0 {
                    *v = f32::NAN;
                }
            }
        }
        (Rgb { width: self.width, height: self.height, planes }, self.counts)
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
        assert!((out.planes[1][5] - 1001.0).abs() < 1.0, "the neighbour is untouched");
        assert_eq!(counts.rejected, 1);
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

    #[test]
    fn a_frame_of_another_size_is_not_added() {
        let mut s = Stacker::new(2, 2, 3.0);
        s.add(&flat(3, 2, 5.0));
        let (_, counts) = s.finish();
        assert_eq!(counts.frames, 0);
    }
}
