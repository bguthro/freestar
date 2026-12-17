//! The stack's sharpening: Richardson-Lucy deconvolution with a Gaussian kernel, which narrows the stars the way stock's stack does
//! (measured: stock's stars are about 30% narrower than a plain mean of the same frames) without raising the background noise.

use crate::debayer::Rgb;

/// The kernel's width in pixels and the number of iterations, from the host spike against stock's stack.
const SIGMA: f32 = 1.2;
const ITERATIONS: usize = 7;
/// The pedestal under the signal, in background spreads.
const PEDESTAL: f32 = 5.0;

/// Sharpens the picture in place: the luminance (the mean of the three planes) is deconvolved, and what that changes is added to every
/// plane, so a star keeps its colour (sharpening each plane alone made bright cores magenta). A pixel missing (NaN) in any plane
/// stays as it is in all of them.
pub fn sharpen(img: &mut Rgb) {
    let (w, h) = (img.width, img.height);
    let n = w * h;
    let missing: Vec<bool> = (0..n).map(|i| img.planes.iter().any(|p| p[i].is_nan())).collect();
    let luma: Vec<f32> = (0..n).map(|i| if missing[i] { f32::NAN } else { (img.planes[0][i] + img.planes[1][i] + img.planes[2][i]) / 3.0 }).collect();
    let mut sharp = luma.clone();
    sharpen_plane(&mut sharp, w, h);
    for plane in img.planes.iter_mut() {
        for i in 0..n {
            if !missing[i] {
                plane[i] += sharp[i] - luma[i];
            }
        }
    }
}

fn sharpen_plane(plane: &mut [f32], w: usize, h: usize) {
    let mut valid: Vec<f32> = plane.iter().copied().filter(|v| !v.is_nan()).collect();
    if valid.is_empty() {
        return;
    }
    let mid = valid.len() / 2;
    let bg = *valid.select_nth_unstable_by(mid, f32::total_cmp).1;
    // The background's spread (median absolute deviation). The work is on the signal above the background plus a pedestal of
    // PEDESTAL spreads: the ratios stay finite, and the background noise below the median is kept instead of clipped (a clip
    // flattens the background and loses faint signal).
    let mut dev: Vec<f32> = valid.iter().map(|v| (v - bg).abs()).collect();
    let spread = 1.4826 * *dev.select_nth_unstable_by(mid, f32::total_cmp).1;
    let ped = PEDESTAL * spread + 1.0;
    // a missing pixel counts as background
    let x: Vec<f32> = plane.iter().map(|v| if v.is_nan() { ped } else { (v - bg + ped).max(1e-3) }).collect();
    let kernel = kernel();
    let mut est = x.clone();
    let (mut blurred, mut tmp) = (vec![0f32; w * h], vec![0f32; w * h]);
    for _ in 0..ITERATIONS {
        blur(&est, &mut blurred, &mut tmp, w, h, &kernel);
        for (b, xv) in blurred.iter_mut().zip(&x) {
            *b = xv / b.max(1e-3);
        }
        let ratio = std::mem::take(&mut blurred);
        blurred = vec![0f32; w * h];
        blur(&ratio, &mut blurred, &mut tmp, w, h, &kernel);
        for (e, c) in est.iter_mut().zip(&blurred) {
            *e *= c;
        }
    }
    for (v, e) in plane.iter_mut().zip(&est) {
        if !v.is_nan() {
            *v = e - ped + bg;
        }
    }
}

/// The normalised Gaussian, one side and the centre: `k[0]` is the centre, `k[i]` the weight `i` pixels away.
fn kernel() -> Vec<f32> {
    let radius = (3.0 * SIGMA).ceil() as usize;
    let mut k: Vec<f32> = (0..=radius).map(|i| (-((i * i) as f32) / (2.0 * SIGMA * SIGMA)).exp()).collect();
    let sum = k[0] + 2.0 * k[1..].iter().sum::<f32>();
    k.iter_mut().for_each(|v| *v /= sum);
    k
}

/// Where index `i` lands when the edges of a line of `n` are reflected.
fn reflect(i: isize, n: usize) -> usize {
    let n = n as isize;
    if n == 1 {
        return 0;
    }
    let mut j = i;
    while j < 0 || j >= n {
        j = if j < 0 { -j } else { 2 * (n - 1) - j };
    }
    j as usize
}

