//! The stack's sharpening: Richardson-Lucy deconvolution with a Gaussian kernel, which narrows the stars the way stock's stack does
//! (measured: stock's stars are about 30% narrower than a plain mean of the same frames) without raising the background noise.

use crate::debayer::Rgb;

/// The kernel's width in pixels and the number of iterations, from the host spike against stock's stack.
const SIGMA: f32 = 1.2;
const ITERATIONS: usize = 7;
/// The pedestal under the signal, in background spreads.
const PEDESTAL: f32 = 5.0;

/// Sharpens the picture in place: the luminance (the mean of the three planes) is deconvolved, and every plane's light above its sky
/// is multiplied by what that did to the luminance there, so a star keeps its color at every pixel (sharpening each plane alone made
/// bright cores magenta; adding the same change to every plane took a star's weakest color under the sky in its wings, a colored
/// ring). In the sky's own noise next to a star, where a ratio means nothing, the change is added as before; the sky away from
/// every star is not touched, so its noise stays what the stack made it. A pixel missing (NaN) in any plane stays as it is in all
/// of them.
pub fn sharpen(img: &mut Rgb) {
    sharpen_pausing(img, &|| ());
}

/// As `sharpen`, calling `pause` between its passes.
pub fn sharpen_pausing(img: &mut Rgb, pause: &dyn Fn()) {
    // as many threads as the chip has cores: a faster scope needs no change here
    sharpen_on(img, std::thread::available_parallelism().map_or(1, |n| n.get()), pause);
}

/// `sharpen` on up to `threads` threads; the result does not depend on how many.
fn sharpen_on(img: &mut Rgb, threads: usize, pause: &dyn Fn()) {
    let (w, h) = (img.width, img.height);
    let n = w * h;
    let mut missing = vec![false; n];
    let planes = &img.planes;
    in_bands(&mut missing, w, threads, |first, band| {
        for (i, m) in (first * w..).zip(band.iter_mut()) {
            *m = planes.iter().any(|p| p[i].is_nan());
        }
    });
    let mut luma = vec![0f32; n];
    in_bands(&mut luma, w, threads, |first, band| {
        for (i, l) in (first * w..).zip(band.iter_mut()) {
            *l = if missing[i] { f32::NAN } else { (planes[0][i] + planes[1][i] + planes[2][i]) / 3.0 };
        }
    });
    let Some((sky, spread)) = sky_of(&luma) else { return };
    let mut sharp = luma.clone();
    sharpen_plane(&mut sharp, w, h, (sky, spread), threads, pause);
    // under `RATIO_FROM` spreads above the sky the change is added, over `RATIO_FULL` it is a ratio, and in between a mix of the two
    let (from, full) = (RATIO_FROM * spread, RATIO_FULL * spread);
    // only around light: a pixel takes the change when something within `REACH` of it stands `RATIO_FULL` spreads above the sky. The
    // sky away from every star is left exactly as it was (deconvolving noise only makes more of it: a fifth more, on a real stack)
    let near = near_light(&luma, sky + full, w, h);
    keep_the_wings(&mut sharp, &luma, &near, sky, w, h, threads);
    // each plane's own sky, one thread a plane
    let mut skies = [sky; 3];
    let planes = &img.planes;
    in_bands(&mut skies, 1, threads, |first, band| {
        for (i, own) in (first..).zip(band.iter_mut()) {
            *own = sky_of(&planes[i]).map_or(sky, |(s, _)| s);
        }
    });
    for (plane, own) in img.planes.iter_mut().zip(skies) {
        in_bands(plane, w, threads, |first, band| {
            for (i, v) in (first * w..).zip(band.iter_mut()) {
                if missing[i] || !near[i] {
                    continue;
                }
                let above = luma[i] - sky;
                let added = *v + sharp[i] - luma[i];
                let mix = if full > from { ((above - from) / (full - from)).clamp(0.0, 1.0) } else if above > 0.0 { 1.0 } else { 0.0 };
                if mix > 0.0 {
                    // never under the sky: a ring of deconvolution undershoot is left at the sky's level
                    let scaled = own + (*v - own) * ((sharp[i] - sky) / above).max(0.0);
                    *v = mix * scaled + (1.0 - mix) * added;
                } else {
                    *v = added;
                }
            }
        });
    }
}

/// The least share of its light above the sky a pixel is left with (stock's stack leaves a third to four tenths, 3 to 5 px out).
const WING_SHARE: f32 = 0.4;

