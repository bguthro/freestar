//! Background gradient subtraction and cropping of the stacked frame.
//!
//! Stock's stacks have a flat background; a stack of a sky with a gradient (light pollution, moonlight, the lens) does
//! not. The gradient is estimated per channel as a smooth surface fitted to the block medians, which stars barely move, and
//! subtracted; the channel's overall median is kept, so the color balance stays what `balance_background` set. Blocks that sit
//! above the surface (a cluster, a nebula) are left out of the fit, so the object's own glow stays in the picture.

use crate::debayer::Rgb;

/// Side of a block, pixels.
pub const BLOCK: usize = 64;
/// A block with less than this fraction of valid pixels is not used.
const MIN_VALID: f32 = 0.25;

fn median(v: &mut [f32]) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    let mid = v.len() / 2;
    Some(*v.select_nth_unstable_by(mid, |a, b| a.total_cmp(b)).1)
}

/// The block medians of one plane: `(grid width, grid height, values)`; a block with too few valid pixels is NaN.
fn block_medians(p: &[f32], w: usize, h: usize) -> (usize, usize, Vec<f32>) {
    let (gw, gh) = (w.div_ceil(BLOCK), h.div_ceil(BLOCK));
    let mut out = vec![f32::NAN; gw * gh];
    let mut buf = Vec::with_capacity(BLOCK * BLOCK);
    for by in 0..gh {
        for bx in 0..gw {
            buf.clear();
            let (x1, y1) = (((bx + 1) * BLOCK).min(w), ((by + 1) * BLOCK).min(h));
            for y in by * BLOCK..y1 {
                buf.extend(p[y * w + bx * BLOCK..y * w + x1].iter().copied().filter(|v| !v.is_nan()));
            }
            let area = (x1 - bx * BLOCK) * (y1 - by * BLOCK);
            if buf.len() as f32 >= MIN_VALID * area as f32 {
                out[by * gw + bx] = median(&mut buf).unwrap_or(f32::NAN);
            }
        }
    }
    (gw, gh, out)
}

/// How many noise widths above the surface a block may sit and still count as sky, and how often the fit is repeated without the rest.
const SKY_SIGMAS: f64 = 2.0;
const FIT_ROUNDS: usize = 8;

/// The terms of the surface at `(u, v)`, each from -1 to 1 across the picture: a constant, the two slopes and the three curvatures.
fn terms(u: f64, v: f64) -> [f64; 6] {
    [1.0, u, v, u * u, u * v, v * v]
}

/// Solves `a x = b` (`n` by `n`, by elimination with pivoting); `None` when the system has no single answer.
fn solve(mut a: [[f64; 6]; 6], mut b: [f64; 6], n: usize) -> Option<[f64; 6]> {
    for col in 0..n {
        let pivot = (col..n).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col].abs() < 1e-9 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        let (top, pivot_b) = (a[col], b[col]);
        for row in col + 1..n {
            let f = a[row][col] / top[col];
            a[row].iter_mut().zip(&top).skip(col).take(n - col).for_each(|(v, t)| *v -= f * t);
            b[row] -= f * pivot_b;
        }
    }
    let mut x = [0.0; 6];
    for row in (0..n).rev() {
        let rest: f64 = (row + 1..n).map(|k| a[row][k] * x[k]).sum();
        x[row] = (b[row] - rest) / a[row][row];
    }
    Some(x)
}

