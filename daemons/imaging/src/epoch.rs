// SPDX-License-Identifier: GPL-3.0-or-later
//! Coordinates of date to J2000. Stock's mount and app coordinates (`scope_get_equ_coord`, `target_ra_dec`) are of date; the solver and
//! the catalog are J2000 (`docs/validation/sky-night-2026-12-13.md`: 0.4 degrees apart in 2026).

/// Unix seconds of J2000.0 (2000-01-01 12:00 TT, taken as UT: the difference is a minute, 0.0003 degrees of precession at most).
const J2000_UNIX: f64 = 946_728_000.0;

/// J2000 to the mean equator and equinox of date, IAU 1976 (Meeus, "Astronomical Algorithms", 21.2). Degrees in, degrees out.
pub fn of_date(ra: f64, dec: f64, unix_secs: f64) -> (f64, f64) {
    let t = (unix_secs - J2000_UNIX) / (86_400.0 * 36_525.0);
    let arcsec = std::f64::consts::PI / (180.0 * 3600.0);
    let zeta = (2306.2181 * t + 0.30188 * t * t + 0.017998 * t * t * t) * arcsec;
    let z = (2306.2181 * t + 1.09468 * t * t + 0.018203 * t * t * t) * arcsec;
    let theta = (2004.3109 * t - 0.42665 * t * t - 0.041833 * t * t * t) * arcsec;
    let (a0, d0) = (ra.to_radians(), dec.to_radians());
    let a = d0.cos() * (a0 + zeta).sin();
    let b = theta.cos() * d0.cos() * (a0 + zeta).cos() - theta.sin() * d0.sin();
    let c = theta.sin() * d0.cos() * (a0 + zeta).cos() + theta.cos() * d0.sin();
    ((a.atan2(b) + z).to_degrees().rem_euclid(360.0), c.clamp(-1.0, 1.0).asin().to_degrees())
}

/// A frame's J2000 roll (degrees) as a roll of date: its pixel rows run toward -(cos r east + sin r north), and a point that way is
/// precessed along with the center.
pub fn roll_of_date(ra: f64, dec: f64, roll: f64, unix_secs: f64) -> f64 {
    let (s, c) = roll.to_radians().sin_cos();
    let step = 0.05;
    let (ra1, dec1) = of_date(ra, dec, unix_secs);
    let (ra2, dec2) = of_date(ra - c * step / dec.to_radians().cos().max(0.01), dec - s * step, unix_secs);
    let east = ((ra2 - ra1 + 180.0).rem_euclid(360.0) - 180.0) * dec1.to_radians().cos();
    (-(dec2 - dec1)).atan2(-east).to_degrees()
}

/// A position of date (degrees) as J2000, by inverting `of_date` (the shift is under a degree, so three passes settle it).
pub fn to_j2000(ra: f64, dec: f64, unix_secs: f64) -> (f64, f64) {
    let (mut r, mut d) = (ra, dec);
    for _ in 0..4 {
        let (fr, fd) = of_date(r, d, unix_secs);
        r -= (fr - ra + 180.0).rem_euclid(360.0) - 180.0;
        d -= fd - dec;
    }
    (r.rem_euclid(360.0), d)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-13 12:00 UT, the night the offsets were measured.
    const NIGHT: f64 = 1_797_163_200.0;

    #[test]
    fn the_pleiades_move_as_measured_on_the_sky() {
        // The solved J2000 center sat 0.395 degrees lower in RA and 0.063 lower in Dec than the position handed to stock.
        let (ra, dec) = to_j2000(56.75, 24.12, NIGHT);
        assert!((56.75 - ra - 0.395).abs() < 0.02, "ra shift {}", 56.75 - ra);
        assert!((24.12 - dec - 0.07).abs() < 0.02, "dec shift {}", 24.12 - dec);
    }

    #[test]
    fn j2000_itself_is_unchanged() {
        let (ra, dec) = to_j2000(10.0, -20.0, J2000_UNIX);
        assert!((ra - 10.0).abs() < 1e-9 && (dec + 20.0).abs() < 1e-9);
    }

    #[test]
    fn it_inverts_the_forward_precession() {
        for (ra, dec) in [(0.5, 10.0), (359.9, -45.0), (180.0, 70.0), (90.0, -80.0)] {
            let (fr, fd) = of_date(ra, dec, NIGHT);
            let (br, bd) = to_j2000(fr, fd, NIGHT);
            assert!(((br - ra + 180.0).rem_euclid(360.0) - 180.0).abs() < 1e-6 && (bd - dec).abs() < 1e-6, "{ra} {dec} -> {br} {bd}");
        }
    }

    #[test]
    fn right_ascension_wraps_at_the_zero_meridian() {
        let (ra, _) = to_j2000(0.1, 5.0, NIGHT);
        assert!(ra > 359.0 && ra < 360.0, "{ra}");
    }
}
