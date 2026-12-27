// SPDX-License-Identifier: GPL-3.0-or-later
//! The geometry of polar alignment: where the mount's axis points, from plate solves, and how the wedge's knobs have moved it
//! (design `2026-12-23-polar-alignment-design.md`). Pure functions; the site is an argument and is never kept or logged.
#![allow(dead_code)] // wired to the app in part 2
use freestar_sun::{horizontal, of_date, refraction};

/// A direction as (east, north, up).
pub(crate) type Dir = [f64; 3];
/// Latitude and longitude east, degrees.
pub(crate) type Site = (f64, f64);

/// Degrees the sky turns in a second.
const SIDEREAL: f64 = 360.985_647_366_29 / 86_400.0;

pub(crate) struct PoleError {
    pub(crate) az_deg: f64,
    pub(crate) alt_deg: f64,
    pub(crate) total_arcsec: f64,
    pub(crate) x_arcsec: f64,
    pub(crate) y_arcsec: f64,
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

/// The direction the telescope points when a frame solves to this J2000 position at this time.
pub(crate) fn seen(unix: f64, site: Site, ra_hours: f64, dec_deg: f64) -> Dir {
    let (ra, dec) = of_date(unix, ra_hours, dec_deg);
    let (alt, az) = horizontal(unix, site.0, site.1, ra, dec);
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
    let p = pole(site);
    let ((alt, az), (pole_alt, pole_az)) = (alt_az(axis), alt_az(p));
    let (az_deg, alt_deg) = ((az - pole_az + 540.0).rem_euclid(360.0) - 180.0, alt - pole_alt);
    PoleError {
        az_deg,
        alt_deg,
        total_arcsec: angle(axis, p) * 3600.0,
        x_arcsec: az_deg * pole_alt.to_radians().cos() * 3600.0,
        y_arcsec: alt_deg * 3600.0,
    }
}

/// Below this the two knobs move the picture too nearly the same way, or one hardly at all.
const WEAKEST: f64 = 0.2;
/// More than this on one knob between two frames is not believed, degrees.
const MOST_DEG: f64 = 10.0;

/// The turn about the axis that tracking makes in `secs`: the sky turns right-handed about the south pole and left-handed about the
/// north one, and tracking turns the telescope with it.
pub(crate) fn tracked(site: Site, secs: f64) -> f64 {
    secs * if site.0 >= 0.0 { -SIDEREAL } else { SIDEREAL }
}

/// The axis after the knobs were turned, from one direction solved before and one after (each with its time). Tracking is on, so the
/// picture has also turned about the axis since `before`.
pub(crate) fn knob_turn(axis: Dir, before: (Dir, f64), after: (Dir, f64), site: Site) -> Option<Dir> {
    let (from, to) = (before.0, rotate(after.0, axis, -tracked(site, after.1 - before.1)));
    let heading = alt_az(axis).1.to_radians();
    let level = [heading.cos(), -heading.sin(), 0.0];
    // the wedge tilts about a level line square to the axis, then the base turns in azimuth (positive toward the east)
    let turn = |v: Dir, (az, alt): (f64, f64)| rotate(rotate(v, level, alt), [0.0, 0.0, -1.0], az);
    let e1 = unit(cross(from, if from[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] }));
    let e2 = cross(from, e1);
    let on_sky = |v: Dir| [dot(v, e1).to_degrees(), dot(v, e2).to_degrees()];
    let mut knobs = (0.0, 0.0);
    for step in 0..6 {
        let here = on_sky(turn(from, knobs));
        let (da, db) = (on_sky(turn(from, (knobs.0 + 0.01, knobs.1))), on_sky(turn(from, (knobs.0, knobs.1 + 0.01))));
        let [a, c] = [0, 1].map(|i| (da[i] - here[i]) / 0.01);
        let [b, d] = [0, 1].map(|i| (db[i] - here[i]) / 0.01);
        let det = a * d - b * c;
        if step == 0 {
            // the smaller singular value of the 2 by 2 matrix
            let sum = a * a + b * b + c * c + d * d;
            let weakest = ((sum - (sum * sum - 4.0 * det * det).max(0.0).sqrt()) / 2.0).max(0.0).sqrt();
            if weakest < WEAKEST {
                return None;
            }
        }
        let [x, y] = {
            let want = on_sky(to);
            [want[0] - here[0], want[1] - here[1]]
        };
        knobs = (knobs.0 + (d * x - b * y) / det, knobs.1 + (a * y - c * x) / det);
    }
    // the steps may not have landed: then there is no answer, not a wrong one
    let fits = angle(turn(from, knobs), to) < 0.01 && knobs.0.abs() <= MOST_DEG && knobs.1.abs() <= MOST_DEG;
    fits.then(|| turn(axis, knobs))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const NORTH: Site = (45.0, 10.0);
    const SOUTH: Site = (-35.0, 150.0);
    const NOW: f64 = 1_797_984_000.0;