/// The sky of one plane as a smooth surface over the picture, fitted to the block medians: a quadratic (a plane when there are few
/// blocks). A block that sits above the surface by more than `SKY_SIGMAS` noise widths is not sky (a cluster, a nebula) and is left
/// out of the next fit; only upward, since light is what gets added. The sky's own gradient (light pollution, moonlight, the lens)
/// is this smooth; an object's glow is not, so it is kept. (Until 2026-12-24 the model was the block medians themselves, joined
/// bilinearly, which followed a nebula a few hundred pixels wide and subtracted it: `docs/validation/stack-color.md`.)
fn fit_sky(points: &[(f64, f64, f64)]) -> Option<[f64; 6]> {
    let mut n = if points.len() >= 12 {
        6
    } else if points.len() >= 4 {
        3
    } else {
        return None;
    };
    let mut keep = vec![true; points.len()];
    let mut coef = None;
    for _ in 0..FIT_ROUNDS {
        let (mut a, mut b) = ([[0.0; 6]; 6], [0.0; 6]);
        for (&(u, v, z), _) in points.iter().zip(&keep).filter(|(_, k)| **k) {
            let t = terms(u, v);
            for i in 0..n {
                b[i] += t[i] * z;
                for j in 0..n {
                    a[i][j] += t[i] * t[j];
                }
            }
        }
        let Some(c) = solve(a, b, n) else {
            // blocks that cannot carry a quadratic (only two rows of them) may still carry a plane; a later round that cannot be
            // solved leaves the last fit as the answer
            if coef.is_none() && n == 6 {
                n = 3;
                continue;
            }
            break;
        };
        coef = Some(c);
        let off: Vec<f64> = points.iter().map(|&(u, v, z)| z - terms(u, v).iter().zip(&c).map(|(t, c)| t * c).sum::<f64>()).collect();
        let mut kept: Vec<f32> = off.iter().zip(&keep).filter(|(_, k)| **k).map(|(o, _)| o.abs() as f32).collect();
        let limit = SKY_SIGMAS * 1.4826 * f64::from(median(&mut kept).unwrap_or(0.0));
        let next: Vec<bool> = off.iter().map(|o| *o <= limit).collect();
        // a fit needs blocks to stand on: when the rest are too few, the last one is the answer
        if next == keep || next.iter().filter(|k| **k).count() < 2 * n {
            break;
        }
        keep = next;
    }
    coef
}

/// Subtracts the background gradient from every channel, keeping each channel's median. A channel with too few usable
/// blocks, and pixels that are missing (NaN), are left alone.
pub fn subtract_gradient(img: &mut Rgb) {
    let (w, h) = (img.width, img.height);
    // a place in the picture as the surface's coordinates
    let (u_of, v_of) = (|x: f64| x / w as f64 * 2.0 - 1.0, |y: f64| y / h as f64 * 2.0 - 1.0);
    for plane in img.planes.iter_mut() {
        let (gw, _, grid) = block_medians(plane, w, h);
        let mut valid: Vec<f32> = grid.iter().copied().filter(|v| !v.is_nan()).collect();
        let Some(level) = median(&mut valid) else { continue };
        let points: Vec<(f64, f64, f64)> = grid
            .iter()
            .enumerate()
            .filter(|(_, z)| !z.is_nan())
            .map(|(i, z)| {
                // a block's center (the last block of a row or column may be a part of one)
                let (bx, by) = (i % gw, i / gw);
                let cx = (bx * BLOCK + ((bx + 1) * BLOCK).min(w)) as f64 / 2.0;
                let cy = (by * BLOCK + ((by + 1) * BLOCK).min(h)) as f64 / 2.0;
                (u_of(cx), v_of(cy), f64::from(*z))
            })
            .collect();
        let Some(c) = fit_sky(&points) else { continue };
        for y in 0..h {
            let v = v_of(y as f64 + 0.5);
            // the surface along this row is a quadratic in u
            let (c0, c1, c2) = (c[0] + c[2] * v + c[5] * v * v, c[1] + c[4] * v, c[3]);
            for (x, px) in plane[y * w..(y + 1) * w].iter_mut().enumerate() {
                if !px.is_nan() {
                    let u = u_of(x as f64 + 0.5);
                    *px -= (c0 + c1 * u + c2 * u * u) as f32 - level;
                }
            }
        }
    }
}

