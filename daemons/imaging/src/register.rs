//! Registration from plate solutions: where a pixel of the reference frame lies in another frame, and warping onto it.
//!
//! The pose convention was checked on real frames (two solved sub-frames 80 s apart: 17 of 17 stars matched, median 0.35 px):
//! `xi = -scale * (u cos r - v sin r)`, `eta = -scale * (u sin r + v cos r)` with `u, v` the pixel offsets from the frame
//! center and `r` the solved roll, on the tangent plane at the solved center.

use crate::debayer::Rgb;
use freestar_solver::solve::Solved;

/// What a solution says about the frame: center, roll and scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub roll_deg: f64,
    pub scale_arcsec_per_px: f64,
}

impl From<&Solved> for Pose {
    fn from(s: &Solved) -> Pose {
        Pose { ra_deg: s.ra_deg, dec_deg: s.dec_deg, roll_deg: s.roll_deg, scale_arcsec_per_px: s.scale_arcsec_per_px }
    }
}

/// A map from reference pixels to pixels of another frame: `x' = a x + b y + c`, `y' = d x + e y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub m: [f64; 6],
}

impl Transform {
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (self.m[0] * x + self.m[1] * y + self.m[2], self.m[3] * x + self.m[4] * y + self.m[5])
    }
}

/// The sky position (radians) of pixel `(x, y)` of a `width` x `height` frame.
pub fn pixel_to_sky(p: &Pose, width: usize, height: usize, x: f64, y: f64) -> (f64, f64) {
    let s = (p.scale_arcsec_per_px / 3600.0).to_radians();
    let (u, v) = (x - (width as f64 - 1.0) / 2.0, y - (height as f64 - 1.0) / 2.0);
    let r = p.roll_deg.to_radians();
    let xi = -s * (u * r.cos() - v * r.sin());
    let eta = -s * (u * r.sin() + v * r.cos());
    let (ra0, dec0) = (p.ra_deg.to_radians(), p.dec_deg.to_radians());
    let rho = xi.hypot(eta);
    if rho == 0.0 {
        return (ra0, dec0);
    }
    let c = rho.atan();
    let dec = (c.cos() * dec0.sin() + eta * c.sin() * dec0.cos() / rho).asin();
    let ra = ra0 + (xi * c.sin()).atan2(rho * dec0.cos() * c.cos() - eta * dec0.sin() * c.sin());
    (ra, dec)
}

/// The pixel of the frame at which the sky position (radians) falls.
pub fn sky_to_pixel(p: &Pose, width: usize, height: usize, ra: f64, dec: f64) -> (f64, f64) {
    let s = (p.scale_arcsec_per_px / 3600.0).to_radians();
    let (ra0, dec0) = (p.ra_deg.to_radians(), p.dec_deg.to_radians());
    let cosc = dec0.sin() * dec.sin() + dec0.cos() * dec.cos() * (ra - ra0).cos();
    let xi = -(dec.cos() * (ra - ra0).sin() / cosc);
    let eta = -((dec0.cos() * dec.sin() - dec0.sin() * dec.cos() * (ra - ra0).cos()) / cosc);
    let r = p.roll_deg.to_radians();
    let u = (xi * r.cos() + eta * r.sin()) / s;
    let v = (-xi * r.sin() + eta * r.cos()) / s;
    (u + (width as f64 - 1.0) / 2.0, v + (height as f64 - 1.0) / 2.0)
}

fn exact(reference: &Pose, other: &Pose, width: usize, height: usize, x: f64, y: f64) -> (f64, f64) {
    let (ra, dec) = pixel_to_sky(reference, width, height, x, y);
    sky_to_pixel(other, width, height, ra, dec)
}

/// The affine map from `reference` pixels to `other` pixels, fitted to the exact tangent-plane map at the center and a
/// point along each axis (over a 0.7 x 1.3 degree field the gnomonic curvature between two near poses is far below a pixel).
pub fn between(reference: &Pose, other: &Pose, width: usize, height: usize) -> Transform {
    let (cx, cy) = ((width as f64 - 1.0) / 2.0, (height as f64 - 1.0) / 2.0);
    let (x0, y0) = exact(reference, other, width, height, cx, cy);
    let (x1, y1) = exact(reference, other, width, height, cx + cx, cy);
    let (x2, y2) = exact(reference, other, width, height, cx, cy + cy);
    let (a, d) = ((x1 - x0) / cx, (y1 - y0) / cx);
    let (b, e) = ((x2 - x0) / cy, (y2 - y0) / cy);
    Transform { m: [a, b, x0 - a * cx - b * cy, d, e, y0 - d * cx - e * cy] }
}