    /// What a solve would answer (J2000 hours and degrees) for a telescope pointing along `d`: the inverse of `seen`.
    fn solved(d: Dir, unix: f64, site: Site) -> (f64, f64) {
        let (apparent, az) = alt_az(d);
        let mut alt = apparent;
        for _ in 0..5 {
            alt = apparent - refraction(alt);
        }
        let (alt, az, lat) = (alt.to_radians(), az.to_radians(), site.0.to_radians());
        let dec = (lat.sin() * alt.sin() + lat.cos() * alt.cos() * az.cos()).asin();
        let ha = (-az.sin() * alt.cos()).atan2(alt.sin() * lat.cos() - alt.cos() * lat.sin() * az.cos());
        let want = (freestar_sun::sidereal_hours(unix, site.1) - ha.to_degrees() / 15.0, dec.to_degrees());
        let mut j = want;
        for _ in 0..5 {
            let got = of_date(unix, j.0, j.1);
            j = ((j.0 + (want.0 - got.0 + 36.0).rem_euclid(24.0) - 12.0).rem_euclid(24.0), j.1 + want.1 - got.1);
        }
        j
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
        let p = frames(a, site, [0.0, 30.0, 60.0]).map(|(ra, dec, t)| seen(t, site, ra, dec));
        pole_error(axis(p, site).unwrap(), site)
    }

    #[test]
    fn a_known_axis_error_is_returned_within_ten_arcseconds() {
        for site in [NORTH, SOUTH] {
            for (az, alt) in [(0.7, -0.4), (-2.0, 1.5), (0.0, 0.0)] {
                let e = measured(mount_axis(az, alt, site), site);
                assert!((e.az_deg - az).abs() * 3600.0 < 10.0 && (e.alt_deg - alt).abs() * 3600.0 < 10.0, "{site:?} {az} {alt}: {} {}", e.az_deg, e.alt_deg);
                let pole_alt = site.0.abs();
                assert!((e.x_arcsec - az * pole_alt.to_radians().cos() * 3600.0).abs() < 60.0 && (e.y_arcsec - alt * 3600.0).abs() < 10.0);
                assert!((e.total_arcsec - angle(mount_axis(az, alt, site), pole(site)) * 3600.0).abs() < 10.0);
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

    #[test]
    fn without_precession_the_error_is_off_by_arcminutes() {
        let a = mount_axis(0.0, 0.0, NORTH);
        let p = frames(a, NORTH, [0.0, 30.0, 60.0]).map(|(ra, dec, t)| {
            let (alt, az) = horizontal(t, NORTH.0, NORTH.1, ra, dec);
            dir(alt + refraction(alt), az)
        });
        assert!(pole_error(axis(p, NORTH).unwrap(), NORTH).total_arcsec > 300.0);
    }

    /// A fixed star followed for ten minutes: the direction the telescope takes when the mount's axis is the true pole.
    fn star(unix: f64) -> Dir {
        let (alt, az) = horizontal(unix, NORTH.0, NORTH.1, 7.0, 20.0);
        dir(alt, az)
    }

    #[test]
    fn tracking_alone_leaves_the_axis_where_it_was() {
        let true_pole = dir(NORTH.0, 0.0);
        let new = knob_turn(true_pole, (star(NOW), NOW), (star(NOW + 600.0), NOW + 600.0), NORTH).unwrap();
        assert!(angle(new, true_pole) * 3600.0 < 5.0, "{}", angle(new, true_pole) * 3600.0);
    }

    /// The knobs as the mount has them: the wedge tilts about a level line square to the axis, then the base turns in azimuth.
    pub(crate) fn turned(v: Dir, a: Dir, az: f64, alt: f64) -> Dir {
        let heading = alt_az(a).1.to_radians();
        rotate(rotate(v, [heading.cos(), -heading.sin(), 0.0], alt), [0.0, 0.0, -1.0], az)
    }

    #[test]
    fn a_knob_turn_is_followed() {
        for site in [NORTH, SOUTH] {
            let a = mount_axis(0.8, -0.5, site);
            let before = dir(40.0, 130.0);
            let want = turned(a, a, 0.5, -0.3);
            // no time passes, so tracking adds nothing
            let new = knob_turn(a, (before, NOW), (turned(before, a, 0.5, -0.3), NOW), site).unwrap();
            assert!(angle(new, want) * 3600.0 < 10.0, "{}", angle(new, want) * 3600.0);
        }
    }

    #[test]
    fn near_the_zenith_the_azimuth_knob_cannot_be_measured() {
        let z = dir(89.0, 45.0);
        assert!(knob_turn(pole(NORTH), (z, NOW), (z, NOW), NORTH).is_none());
    }

    #[test]
    fn due_east_or_west_at_any_height_the_knobs_cannot_be_told_apart() {
        for (alt, az) in [(3.0, 90.0), (45.0, 270.0), (70.0, 92.0)] {
            let v = dir(alt, az);
            assert!(knob_turn(pole(NORTH), (v, NOW), (v, NOW), NORTH).is_none(), "{alt} {az}");
        }
    }

    #[test]
    fn a_turn_too_big_to_be_one_adjustment_gives_no_axis() {
        for site in [NORTH, SOUTH] {
            let a = mount_axis(0.8, -0.5, site);
            let before = dir(40.0, 130.0);
            for (az, alt) in [(-40.0, 0.0), (25.0, 0.0), (0.0, 20.0)] {
                assert!(knob_turn(a, (before, NOW), (turned(before, a, az, alt), NOW), site).is_none(), "{site:?} {az} {alt}");
            }
        }
    }
}