/// `out` = `src` blurred by the separable kernel, edges reflected.
fn blur(src: &[f32], out: &mut [f32], tmp: &mut [f32], w: usize, h: usize, k: &[f32]) {
    let r = k.len() - 1;
    // across each row, on a copy padded with its reflected ends so the loop has no edge checks
    let mut line = vec![0f32; w + 2 * r];
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        for (i, v) in line.iter_mut().enumerate() {
            *v = row[reflect(i as isize - r as isize, w)];
        }
        for (x, o) in tmp[y * w..(y + 1) * w].iter_mut().enumerate() {
            let mut a = k[0] * line[x + r];
            for (i, kv) in k.iter().enumerate().skip(1) {
                a += kv * (line[x + r - i] + line[x + r + i]);
            }
            *o = a;
        }
    }
    // down the columns, a row at a time so each pass reads whole rows
    for y in 0..h {
        let o = &mut out[y * w..(y + 1) * w];
        for (o, t) in o.iter_mut().zip(&tmp[y * w..(y + 1) * w]) {
            *o = k[0] * t;
        }
        for (i, kv) in k.iter().enumerate().skip(1) {
            let up = &tmp[reflect(y as isize - i as isize, h) * w..][..w];
            let down = &tmp[reflect(y as isize + i as isize, h) * w..][..w];
            for ((o, a), b) in o.iter_mut().zip(up).zip(down) {
                *o += kv * (a + b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plane(w: usize, h: usize, mut f: impl FnMut(usize, usize) -> f32) -> Rgb {
        let p: Vec<f32> = (0..w * h).map(|i| f(i % w, i / w)).collect();
        Rgb { width: w, height: h, planes: [p.clone(), p.clone(), p] }
    }

    fn star(w: usize, h: usize, sigma: f32) -> Rgb {
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        plane(w, h, |x, y| 100.0 + 5000.0 * (-((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)) / (2.0 * sigma * sigma)).exp())
    }

    /// The star's rms radius about the image centre (second moment of the flux above a background of 100).
    fn width_of(img: &Rgb) -> f32 {
        let (w, h) = (img.width, img.height);
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let (mut m2, mut total) = (0.0, 0.0);
        for i in 0..w * h {
            let v = (img.planes[1][i] - 100.0).max(0.0);
            m2 += v * (((i % w) as f32 - cx).powi(2) + ((i / w) as f32 - cy).powi(2));
            total += v;
        }
        (m2 / total).sqrt()
    }

    #[test]
    fn a_star_gets_narrower() {
        let mut img = star(41, 41, 1.6);
        let before = width_of(&img);
        sharpen(&mut img);
        assert!(width_of(&img) < before * 0.8, "{} then {}", before, width_of(&img));
    }

    #[test]
    fn the_flux_of_a_star_is_kept() {
        let mut img = star(41, 41, 1.6);
        let sum = |i: &Rgb| i.planes[1].iter().map(|v| v - 100.0).sum::<f32>();
        let before = sum(&img);
        sharpen(&mut img);
        assert!((sum(&img) - before).abs() < before * 0.01, "{} then {}", before, sum(&img));
    }

    #[test]
    fn the_noise_of_the_background_is_kept_not_flattened() {
        // a noisy flat field with no star: the spread must stay about what it was (a clipped step would flatten it)
        let mut seed = 12345u64;
        let mut img = plane(64, 64, |_, _| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            700.0 + ((seed >> 33) as f32 / (1u64 << 31) as f32 - 0.5) * 12.0
        });
        let sd = |p: &[f32]| {
            let m = p.iter().sum::<f32>() / p.len() as f32;
            (p.iter().map(|v| (v - m).powi(2)).sum::<f32>() / p.len() as f32).sqrt()
        };
        let before = sd(&img.planes[0]);
        sharpen(&mut img);
        let after = sd(&img.planes[0]);
        assert!(after > before * 0.9 && after < before * 2.0, "{before} then {after}");
    }

    #[test]
    fn every_plane_gets_the_same_change_so_a_star_keeps_its_colour() {
        // the planes differ (a reddish star, wider in red): what sharpening adds must be the same in all three
        let (cx, cy) = (20.0f32, 20.0f32);
        let blob = |sigma: f32, amp: f32| move |x: usize, y: usize| 100.0 + amp * (-((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)) / (2.0 * sigma * sigma)).exp();
        let (r, g, b) = (plane(41, 41, blob(2.2, 6000.0)), plane(41, 41, blob(1.6, 4000.0)), plane(41, 41, blob(1.8, 3000.0)));
        let mut img = Rgb { width: 41, height: 41, planes: [r.planes[0].clone(), g.planes[0].clone(), b.planes[0].clone()] };
        let before = img.clone();
        sharpen(&mut img);
        for i in 0..41 * 41 {
            let (dr, dg, db) = (img.planes[0][i] - before.planes[0][i], img.planes[1][i] - before.planes[1][i], img.planes[2][i] - before.planes[2][i]);
            assert!((dr - dg).abs() < 0.01 && (dr - db).abs() < 0.01, "pixel {i}: {dr} {dg} {db}");
        }
    }

    #[test]
    fn a_flat_plane_stays_flat() {
        let mut img = plane(20, 16, |_, _| 700.0);
        sharpen(&mut img);
        assert!(img.planes[0].iter().all(|v| (v - 700.0).abs() < 1e-3));
    }

    #[test]
    fn missing_pixels_stay_missing_and_do_not_spread() {
        let mut img = star(41, 41, 1.6);
        for i in 0..41 {
            img.planes[1][i] = f32::NAN;
        }
        sharpen(&mut img);
        assert!(img.planes[1][..41].iter().all(|v| v.is_nan()));
        assert!(img.planes[1][41..].iter().all(|v| v.is_finite()));
    }

    #[test]
    fn a_tiny_image_does_not_panic_and_a_plane_of_nothing_is_left_alone() {
        let mut img = plane(3, 2, |x, y| (x + y) as f32);
        sharpen(&mut img);
        let mut none = plane(5, 5, |_, _| f32::NAN);
        sharpen(&mut none);
        assert!(none.planes[0].iter().all(|v| v.is_nan()));
    }
}
