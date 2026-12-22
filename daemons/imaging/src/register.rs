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

/// How far (pixels) a frame star may lie from where the pose puts a reference star and still be its match.
const MATCH_RADIUS: f64 = 4.0;
/// Matches needed before the stars are believed over the pose.
const MIN_MATCHES: usize = 5;

/// `t` moved by the stars' own residual: each reference star is looked for in the frame near where `t` puts it, and the median offset of the
/// matches is added to `t`. The solver's pose is good to a fraction of an arcsecond in the sky but a stack of frames smears by a pixel or two
/// from it, and the stars see exactly what the pixels do. `None` (keep `t`) when fewer than `MIN_MATCHES` stars match. Stars are `(x, y)` in each frame's own pixels.
pub fn refine(t: &Transform, reference: &[(f64, f64)], frame: &[(f64, f64)]) -> Option<Transform> {
    let mut residuals: Vec<(f64, f64)> = Vec::new();
    for &(x, y) in reference {
        let (px, py) = t.apply(x, y);
        let mut near = frame.iter().map(|&(fx, fy)| (fx - px, fy - py, (fx - px).hypot(fy - py))).filter(|r| r.2 <= MATCH_RADIUS);
        let Some(best) = near.next().map(|first| near.fold(first, |a, b| if b.2 < a.2 { b } else { a })) else { continue };
        residuals.push((best.0, best.1));
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
    };
    if residuals.len() < MIN_MATCHES {
        return None;
    }
    let (mx, my) = (median(&mut residuals.iter().map(|r| r.0).collect()), median(&mut residuals.iter().map(|r| r.1).collect()));
    // the matches that agree with the median are the stars; the rest are other things (hot pixels, a neighbor)
    let agree: Vec<&(f64, f64)> = residuals.iter().filter(|r| (r.0 - mx).hypot(r.1 - my) <= 1.0).collect();
    if agree.len() < MIN_MATCHES {
        return None;
    }
    let n = agree.len() as f64;
    let (dx, dy) = (agree.iter().map(|r| r.0).sum::<f64>() / n, agree.iter().map(|r| r.1).sum::<f64>() / n);
    let mut m = t.m;
    m[2] += dx;
    m[5] += dy;
    Some(Transform { m })
}

/// `img` resampled onto the reference grid with `t` (reference pixel to `img` pixel), bilinear; pixels that fall outside
/// `img`, or next to a missing (NaN) one, are missing.
pub fn warp(img: &Rgb, t: &Transform) -> Rgb {
    let (w, h) = (img.width, img.height);
    let mut planes = [vec![f32::NAN; w * h], vec![f32::NAN; w * h], vec![f32::NAN; w * h]];
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = t.apply(x as f64, y as f64);
            if sx < 0.0 || sy < 0.0 || sx > (w - 1) as f64 || sy > (h - 1) as f64 {
                continue;
            }
            let (x0, y0) = (sx.floor() as usize, sy.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            let (fx, fy) = ((sx - x0 as f64) as f32, (sy - y0 as f64) as f32);
            for (out, p) in planes.iter_mut().zip(&img.planes) {
                let top = p[y0 * w + x0] * (1.0 - fx) + p[y0 * w + x1] * fx;
                let bot = p[y1 * w + x0] * (1.0 - fx) + p[y1 * w + x1] * fx;
                out[y * w + x] = top * (1.0 - fy) + bot * fy;
            }
        }
    }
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
        let far: Vec<(f64, f64)> = reference.iter().map(|&(x, y)| (x + 9.0, y)).collect();
        assert!(refine(&t, &reference, &far).is_none(), "nothing within the match radius");
        assert!(refine(&t, &[], &reference).is_none());
    }
}
