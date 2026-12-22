//! Background gradient subtraction and cropping of the stacked frame.
//!
//! Stock's stacks have a flat background; a stack of a sky with a gradient (light pollution, moonlight, the lens) does
//! not. The gradient is estimated per channel from block medians, which stars barely move, and subtracted; the channel's
//! overall median is kept, so the color balance stays what `balance_background` set. Blocks that stick up above their
//! neighbors (a cluster, a nebula's core) are left out of the model.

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

/// Fills NaN blocks from their valid neighbors, repeating until none is left (or none can be).
fn fill(grid: &mut [f32], gw: usize, gh: usize) {
    for _ in 0..gw + gh {
        let snap = grid.to_vec();
        let mut changed = false;
        for y in 0..gh {
            for x in 0..gw {
                if !snap[y * gw + x].is_nan() {
                    continue;
                }
                let mut sum = 0.0;
                let mut n = 0;
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < gw && (ny as usize) < gh {
                        let v = snap[ny as usize * gw + nx as usize];
                        if !v.is_nan() {
                            sum += v;
                            n += 1;
                        }
                    }
                }
                if n > 0 {
                    grid[y * gw + x] = sum / n as f32;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// Neighborhood half-width, in blocks, a block is judged against, and how many noise widths above it make it a bump.
const BUMP_RADIUS: isize = 2;
const BUMP_SIGMAS: f32 = 3.0;

/// The value `i` blocks along a line of `n`, carried past either end by turning the line about its end value, so a ramp stays a ramp.
fn extended(i: isize, n: usize, at: &dyn Fn(usize) -> f32) -> f32 {
    let last = n as isize - 1;
    let end = i.clamp(0, last);
    let v = at((2 * end - i).clamp(0, last) as usize);
    if i == end {
        v
    } else {
        2.0 * at(end as usize) - v
    }
}

/// Lowers blocks that stick up above their neighborhood to its median: a cluster's stars or a nebula's core, not the sky. Left in
/// the model they would be subtracted, and dig a dark ring around themselves. Only upward: light is what gets added.
fn clip_bumps(grid: &mut [f32], gw: usize, gh: usize) {
    let mut around = Vec::new();
    let mut near = Vec::with_capacity(grid.len());
    for y in 0..gh as isize {
        for x in 0..gw as isize {
            around.clear();
            for dy in -BUMP_RADIUS..=BUMP_RADIUS {
                for dx in -BUMP_RADIUS..=BUMP_RADIUS {
                    around.push(extended(y + dy, gh, &|row| extended(x + dx, gw, &|col| grid[row * gw + col])));
                }
            }
            near.push(median(&mut around).unwrap_or(f32::NAN));
        }
    }
    let mut off: Vec<f32> = grid.iter().zip(&near).map(|(v, m)| (v - m).abs()).collect();
    let limit = BUMP_SIGMAS * 1.4826 * median(&mut off).unwrap_or(0.0);
    for (v, m) in grid.iter_mut().zip(&near) {
        if *v - m > limit {
            *v = *m;
        }
    }
}

/// The two block indices around pixel `i` of a row of `n` blocks, and the weight of the second (outside 0 to 1 past the outer centers).
fn cell(i: usize, n: usize) -> (usize, usize, f32) {
    let f = (i as f32 + 0.5) / BLOCK as f32 - 0.5;
    if n < 2 {
        return (0, 0, 0.0);
    }
    let a = (f.floor().max(0.0) as usize).min(n - 2);
    (a, a + 1, f - a as f32)
}

/// Subtracts the background gradient from every channel, keeping each channel's median. A channel with no usable
/// block, and pixels that are missing (NaN), are left alone.
pub fn subtract_gradient(img: &mut Rgb) {
    let (w, h) = (img.width, img.height);
    for plane in img.planes.iter_mut() {
        let (gw, gh, mut grid) = block_medians(plane, w, h);
        let mut valid: Vec<f32> = grid.iter().copied().filter(|v| !v.is_nan()).collect();
        let Some(level) = median(&mut valid) else { continue };
        fill(&mut grid, gw, gh);
        if grid.iter().any(|v| v.is_nan()) {
            continue;
        }
        clip_bumps(&mut grid, gw, gh);
        for y in 0..h {
            // Block centers sit at (b + 0.5) * BLOCK; the model is bilinear between them and continues the outer slope
            // over the half block beyond the last center.
            let (y0, y1, ty) = cell(y, gh);
            for x in 0..w {
                let v = &mut plane[y * w + x];
                if v.is_nan() {
                    continue;
                }
                let (x0, x1, tx) = cell(x, gw);
                let top = grid[y0 * gw + x0] * (1.0 - tx) + grid[y0 * gw + x1] * tx;
                let bottom = grid[y1 * gw + x0] * (1.0 - tx) + grid[y1 * gw + x1] * tx;
                *v -= top * (1.0 - ty) + bottom * ty - level;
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