/// How far (pixels) a frame star may lie from where the pose puts a reference star and still be looked at as its match. A pose turned a
/// degree wrong puts the stars at the edge of the frame 17 pixels off (measured on the fallback's poses, which are good to about that).
const SEARCH_RADIUS: f64 = 25.0;
/// How far (pixels) a match may lie from the others' common shift and still agree with them.
const AGREE: f64 = 2.0;
/// The turns tried (degrees each way, and the step): a step of 0.1 degree is under a pixel at the edge of the frame.
const MAX_TURN_DEG: f64 = 2.0;
const TURN_STEP_DEG: f64 = 0.1;
/// Matches needed before the stars are believed over the pose.
const MIN_MATCHES: usize = 5;

/// The nearest frame star to each point within `SEARCH_RADIUS`: the point's index and the star.
fn nearest(points: &[(f64, f64)], frame: &[(f64, f64)]) -> Vec<(usize, (f64, f64))> {
    let mut out = Vec::new();
    for (i, &(px, py)) in points.iter().enumerate() {
        let best = frame.iter().map(|&f| (f, (f.0 - px).hypot(f.1 - py))).filter(|b| b.1 <= SEARCH_RADIUS).min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((star, _)) = best {
            out.push((i, star));
        }
    }
    out
}

/// `t` corrected by the stars' own residual, a turn and a shift: each reference star is looked for in the frame near where `t` puts it,
/// for each turn within `MAX_TURN_DEG` (about the middle of the stars) the shift most matches agree on is taken, and the turn and shift
/// that carry the agreeing pairs best onto each other are fitted to them. The solver's pose is good to a fraction of an arcsecond in the sky
/// when it comes from a tile, but the fallback's roll is only good to about a degree, and a stack of frames smears by a pixel or two even
/// from a tile pose; the stars see exactly what the pixels do. `None` (keep `t`) when fewer than `MIN_MATCHES` stars agree. Stars are
/// `(x, y)` in each frame's own pixels.
pub fn refine(t: &Transform, reference: &[(f64, f64)], frame: &[(f64, f64)]) -> Option<Transform> {
    let mapped: Vec<(f64, f64)> = reference.iter().map(|&(x, y)| t.apply(x, y)).collect();
    if mapped.len() < MIN_MATCHES {
        return None;
    }
    let n = mapped.len() as f64;
    let pivot = (mapped.iter().map(|p| p.0).sum::<f64>() / n, mapped.iter().map(|p| p.1).sum::<f64>() / n);
    let median = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
    };
    // the turn with the most agreeing matches; the smallest turn is tried first and a later one must beat it, so a pose that is right is left alone
    let mut best: Vec<((f64, f64), (f64, f64))> = Vec::new();
    let steps = (MAX_TURN_DEG / TURN_STEP_DEG).round() as i32;
    for k in (0..=steps).flat_map(|k| if k == 0 { vec![0] } else { vec![k, -k] }) {
        let (sin, cos) = (f64::from(k) * TURN_STEP_DEG).to_radians().sin_cos();
        let turned: Vec<(f64, f64)> = mapped.iter().map(|&(x, y)| (pivot.0 + cos * (x - pivot.0) - sin * (y - pivot.1), pivot.1 + sin * (x - pivot.0) + cos * (y - pivot.1))).collect();
        let found = nearest(&turned, frame);
        if found.len() < MIN_MATCHES {
            continue;
        }
        let off = |f: &(usize, (f64, f64))| (f.1.0 - turned[f.0].0, f.1.1 - turned[f.0].1);
        let (mx, my) = (median(&mut found.iter().map(|f| off(f).0).collect()), median(&mut found.iter().map(|f| off(f).1).collect()));
        let agree: Vec<((f64, f64), (f64, f64))> = found.iter().filter(|f| (off(f).0 - mx).hypot(off(f).1 - my) <= AGREE).map(|f| (mapped[f.0], f.1)).collect();
        if agree.len() >= MIN_MATCHES && agree.len() > best.len() {
            best = agree;
        }
    }
    if best.len() < MIN_MATCHES {
        return None;
    }
    // one turn and one shift (no scale) from the pose's points onto their stars, by least squares about the pairs' middles
    let k = best.len() as f64;
    let (ax, ay) = (best.iter().map(|p| p.0.0).sum::<f64>() / k, best.iter().map(|p| p.0.1).sum::<f64>() / k);
    let (bx, by) = (best.iter().map(|p| p.1.0).sum::<f64>() / k, best.iter().map(|p| p.1.1).sum::<f64>() / k);
    let (mut dot, mut cross) = (0.0, 0.0);
    for (a, b) in &best {
        let (u, v, p, q) = (a.0 - ax, a.1 - ay, b.0 - bx, b.1 - by);
        dot += u * p + v * q;
        cross += u * q - v * p;
    }
    let (sin, cos) = cross.atan2(dot).sin_cos();
    let (tx, ty) = (bx - (cos * ax - sin * ay), by - (sin * ax + cos * ay));
    let m = t.m;
    Some(Transform { m: [cos * m[0] - sin * m[3], cos * m[1] - sin * m[4], cos * m[2] - sin * m[5] + tx, sin * m[0] + cos * m[3], sin * m[1] + cos * m[4], sin * m[2] + cos * m[5] + ty] })
}