/// Stops the deconvolution from emptying a star's wings. A real star has a faint halo wider than the kernel reaches: the ring
/// within reach was emptied (to an eighth of its light, 4 to 5 px out, on a real stack) and the halo beyond it left, a dark ring
/// inside a glow. No pixel is now left with less than `WING_SHARE` of its light above the sky. What that puts back is taken off
/// what the deconvolution added to the cores nearby, so a star's light stays what it was.
fn keep_the_wings(sharp: &mut [f32], luma: &[f32], near: &[bool], sky: f32, w: usize, h: usize, threads: usize) {
    let n = w * h;
    // per pixel: what the floor puts back, and what the deconvolution added
    let (mut back, mut added) = (vec![0f32; n], vec![0f32; n]);
    for i in 0..n {
        if !near[i] || luma[i].is_nan() {
            continue;
        }
        let above = luma[i] - sky;
        if sharp[i] < luma[i] {
            let floor = sky + WING_SHARE * above;
            if above > 0.0 && sharp[i] < floor {
                back[i] = floor - sharp[i];
                sharp[i] = floor;
            }
        } else {
            added[i] = sharp[i] - luma[i];
        }
    }
    // each pixel put back is charged to the cores within `REACH` of it, each in proportion to what it was given: a bright star's
    // ring is paid for by the bright star, not by a faint one that only has the ring near it
    let total = box_sums(&added, w, h, threads);
    for (b, t) in back.iter_mut().zip(&total) {
        *b = if *t > 0.0 { *b / t } else { 0.0 };
    }
    let share = box_sums(&back, w, h, threads);
    for i in 0..n {
        if added[i] > 0.0 {
            sharp[i] = luma[i] + added[i] * (1.0 - share[i]).max(0.0);
        }
    }
}

/// The sum of `v` over the square of `REACH` each side of every pixel (cut off at the picture's edges).
fn box_sums(v: &[f32], w: usize, h: usize, threads: usize) -> Vec<f32> {
    // along each row by running sums (f64, so a long row of large values loses nothing), then the rows added up a whole row at
    // a time: a walk down the columns misses the cache at every step
    let mut rows = vec![0f32; w * h];
    in_bands(&mut rows, w, threads, |first, band| {
        let mut run = vec![0f64; w + 1];
        for (y, out) in (first..).zip(band.chunks_mut(w)) {
            for x in 0..w {
                run[x + 1] = run[x] + f64::from(v[y * w + x]);
            }
            for (x, o) in out.iter_mut().enumerate() {
                *o = (run[(x + REACH + 1).min(w)] - run[x.saturating_sub(REACH)]) as f32;
            }
        }
    });
    let mut sums = vec![0f32; w * h];
    in_bands(&mut sums, w, threads, |first, band| {
        let mut total = vec![0f64; w];
        for (y, out) in (first..).zip(band.chunks_mut(w)) {
            total.fill(0.0);
            for row in rows[y.saturating_sub(REACH) * w..(y + REACH + 1).min(h) * w].chunks(w) {
                for (t, r) in total.iter_mut().zip(row) {
                    *t += f64::from(*r);
                }
            }
            for (o, t) in out.iter_mut().zip(&total) {
                *o = *t as f32;
            }
        }
    });
    sums
}

/// How far from a lit pixel the sharpening still applies, pixels: twice the kernel's reach, which is as far as it moves light.
const REACH: usize = 2 * RADIUS;

/// Which pixels have one above `level` within `REACH` of them along both axes (a square around it; missing pixels are not above).
fn near_light(luma: &[f32], level: f32, w: usize, h: usize) -> Vec<bool> {
    let lit: Vec<bool> = luma.iter().map(|v| *v > level).collect();
    // along the rows, then down the columns
    let mut rows = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            if lit[y * w + x] {
                rows[y * w + x.saturating_sub(REACH)..y * w + (x + REACH + 1).min(w)].fill(true);
            }
        }
    }
    let mut out = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            if rows[y * w + x] {
                for yy in y.saturating_sub(REACH)..(y + REACH + 1).min(h) {
                    out[yy * w + x] = true;
                }
            }
        }
    }
    out
}

/// How far above the sky, in spreads of the sky, the change starts to be applied as a ratio, and from where it is one fully.
const RATIO_FROM: f32 = 2.0;
const RATIO_FULL: f32 = 6.0;