/// Trims edge rows and columns whose green plane is less than `min_valid` valid, until every edge is covered. Returns the
/// image unchanged when nothing needs trimming, and `None` when nothing would be left.
pub fn trim_uncovered(img: &Rgb, min_valid: f32) -> Option<Rgb> {
    let (w, h) = (img.width, img.height);
    let ok = |x: usize, y: usize| !img.planes[1][y * w + x].is_nan();
    let (mut x0, mut x1, mut y0, mut y1) = (0usize, w, 0usize, h);
    loop {
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let row = |y: usize| (x0..x1).filter(|&x| ok(x, y)).count() as f32 / (x1 - x0) as f32;
        let col = |x: usize| (y0..y1).filter(|&y| ok(x, y)).count() as f32 / (y1 - y0) as f32;
        if row(y0) < min_valid {
            y0 += 1;
        } else if row(y1 - 1) < min_valid {
            y1 -= 1;
        } else if col(x0) < min_valid {
            x0 += 1;
        } else if col(x1 - 1) < min_valid {
            x1 -= 1;
        } else {
            break;
        }
    }
    let (nw, nh) = (x1 - x0, y1 - y0);
    let crop = |p: &Vec<f32>| {
        let mut out = Vec::with_capacity(nw * nh);
        for y in y0..y1 {
            out.extend_from_slice(&p[y * w + x0..y * w + x1]);
        }
        out
    };
    Some(Rgb { width: nw, height: nh, planes: [crop(&img.planes[0]), crop(&img.planes[1]), crop(&img.planes[2])] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(seed: &mut u64) -> f32 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((*seed >> 33) as f32 / (1u64 << 31) as f32) - 0.5
    }

    fn sloped(w: usize, h: usize) -> Rgb {
        let mut seed = 7;
        let mut mk = |_: usize| (0..w * h).map(|i| 1000.0 + 0.1 * (i % w) as f32 + 0.05 * (i / w) as f32 + 4.0 * lcg(&mut seed)).collect::<Vec<f32>>();
        let planes = [mk(0), mk(1), mk(2)];
        Rgb { width: w, height: h, planes }
    }

    fn spread(p: &[f32], w: usize, h: usize) -> f32 {
        let (_, _, g) = block_medians(p, w, h);
        let hi = g.iter().cloned().fold(f32::MIN, f32::max);
        let lo = g.iter().cloned().fold(f32::MAX, f32::min);
        hi - lo
    }

    #[test]
    fn a_linear_gradient_is_flattened() {
        let (w, h) = (320, 256);
        let mut img = sloped(w, h);
        let before = spread(&img.planes[0], w, h);
        assert!(before > 30.0, "{before}");
        subtract_gradient(&mut img);
        let after = spread(&img.planes[0], w, h);
        assert!(after < 2.0, "after {after}");
    }

    /// Two rows of blocks cannot carry a quadratic down the picture: the plane is fitted instead of nothing.
    #[test]
    fn a_picture_two_blocks_high_is_still_flattened() {
        let (w, h) = (640, 128);
        let mut img = sloped(w, h);
        subtract_gradient(&mut img);
        let after = spread(&img.planes[0], w, h);
        assert!(after < 2.0, "after {after}");
    }

    #[test]
    fn the_median_level_is_kept_and_missing_pixels_stay_missing() {
        let (w, h) = (320, 256);
        let mut img = sloped(w, h);
        for x in 0..w {
            img.planes[1][(h - 1) * w + x] = f32::NAN;
        }
        let mut before: Vec<f32> = img.planes[1].iter().copied().filter(|v| !v.is_nan()).collect();
        let m0 = median(&mut before).unwrap();
        subtract_gradient(&mut img);
        let mut after: Vec<f32> = img.planes[1].iter().copied().filter(|v| !v.is_nan()).collect();
        let m1 = median(&mut after).unwrap();
        assert!((m1 - m0).abs() < 2.0, "{m0} -> {m1}");
        assert!(img.planes[1][(h - 1) * w].is_nan());
    }

    /// A dense cluster lifts its blocks' medians; the model must not follow them down into a dark ring around it.
    #[test]
    fn a_cluster_does_not_darken_the_sky_around_it() {
        let (w, h) = (1024, 1024);
        let mut img = sloped(w, h);
        let flat = img.planes[1].clone();
        for y in 448..576 {
            for x in 384..576 {
                img.planes[1][y * w + x] += 120.0;
            }
        }
        subtract_gradient(&mut img);
        let mut clean = Rgb { width: w, height: h, planes: [flat.clone(), flat.clone(), flat] };
        subtract_gradient(&mut clean);
        // the sky just outside the cluster, on all four sides, comes out as it would with no cluster
        for (x, y) in [(360, 512), (600, 512), (480, 420), (480, 600), (360, 420)] {
            let (got, want) = (img.planes[1][y * w + x], clean.planes[1][y * w + x]);
            assert!((got - want).abs() < 6.0, "at {x},{y}: {got} against {want}");
        }
        // and the cluster keeps its light
        assert!(img.planes[1][512 * w + 480] - clean.planes[1][512 * w + 480] > 110.0);
    }

    /// Seen on a real stack (2026-12-24, 580 frames of a nebula field under a bright sky): a model that follows the block medians
    /// took the whole nebula with the sky (6 counts of it above a sky of 373, none left). The sky's own gradient is a smooth one
    /// across the picture; a glow a few hundred pixels wide is the object.
    #[test]
    fn a_wide_faint_nebula_is_kept_while_the_skys_gradient_goes() {
        let (w, h) = (1024, 1024);
        let mut img = sloped(w, h);
        let glow = |x: usize, y: usize| 20.0 * (-(((x as f32 - 520.0).powi(2) + (y as f32 - 500.0).powi(2)) / (2.0 * 130.0f32 * 130.0))).exp();
        for y in 0..h {
            for x in 0..w {
                img.planes[1][y * w + x] += glow(x, y);
            }
        }
        subtract_gradient(&mut img);
        let mean_at = |x0: usize, y0: usize| {
            let mut sum = 0.0;
            for y in y0..y0 + 32 {
                for x in x0..x0 + 32 {
                    sum += img.planes[1][y * w + x];
                }
            }
            sum / 1024.0
        };
        let corners = [mean_at(16, 16), mean_at(976, 16), mean_at(16, 976), mean_at(976, 976)];
        let (lo, hi) = (corners.iter().cloned().fold(f32::MAX, f32::min), corners.iter().cloned().fold(f32::MIN, f32::max));
        assert!(hi - lo < 4.0, "the sky's ramp (over 150 corner to corner) is gone: {corners:?}");
        let over = mean_at(504, 484) - (lo + hi) / 2.0;
        assert!(over > 15.0, "the glow of 20 is still there: {over}");
    }

    #[test]
    fn a_star_does_not_dig_a_hole_in_its_block() {
        let (w, h) = (128, 128);
        let mut img = Rgb { width: w, height: h, planes: [vec![500.0; w * h], vec![500.0; w * h], vec![500.0; w * h]] };
        for y in 60..64 {
            for x in 60..64 {
                img.planes[1][y * w + x] = 60_000.0;
            }
        }
        subtract_gradient(&mut img);
        assert!((img.planes[1][10 * w + 10] - 500.0).abs() < 0.5);
        assert!(img.planes[1][62 * w + 62] > 59_000.0, "the star survives");
    }

    #[test]
    fn an_empty_or_all_missing_plane_does_not_panic() {
        let mut img = Rgb { width: 70, height: 70, planes: [vec![f32::NAN; 4900], vec![1.0; 4900], vec![f32::NAN; 4900]] };
        subtract_gradient(&mut img);
        assert!(img.planes[0].iter().all(|v| v.is_nan()));
    }

    #[test]
    fn trim_removes_uncovered_edges_only() {
        let (w, h) = (10, 8);
        let mut p = vec![1.0f32; w * h];
        for x in 0..w {
            p[(h - 1) * w + x] = f32::NAN;
            p[(h - 2) * w + x] = f32::NAN;
        }
        for y in 0..h {
            p[y * w + w - 1] = f32::NAN;
        }
        let img = Rgb { width: w, height: h, planes: [p.clone(), p.clone(), p] };
        let t = trim_uncovered(&img, 0.9).unwrap();
        assert_eq!((t.width, t.height), (9, 6));
        assert!(t.planes[1].iter().all(|v| !v.is_nan()));
        let full = Rgb { width: 4, height: 4, planes: [vec![1.0; 16], vec![1.0; 16], vec![1.0; 16]] };
        assert_eq!(trim_uncovered(&full, 0.9).unwrap(), full);
        let empty = Rgb { width: 4, height: 4, planes: [vec![f32::NAN; 16], vec![f32::NAN; 16], vec![f32::NAN; 16]] };
        assert!(trim_uncovered(&empty, 0.9).is_none());
    }
}
