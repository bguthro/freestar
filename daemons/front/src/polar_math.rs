// SPDX-License-Identifier: GPL-3.0-or-later
//! The geometry of polar alignment: where the mount's axis points, from plate solves, and how the wedge's knobs have moved it
//! (design `2026-12-23-polar-alignment-design.md`). Pure functions; the site is an argument and is never kept or logged.
#![allow(dead_code)] // wired to the app in part 2
use freestar_sun::{horizontal, refraction};

/// A direction as (east, north, up).
pub(crate) type Dir = [f64; 3];
/// Latitude and longitude east, degrees.
pub(crate) type Site = (f64, f64);

/// How far the axis is from the pole: in azimuth (positive toward the east) and in height, degrees.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PoleError {
    pub(crate) az_deg: f64,
    pub(crate) alt_deg: f64,
}

pub(crate) fn dir(alt_deg: f64, az_deg: f64) -> Dir {
    let (alt, az) = (alt_deg.to_radians(), az_deg.to_radians());
    [alt.cos() * az.sin(), alt.cos() * az.cos(), alt.sin()]
}

pub(crate) fn alt_az(d: Dir) -> (f64, f64) {
    (d[2].atan2(d[0].hypot(d[1])).to_degrees(), d[0].atan2(d[1]).to_degrees().rem_euclid(360.0))
}