/// A plane's sky and its spread: the median and the median absolute deviation (as a sigma) of its pixels; `None` when it has none.
pub(crate) fn sky_of(plane: &[f32]) -> Option<(f32, f32)> {
    let mut valid: Vec<f32> = plane.iter().copied().filter(|v| !v.is_nan()).collect();
    if valid.is_empty() {
        return None;
    }
    let mid = valid.len() / 2;
    let sky = *valid.select_nth_unstable_by(mid, f32::total_cmp).1;
    valid.iter_mut().for_each(|v| *v = (*v - sky).abs());
    Some((sky, 1.4826 * *valid.select_nth_unstable_by(mid, f32::total_cmp).1))
}

fn sharpen_plane(plane: &mut [f32], w: usize, h: usize, (bg, spread): (f32, f32), threads: usize, pause: &dyn Fn()) {
    // `bg` and `spread` are the background and its spread (`sky_of`). The work is on the signal above the background plus a pedestal of
    // PEDESTAL spreads: the ratios stay finite, and the background noise below the median is kept instead of clipped (a clip
    // flattens the background and loses faint signal).
    let ped = PEDESTAL * spread + 1.0;
    // a missing pixel counts as background
    let mut x = vec![0f32; w * h];
    in_bands(&mut x, w, threads, |first, band| {
        for (o, v) in band.iter_mut().zip(&plane[first * w..]) {
            *o = if v.is_nan() { ped } else { (v - bg + ped).max(1e-3) };
        }
    });
    let kernel = kernel();
    let mut est = x.clone();
    // made once: a new picture-sized buffer each pass is thousands of page faults
    let (mut blurred, mut correction, mut tmp) = (vec![0f32; w * h], vec![0f32; w * h], vec![0f32; scratch_stride(w) * h]);
    for _ in 0..ITERATIONS {
        pause();
        blur(&est, &mut blurred, &mut tmp, w, h, &kernel, threads);
        in_bands(&mut blurred, w, threads, |first, band| {
            for (b, xv) in band.iter_mut().zip(&x[first * w..]) {
                *b = xv / b.max(1e-3);
            }
        });
        blur(&blurred, &mut correction, &mut tmp, w, h, &kernel, threads);
        in_bands(&mut est, w, threads, |first, band| {
            for (e, c) in band.iter_mut().zip(&correction[first * w..]) {
                *e *= c;
            }
        });
    }
    in_bands(plane, w, threads, |first, band| {
        for (v, e) in band.iter_mut().zip(&est[first * w..]) {
            if !v.is_nan() {
                *v = e - ped + bg;
            }
        }
    });
}

/// The kernel's reach in pixels each side: three `SIGMA`, rounded up.
const RADIUS: usize = 4;