/// `img` resampled onto the reference grid with `t` (reference pixel to `img` pixel), bilinear; pixels that fall outside
/// `img`, or next to a missing (NaN) one, are missing.
pub fn warp(img: &Rgb, t: &Transform) -> Rgb {
    let (w, h) = (img.width, img.height);
    let mut planes = [vec![f32::NAN; w * h], vec![f32::NAN; w * h], vec![f32::NAN; w * h]];
    // a band of rows on each core (the alignment was a fifth of a stack step on one)
    let rows = h.div_ceil(std::thread::available_parallelism().map_or(1, |n| n.get())).max(1);
    let [r, g, b] = &mut planes;
    std::thread::scope(|scope| {
        for (i, ((r, g), b)) in r.chunks_mut(rows * w).zip(g.chunks_mut(rows * w)).zip(b.chunks_mut(rows * w)).enumerate() {
            scope.spawn(move || {
                let mut out = [r, g, b];
                for row in 0..out[0].len() / w {
                    let y = i * rows + row;
                    for x in 0..w {
                        let (sx, sy) = t.apply(x as f64, y as f64);
                        if sx < 0.0 || sy < 0.0 || sx > (w - 1) as f64 || sy > (h - 1) as f64 {
                            continue;
                        }
                        let (x0, y0) = (sx.floor() as usize, sy.floor() as usize);
                        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                        let (fx, fy) = ((sx - x0 as f64) as f32, (sy - y0 as f64) as f32);
                        for (out, p) in out.iter_mut().zip(&img.planes) {
                            let top = p[y0 * w + x0] * (1.0 - fx) + p[y0 * w + x1] * fx;
                            let bot = p[y1 * w + x0] * (1.0 - fx) + p[y1 * w + x1] * fx;
                            out[row * w + x] = top * (1.0 - fy) + bot * fy;
                        }
                    }
                }
            });
        }
    });
    Rgb { width: w, height: h, planes }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 1080;
    const H: usize = 1920;

    fn pose(ra: f64, dec: f64, roll: f64) -> Pose {
        Pose { ra_deg: ra, dec_deg: dec, roll_deg: roll, scale_arcsec_per_px: 2.3754 }
    }

    #[test]
    fn identical_poses_give_the_identity() {
        let p = pose(29.5087, -5.8654, 350.0256);
        let t = between(&p, &p, W, H);
        for (got, want) in t.m.iter().zip([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]) {
            assert!((got - want).abs() < 1e-9, "{:?}", t.m);
        }
    }

    #[test]
    fn pixel_to_sky_and_back_round_trips() {
        let p = pose(29.5, -5.9, 350.0);
        for (x, y) in [(0.0, 0.0), (1079.0, 1919.0), (300.5, 1200.25)] {
            let (ra, dec) = pixel_to_sky(&p, W, H, x, y);
            let (bx, by) = sky_to_pixel(&p, W, H, ra, dec);
            assert!((bx - x).abs() < 1e-6 && (by - y).abs() < 1e-6, "({x},{y}) -> ({bx},{by})");
        }
    }

    #[test]
    fn a_shifted_and_rolled_pose_moves_a_star_to_where_the_other_frame_sees_it() {
        // Two real solutions 80 s apart: the center moved by about 0.007 deg and the roll by 0.3 deg.
        let a = pose(29.5087, -5.8654, 350.0256);
        let b = pose(29.5156, -5.8715, 349.7164);
        let t = between(&a, &b, W, H);
        for (x, y) in [(540.0, 960.0), (10.0, 10.0), (1070.0, 1910.0), (10.0, 1910.0), (1070.0, 10.0), (200.0, 1500.0)] {
            let (ra, dec) = pixel_to_sky(&a, W, H, x, y);
            let (ex, ey) = sky_to_pixel(&b, W, H, ra, dec);
            let (gx, gy) = t.apply(x, y);
            assert!((gx - ex).abs() < 0.05 && (gy - ey).abs() < 0.05, "({x},{y}): got ({gx},{gy}) want ({ex},{ey})");
        }
        // The shift is large enough that the identity would be wrong by tens of pixels.
        let (gx, gy) = t.apply(540.0, 960.0);
        assert!((gx - 540.0).hypot(gy - 960.0) > 10.0);
    }

    #[test]
    fn warping_by_a_shift_moves_the_content_and_marks_the_exposed_edge_missing() {
        let mut img = Rgb { width: 8, height: 8, planes: [vec![0.0; 64], vec![0.0; 64], vec![0.0; 64]] };
        img.planes[1][4 * 8 + 5] = 100.0; // a star at (5, 4)
        let t = Transform { m: [1.0, 0.0, 2.0, 0.0, 1.0, 0.0] }; // reference (x, y) is img (x + 2, y)
        let out = warp(&img, &t);
        assert_eq!(out.planes[1][4 * 8 + 3], 100.0, "the star is at (3, 4) on the reference grid");
        assert_eq!(out.planes[1][4 * 8 + 5], 0.0);
        assert!(out.planes[1][4 * 8 + 7].is_nan(), "x + 2 = 9 is outside the image");
        assert!(out.planes[0][4 * 8 + 6].is_nan(), "7.99 would be inside, 8 is not");
    }

    #[test]
    fn a_half_pixel_shift_is_the_mean_of_the_two_neighbors() {
        let mut img = Rgb { width: 4, height: 1, planes: [vec![0.0; 4], vec![0.0; 4], vec![0.0; 4]] };
        img.planes[0] = vec![0.0, 10.0, 20.0, 30.0];
        let out = warp(&img, &Transform { m: [1.0, 0.0, 0.5, 0.0, 1.0, 0.0] });
        assert_eq!(&out.planes[0][..3], &[5.0, 15.0, 25.0]);
        assert!(out.planes[0][3].is_nan());
    }

    fn grid_stars() -> Vec<(f64, f64)> {
        // thirty stars spread over the frame
        (0..30).map(|i| (40.0 + 33.0 * (i % 6) as f64 + (i * 7 % 5) as f64, 60.0 + 59.0 * (i / 6) as f64 + (i * 3 % 7) as f64)).collect()
    }

    #[test]
    fn refine_moves_the_transform_by_the_stars_residual() {
        let t = Transform { m: [1.0, 0.0, 3.0, 0.0, 1.0, -2.0] };
        let reference = grid_stars();
        // the frame's stars are where the transform says plus 1.3 right and 0.7 up
        let frame: Vec<(f64, f64)> = reference.iter().map(|&(x, y)| { let (a, b) = t.apply(x, y); (a + 1.3, b - 0.7) }).collect();
        let r = refine(&t, &reference, &frame).unwrap();
        for &(x, y) in &reference {
            let (want, got) = ((t.apply(x, y).0 + 1.3, t.apply(x, y).1 - 0.7), r.apply(x, y));
            assert!((want.0 - got.0).abs() < 1e-9 && (want.1 - got.1).abs() < 1e-9);
        }
    }

    #[test]
    fn refine_ignores_stars_that_are_not_in_both_and_a_few_bad_matches() {
        let t = Transform { m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0] };
        let reference = grid_stars();
        let mut frame: Vec<(f64, f64)> = reference.iter().map(|&(x, y)| (x + 0.6, y + 0.4)).collect();
        // stars only the frame has, a hot pixel next to a real star, and three real stars that are not in the reference
        frame.extend([(5.0, 5.0), (500.0, 900.0), (700.0, 1500.0), (reference[3].0 + 0.6 + 2.0, reference[3].1 + 0.4 + 2.0)]);
        frame.truncate(frame.len());
        let r = refine(&t, &reference[3..], &frame).unwrap();
        let got = r.apply(100.0, 100.0);
        assert!((got.0 - 100.6).abs() < 0.05 && (got.1 - 100.4).abs() < 0.05, "{got:?}");
    }

    #[test]
    fn refine_does_nothing_without_enough_matches_or_for_a_shift_that_is_a_wrong_solve() {
        let t = Transform { m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0] };
        let reference = grid_stars();
        let few: Vec<(f64, f64)> = reference.iter().take(3).map(|&(x, y)| (x + 0.5, y)).collect();
        assert!(refine(&t, &reference, &few).is_none(), "three matches are not enough");
        let far: Vec<(f64, f64)> = reference.iter().map(|&(x, y)| (x + 600.0, y)).collect();
        assert!(refine(&t, &reference, &far).is_none(), "nothing within the search radius");
        assert!(refine(&t, &[], &reference).is_none());
    }

    /// Forty stars over a 1080 x 1920 frame, in no pattern.
    fn wide_stars() -> Vec<(f64, f64)> {
        let mut seed = 99u32;
        let mut next = move |range: f64| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            f64::from(seed >> 8) / f64::from(1u32 << 24) * range
        };
        (0..40).map(|_| (next(1080.0), next(1920.0))).collect()
    }

    /// Where a turn of `deg` degrees about `(px, py)` followed by a shift puts a point.
    fn turned(p: (f64, f64), deg: f64, pivot: (f64, f64), shift: (f64, f64)) -> (f64, f64) {
        let (s, c) = deg.to_radians().sin_cos();
        let (dx, dy) = (p.0 - pivot.0, p.1 - pivot.1);
        (pivot.0 + c * dx - s * dy + shift.0, pivot.1 + s * dx + c * dy + shift.1)
    }

    #[test]
    fn refine_finds_a_turn_the_pose_got_wrong_as_well_as_a_shift() {
        // measured on real frames: a fallback pose turned by half a degree to a degree, which is 10 to 17 pixels at the edge of the frame
        let t = Transform { m: [1.0, 0.0, 3.0, 0.0, 1.0, -2.0] };
        let reference = wide_stars();
        for deg in [0.8, -1.2, 0.3, 0.0] {
            let mut frame: Vec<(f64, f64)> = reference.iter().map(|&(x, y)| turned(t.apply(x, y), deg, (540.0, 960.0), (2.0, -1.5))).collect();
            frame.extend([(5.0, 5.0), (700.0, 1500.0), (300.0, 800.0)]);
            let r = refine(&t, &reference, &frame).unwrap_or_else(|| panic!("no refinement for a turn of {deg}"));
            for &(x, y) in &reference {
                let (want, got) = (turned(t.apply(x, y), deg, (540.0, 960.0), (2.0, -1.5)), r.apply(x, y));
                assert!((want.0 - got.0).abs() < 0.4 && (want.1 - got.1).abs() < 0.4, "turn {deg}: star at {x:.0},{y:.0} off by {:.2},{:.2}", want.0 - got.0, want.1 - got.1);
            }
        }
    }

    #[test]
    fn a_turn_beyond_what_the_search_covers_is_left_to_the_pose() {
        let t = Transform { m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0] };
        let reference = wide_stars();
        let frame: Vec<(f64, f64)> = reference.iter().map(|&(x, y)| turned((x, y), 6.0, (540.0, 960.0), (0.0, 0.0))).collect();
        assert!(refine(&t, &reference, &frame).is_none());
    }
}