fn dot(a: Dir, b: Dir) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Dir, b: Dir) -> Dir {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn sub(a: Dir, b: Dir) -> Dir {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn unit(a: Dir) -> Dir {
    let n = dot(a, a).sqrt();
    [a[0] / n, a[1] / n, a[2] / n]
}

pub(crate) fn angle(a: Dir, b: Dir) -> f64 {
    let c = cross(a, b);
    dot(c, c).sqrt().atan2(dot(a, b)).to_degrees()
}

/// Right-handed turn of `v` about the unit vector `k`.
pub(crate) fn rotate(v: Dir, k: Dir, deg: f64) -> Dir {
    let (s, c) = deg.to_radians().sin_cos();
    let (kv, along) = (cross(k, v), dot(k, v) * (1.0 - c));
    [0, 1, 2].map(|i| v[i] * c + kv[i] * s + k[i] * along)
}

/// The direction the telescope points when a frame solves to this place of date at this time.
pub(crate) fn seen(unix: f64, site: Site, ra_hours: f64, dec_deg: f64) -> Dir {
    let (alt, az) = horizontal(unix, site.0, site.1, ra_hours, dec_deg);
    dir(alt + refraction(alt), az)
}

/// The celestial pole as seen from the site.
fn pole(site: Site) -> Dir {
    let alt = site.0.abs();
    dir(alt + refraction(alt), if site.0 >= 0.0 { 0.0 } else { 180.0 })
}

/// Points closer together than this give no usable circle.
const APART_DEG: f64 = 5.0;

/// The mount's axis: the middle of the circle through three directions, on the pole's side.
pub(crate) fn axis(points: [Dir; 3], site: Site) -> Option<Dir> {
    let [a, b, c] = points;
    if [(a, b), (b, c), (a, c)].iter().any(|&(p, q)| angle(p, q) < APART_DEG) {
        return None;
    }
    // the circle's plane holds all three points, so its normal is the axis it was drawn about
    let n = unit(cross(sub(b, a), sub(c, a)));
    Some(if dot(n, pole(site)) < 0.0 { n.map(|v| -v) } else { n })
}

pub(crate) fn pole_error(axis: Dir, site: Site) -> PoleError {
    let ((alt, az), (pole_alt, pole_az)) = (alt_az(axis), alt_az(pole(site)));
    PoleError { az_deg: (az - pole_az + 540.0).rem_euclid(360.0) - 180.0, alt_deg: alt - pole_alt }
}

/// The telescope as a frame shows it: where it points, the way its pixel rows run, and the third direction square to both.
pub(crate) type Frame = [Dir; 3];

/// The frame for a solve: the place of date it looks at (hours, degrees) and its roll of date.
pub(crate) fn frame(unix: f64, site: Site, ra_hours: f64, dec_deg: f64, roll_deg: f64) -> Frame {
    let (s, c) = roll_deg.to_radians().sin_cos();
    let step = 0.05;
    let along = seen(unix, site, ra_hours - c * step / dec_deg.to_radians().cos().max(0.01) / 15.0, dec_deg - s * step);
    let b = seen(unix, site, ra_hours, dec_deg);
    let x = unit(sub(along, b.map(|v| v * dot(along, b))));
    [b, x, cross(b, x)]
}

/// A frame that the knobs cannot account for within this is a wrong solve, or something else moved.
const UNEXPLAINED_DEG: f64 = 0.2;

/// The axis after the knobs took the telescope from one frame to another (tracking off, the mount not moved). `None` when no turn of
/// the two knobs does that.
pub(crate) fn knobs(axis: Dir, before: Frame, after: Frame) -> Option<Dir> {
    let heading = alt_az(axis).1.to_radians();
    let level = [heading.cos(), -heading.sin(), 0.0];
    // the wedge tilts about a level line square to the axis, then the base turns in azimuth (positive toward the east)
    let turn = |v: Dir, az: f64, alt: f64| rotate(rotate(v, level, alt), [0.0, 0.0, -1.0], az);
    let (mut az, mut alt) = (0.0, 0.0);
    for _ in 0..12 {
        // least squares over the two directions that matter
        let (mut aa, mut ab, mut bb, mut ar, mut br) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for i in 0..2 {
            let here = turn(before[i], az, alt);
            let d_az = sub(turn(before[i], az + 0.01, alt), here).map(|v| v / 0.01);
            let d_alt = sub(turn(before[i], az, alt + 0.01), here).map(|v| v / 0.01);
            let miss = sub(after[i], here);
            (aa, ab, bb) = (aa + dot(d_az, d_az), ab + dot(d_az, d_alt), bb + dot(d_alt, d_alt));
            (ar, br) = (ar + dot(d_az, miss), br + dot(d_alt, miss));
        }
        let det = aa * bb - ab * ab;
        az += (bb * ar - ab * br) / det;
        alt += (aa * br - ab * ar) / det;
    }
    let fits = (0..2).all(|i| angle(turn(before[i], az, alt), after[i]) < UNEXPLAINED_DEG);
    fits.then(|| turn(axis, az, alt))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const NORTH: Site = (45.0, 10.0);
    const SOUTH: Site = (-35.0, 150.0);
    const NOW: f64 = 1_797_984_000.0;

    /// The place in the sky (hours and degrees of date) a telescope pointing along `d` looks at: the inverse of `seen`.
    fn solved(d: Dir, unix: f64, site: Site) -> (f64, f64) {
        let (apparent, az) = alt_az(d);
        let mut alt = apparent;
        for _ in 0..5 {
            alt = apparent - refraction(alt);
        }
        let (alt, az, lat) = (alt.to_radians(), az.to_radians(), site.0.to_radians());
        let dec = (lat.sin() * alt.sin() + lat.cos() * alt.cos() * az.cos()).asin();
        let ha = (-az.sin() * alt.cos()).atan2(alt.sin() * lat.cos() - alt.cos() * lat.sin() * az.cos());
        ((freestar_sun::sidereal_hours(unix, site.1) - ha.to_degrees() / 15.0).rem_euclid(24.0), dec.to_degrees())
    }

    fn mount_axis(err_az: f64, err_alt: f64, site: Site) -> Dir {
        let (alt, az) = alt_az(pole(site));
        dir(alt + err_alt, az + err_az)
    }

    /// Three frames: the boresight turned about the mount's axis, a minute apart.
    fn frames(a: Dir, site: Site, offsets: [f64; 3]) -> [(f64, f64, f64); 3] {
        let start = dir(40.0, if site.0 >= 0.0 { 120.0 } else { 60.0 });
        [0, 1, 2].map(|i| {
            let t = NOW + 60.0 * i as f64;
            let (ra, dec) = solved(rotate(start, a, offsets[i]), t, site);
            (ra, dec, t)
        })
    }

    fn measured(a: Dir, site: Site) -> PoleError {
        let p = frames(a, site, [0.0, 22.0, 44.0]).map(|(ra, dec, t)| seen(t, site, ra, dec));
        pole_error(axis(p, site).unwrap(), site)
    }

    #[test]
    fn a_known_axis_error_is_returned_within_ten_arcseconds() {
        for site in [NORTH, SOUTH] {
            for (az, alt) in [(0.7, -0.4), (-2.0, 1.5), (0.0, 0.0)] {
                let e = measured(mount_axis(az, alt, site), site);
                assert!((e.az_deg - az).abs() * 3600.0 < 10.0 && (e.alt_deg - alt).abs() * 3600.0 < 10.0, "{site:?} {az} {alt}: {} {}", e.az_deg, e.alt_deg);
            }
        }
    }

    #[test]
    fn an_axis_just_west_of_north_wraps() {
        let e = measured(mount_axis(-0.1, 0.0, NORTH), NORTH);
        assert!((e.az_deg + 0.1).abs() < 0.003, "{}", e.az_deg);
    }

    #[test]
    fn points_too_close_give_no_axis() {
        let p = frames(pole(NORTH), NORTH, [0.0, 1.0, 60.0]).map(|(ra, dec, t)| seen(t, NORTH, ra, dec));
        assert!(axis(p, NORTH).is_none());
    }

    /// The knobs as the mount has them: the wedge tilts about a level line square to the axis, then the base turns in azimuth.
    pub(crate) fn turned(v: Dir, a: Dir, az: f64, alt: f64) -> Dir {
        let heading = alt_az(a).1.to_radians();
        rotate(rotate(v, [heading.cos(), -heading.sin(), 0.0], alt), [0.0, 0.0, -1.0], az)
    }

    #[test]
    fn a_solve_and_its_roll_make_a_square_frame_that_turns_with_the_roll() {
        let a = frame(NOW, NORTH, 5.0, 40.0, 0.0);
        let b = frame(NOW, NORTH, 5.0, 40.0, 90.0);
        assert!(angle(a[0], b[0]) < 1e-9 && (angle(a[1], b[1]) - 90.0).abs() < 0.2 && (angle(a[0], a[1]) - 90.0).abs() < 1e-6);
    }

    #[test]
    fn knob_turns_are_read_wherever_the_telescope_points() {
        for site in [NORTH, SOUTH] {
            let a = mount_axis(0.8, -0.5, site);
            let lat = site.0.abs();
            // the zenith, due east, due west and near the pole included
            for (alt, az) in [(89.9, 45.0), (lat, 90.0), (30.0, 270.0), (lat, 2.0), (50.0, 150.0)] {
                let b = dir(alt, az);
                let x = unit(cross(b, [0.3, 0.9, 0.1]));
                let before = [b, x, cross(b, x)];
                for (kaz, kalt) in [(0.5, -0.3), (-30.0, 12.0), (0.0, 0.0)] {
                    let after = before.map(|v| turned(v, a, kaz, kalt));
                    let new = knobs(a, before, after).unwrap_or_else(|| panic!("{site:?} {alt} {az} {kaz} {kalt}"));
                    let want = turned(a, a, kaz, kalt);
                    assert!(angle(new, want) * 3600.0 < 10.0, "{site:?} {alt} {az} {kaz} {kalt}: {}", angle(new, want) * 3600.0);
                }
            }
        }
    }

    #[test]
    fn a_turn_no_knob_makes_gives_no_axis() {
        let a = mount_axis(0.8, -0.5, NORTH);
        let b = dir(50.0, 150.0);
        let x = unit(cross(b, [0.3, 0.9, 0.1]));
        let before = [b, x, cross(b, x)];
        // the mount's own axis has moved, or the solve is wrong
        for after in [before.map(|v| rotate(v, a, 3.0)), before.map(|v| rotate(v, b, 2.0))] {
            assert!(knobs(a, before, after).is_none());
        }
    }
}