/// The normalized Gaussian, one side and the center: `k[0]` is the center, `k[i]` the weight `i` pixels away.
fn kernel() -> [f32; RADIUS + 1] {
    let mut k: [f32; RADIUS + 1] = std::array::from_fn(|i| (-((i * i) as f32) / (2.0 * SIGMA * SIGMA)).exp());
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

/// The row length of the blur's scratch picture. The column pass reads nine rows at once, and rows about a multiple of 4 KB apart
/// fall in the same cache set (on the unit a 2048 wide picture ran 2.5 times slower), so such a width is padded.
fn scratch_stride(w: usize) -> usize {
    if (w + 16) % 1024 < 32 {
        w + 48
    } else {
        w
    }
}

/// `out` = `src` blurred by the separable kernel, edges reflected, on up to `threads` threads; the result does not depend on how many.
/// `tmp` holds `h` rows of `scratch_stride(w)`.
fn blur(src: &[f32], out: &mut [f32], tmp: &mut [f32], w: usize, h: usize, k: &[f32; RADIUS + 1], threads: usize) {
    let (r, stride) = (RADIUS, scratch_stride(w));
    // across each row, on a copy padded with its reflected ends so the loop has no edge checks
    in_bands(tmp, stride, threads, |first, band| {
        let mut line = vec![0f32; w + 2 * r];
        for (y, out_row) in (first..).zip(band.chunks_mut(stride)) {
            let row = &src[y * w..(y + 1) * w];
            for (i, v) in line.iter_mut().enumerate() {
                *v = row[reflect(i as isize - r as isize, w)];
            }
            for (x, o) in out_row[..w].iter_mut().enumerate() {
                let mut a = k[0] * line[x + r];
                for (i, kv) in k.iter().enumerate().skip(1) {
                    a += kv * (line[x + r - i] + line[x + r + i]);
                }
                *o = a;
            }
        }
    });
    // down the columns, the nine rows read together and each output row written once
    let tmp = &*tmp;
    in_bands(out, w, threads, |first, band| {
        for (y, o) in (first..).zip(band.chunks_mut(w)) {
            let rows: [&[f32]; 2 * RADIUS + 1] = std::array::from_fn(|j| &tmp[reflect(y as isize + j as isize - r as isize, h) * stride..][..w]);
            // written out, each row cut to the output's length: the loop over the taps and the checks cost a fifth of the sharpening
            let n = o.len();
            let [m4, m3, m2, m1, c, p1, p2, p3, p4] = rows.map(|row| &row[..n]);
            for (x, o) in o.iter_mut().enumerate() {
                *o = k[0] * c[x] + k[1] * (m1[x] + p1[x]) + k[2] * (m2[x] + p2[x]) + k[3] * (m3[x] + p3[x]) + k[4] * (m4[x] + p4[x]);
            }
        }
    });
}

/// Runs `work(first row, rows)` on bands of the rows (of `w`) of `plane`, one thread a band.
fn in_bands<T: Send>(plane: &mut [T], w: usize, threads: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let rows = (plane.len() / w).div_ceil(threads.max(1)).max(1);
    let work = &work;
    std::thread::scope(|scope| {
        for (i, band) in plane.chunks_mut(rows * w).enumerate() {
            scope.spawn(move || work(i * rows, band));
        }
    });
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

    /// The star's rms radius about the image center (second moment of the flux above a background of 100).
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
    fn the_blur_gives_the_same_bits_on_any_number_of_threads() {
        let k = kernel();
        // odd sizes: bands of unequal height, a picture with fewer rows than threads, and one with fewer than the kernel
        for (w, h) in [(37, 29), (16, 3), (5, 1)] {
            let src: Vec<f32> = (0..w * h).map(|i| ((i * 7919) % 101) as f32 * 0.37 + 100.0).collect();
            let run = |threads| {
                let (mut out, mut tmp) = (vec![0f32; w * h], vec![0f32; w * h]);
                blur(&src, &mut out, &mut tmp, w, h, &k, threads);
                out.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
            };
            let one = run(1);
            for threads in [2, 3, 4, 8, 64] {
                assert_eq!(run(threads), one, "{w}x{h} on {threads}");
            }
        }
    }

    /// The blur written the plain way, one pass a kernel tap: what `blur` must match to the bit.
    fn plain_blur(src: &[f32], w: usize, h: usize, k: &[f32]) -> Vec<f32> {
        let (mut tmp, mut out) = (vec![0f32; w * h], vec![0f32; w * h]);
        for y in 0..h {
            for x in 0..w {
                let at = |d: isize| src[y * w + reflect(x as isize + d, w)];
                let mut a = k[0] * at(0);
                for (i, kv) in k.iter().enumerate().skip(1) {
                    a += kv * (at(-(i as isize)) + at(i as isize));
                }
                tmp[y * w + x] = a;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let at = |d: isize| tmp[reflect(y as isize + d, h) * w + x];
                let mut a = k[0] * at(0);
                for (i, kv) in k.iter().enumerate().skip(1) {
                    a += kv * (at(-(i as isize)) + at(i as isize));
                }
                out[y * w + x] = a;
            }
        }
        out
    }

    #[test]
    fn the_blur_matches_the_plain_one_at_widths_that_pad_the_scratch_rows() {
        let k = kernel();
        for (w, h) in [(37, 29), (1023, 11), (1024, 11), (2048, 9), (5, 1)] {
            let src: Vec<f32> = (0..w * h).map(|i| ((i * 7919) % 101) as f32 * 0.37 + 100.0).collect();
            let (mut out, mut tmp) = (vec![0f32; w * h], vec![0f32; scratch_stride(w) * h]);
            blur(&src, &mut out, &mut tmp, w, h, &k, 4);
            assert!(out.iter().zip(plain_blur(&src, w, h, &k)).all(|(a, b)| a.to_bits() == b.to_bits()), "{w}x{h}");
        }
        assert_eq!((scratch_stride(1920), scratch_stride(1080)), (1920, 1080), "the widths in use are not padded");
        assert!(scratch_stride(2048) % 1024 >= 16, "rows a multiple of 4 KB apart share a cache set");
    }

    #[test]
    fn the_box_sums_match_the_plain_ones_on_any_number_of_threads() {
        let (w, h): (usize, usize) = (23, 31);
        let v: Vec<f32> = (0..w * h).map(|i| ((i * 37) % 101) as f32 * 0.25).collect();
        let plain: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let rows = y.saturating_sub(REACH)..(y + REACH + 1).min(h);
                rows.flat_map(|yy| (x.saturating_sub(REACH)..(x + REACH + 1).min(w)).map(move |xx| (xx, yy))).map(|(xx, yy)| v[yy * w + xx]).sum()
            })
            .collect();
        for threads in [1, 2, 4, 7, 64] {
            assert_eq!(box_sums(&v, w, h, threads), plain, "on {threads}");
        }
    }

    #[test]
    fn the_picture_is_the_same_on_any_number_of_threads() {
        let (w, h) = (67, 41);
        let mut img = plane(w, h, |x, y| 700.0 + ((x * 31 + y * 17) % 23) as f32 + if x % 13 == 6 && y % 11 == 5 { 4000.0 } else { 0.0 });
        img.planes[0][5] = f32::NAN;
        let run = |threads| {
            let mut i = img.clone();
            sharpen_on(&mut i, threads, &|| ());
            i.planes.iter().flatten().map(|v| v.to_bits()).collect::<Vec<_>>()
        };
        let one = run(1);
        for threads in [2, 4, 7, 64] {
            assert_eq!(run(threads), one, "on {threads}");
        }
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

    /// A star whose three planes differ in strength and width, on a sky of 100.
    fn colored_star(amps: [f32; 3], sigmas: [f32; 3]) -> Rgb {
        let (cx, cy) = (20.0f32, 20.0f32);
        let blob = |sigma: f32, amp: f32| move |x: usize, y: usize| 100.0 + amp * (-((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)) / (2.0 * sigma * sigma)).exp();
        let p = |k: usize| plane(41, 41, blob(sigmas[k], amps[k])).planes[0].clone();
        Rgb { width: 41, height: 41, planes: [p(0), p(1), p(2)] }
    }

    #[test]
    fn a_star_keeps_its_color_at_every_pixel_above_the_sky() {
        // a reddish star, wider in red: sharpening moves its light inward, and each pixel's color must stay what it was
        let mut img = colored_star([6000.0, 4000.0, 3000.0], [2.2, 1.6, 1.8]);
        let before = img.clone();
        sharpen(&mut img);
        let mut checked = 0;
        for i in 0..41 * 41 {
            let was: Vec<f32> = before.planes.iter().map(|p| p[i] - 100.0).collect();
            let is: Vec<f32> = img.planes.iter().map(|p| p[i] - 100.0).collect();
            if was[1] > 50.0 && is[1] > 5.0 {
                checked += 1;
                for c in [0, 2] {
                    assert!((is[c] / is[1] - was[c] / was[1]).abs() < 0.01 * was[c] / was[1], "pixel {i} plane {c}: {} then {}", was[c] / was[1], is[c] / is[1]);
                }
            }
        }
        assert!(checked > 20, "{checked}");
    }

    /// Seen on real stacks (2026-12-24): the same change added to every plane took more out of a star's wings than its weakest
    /// plane had there, and that plane went under the sky: a colored ring around every star (red over green -0.34 in the wings).
    #[test]
    fn no_plane_goes_under_the_sky_around_a_star() {
        let mut img = colored_star([1000.0, 4000.0, 3000.0], [1.6, 1.6, 1.6]);
        sharpen(&mut img);
        for (c, p) in img.planes.iter().enumerate() {
            let low = p.iter().cloned().fold(f32::MAX, f32::min);
            assert!(low > 99.0, "plane {c} dips to {low}");
        }
        // and the star's light is still there in each plane
        let sum = |p: &[f32]| p.iter().map(|v| v - 100.0).sum::<f32>();
        let was = colored_star([1000.0, 4000.0, 3000.0], [1.6, 1.6, 1.6]);
        for c in 0..3 {
            assert!((sum(&img.planes[c]) - sum(&was.planes[c])).abs() < 0.02 * sum(&was.planes[c]), "plane {c}");
        }
    }

    /// Stock's stack has stars as narrow as our sharpened ones over a sky as quiet as our unsharpened one (2026-12-24, 580 frames:
    /// sharpening everywhere raised the sky's noise by a fifth and lost a sixth of the faint stars found). The sky, away from any
    /// star, is not touched at all; a star in the same picture is still narrowed, and keeps its light.
    #[test]
    fn the_sky_away_from_a_star_is_left_exactly_as_it_was() {
        let mut seed = 99u64;
        let mut noise = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as f32 / (1u64 << 31) as f32 - 0.5) * 12.0
        };
        let (w, h) = (96usize, 96usize);
        let mut img = plane(w, h, |x, y| 700.0 + noise() + 4000.0 * (-(((x as f32 - 30.0).powi(2) + (y as f32 - 30.0).powi(2)) / (2.0 * 1.6 * 1.6))).exp());
        let before = img.clone();
        sharpen(&mut img);
        // far from the star (more than 20 px): bit for bit what it was
        let mut far = 0;
        for y in 0..h {
            for x in 0..w {
                if (x as f32 - 30.0).hypot(y as f32 - 30.0) > 20.0 {
                    far += 1;
                    assert_eq!(img.planes[1][y * w + x].to_bits(), before.planes[1][y * w + x].to_bits(), "at {x},{y}");
                }
            }
        }
        assert!(far > 5000);
        // the star is narrower (its peak is higher) and has the light it had, inside 12 px
        assert!(img.planes[1][30 * w + 30] > before.planes[1][30 * w + 30] * 1.3);
        let light = |i: &Rgb| {
            let mut sum = 0.0;
            for y in 18..43 {
                for x in 18..43 {
                    sum += i.planes[1][y * w + x] - 700.0;
                }
            }
            sum
        };
        assert!((light(&img) - light(&before)).abs() < 0.02 * light(&before), "{} then {}", light(&before), light(&img));
    }

    /// Seen on real stacks (2026-12-24): a real star has a faint halo wider than the kernel reaches. The deconvolution emptied the
    /// ring it could reach (to an eighth of what was there, 4 to 5 px out) and left the halo beyond it, so every brighter star had
    /// a dark ring inside a faint glow. A star's light must not rise again on the way out, as it does not in stock's stack.
    #[test]
    fn a_star_with_a_halo_has_no_dark_ring_inside_it() {
        let (cx, cy) = (30.0f32, 30.0f32);
        let mut img = plane(61, 61, |x, y| {
            let r2 = (x as f32 - cx).powi(2) + (y as f32 - cy).powi(2);
            100.0 + 4000.0 * (-r2 / (2.0 * 1.5 * 1.5)).exp() + 60.0 * (-r2 / (2.0 * 4.5 * 4.5)).exp()
        });
        let before = img.clone();
        sharpen(&mut img);
        let row = |i: &Rgb| -> Vec<f32> { (30..48).map(|x| i.planes[1][30 * 61 + x] - 100.0).collect() };
        let (was, is) = (row(&before), row(&img));
        assert!(is[0] > was[0] * 1.3, "still sharpened: {} then {}", was[0], is[0]);
        // on the way out the light never rises by more than a tenth again (the ring was a rise of four tenths, from 15 to 21)
        for k in 1..is.len() {
            assert!(is[k] <= is[k - 1] * 1.1 + 0.05, "{k} px out the light rises again: {:?}", is);
        }
        // and no pixel has less than the share of its light it is promised
        for k in 0..is.len() {
            assert!(is[k] >= was[k] * 0.39, "{k} px out: {} of {}", is[k], was[k]);
        }
        // the star's light is still all there
        let sum = |i: &Rgb| i.planes[1].iter().map(|v| v - 100.0).sum::<f32>();
        assert!((sum(&img) - sum(&before)).abs() < 0.01 * sum(&before), "{} then {}", sum(&before), sum(&img));
    }

    /// A faint star 12 px from a bright one has the bright star's floored ring in its box but not the bright core: that ring's
    /// put-back light must not be charged to the faint star.
    #[test]
    fn a_faint_star_beside_a_bright_one_is_still_sharpened() {
        let blob = |x: usize, y: usize, cx: f32, amp: f32| amp * (-((x as f32 - cx).powi(2) + (y as f32 - 30.0).powi(2)) / (2.0 * 1.6 * 1.6)).exp();
        let mut img = plane(61, 61, |x, y| 100.0 + blob(x, y, 22.0, 20000.0) + blob(x, y, 34.0, 500.0));
        sharpen(&mut img);
        let peak = img.planes[1][30 * 61 + 34] - 100.0;
        assert!(peak > 500.0 * 1.2, "the faint star's peak was 500 and is {peak}");
        let sum = img.planes[1].iter().map(|v| v - 100.0).sum::<f32>();
        let was = plane(61, 61, |x, y| blob(x, y, 22.0, 20000.0) + blob(x, y, 34.0, 500.0)).planes[1].iter().sum::<f32>();
        assert!((sum - was).abs() < 0.01 * was, "{was} then {sum}");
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
