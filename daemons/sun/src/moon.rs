// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the Moon is from the clock and the site, so the Moon button knows where to point. The almanac's low-precision series (a few
//! tenths of a degree) plus the parallax, which at the Moon is about a degree: the disc is centered from the picture afterwards.

/// The Moon's right ascension (hours) and declination (degrees) of date, seen from a site (latitude, longitude east in degrees).
pub fn topocentric(unix_secs: f64, lat_deg: f64, lon_deg: f64) -> (f64, f64) {
    let days = unix_secs / 86_400.0 + 2_440_587.5 - 2_451_545.0;
    let t = days / 36_525.0;
    let sin = |a: f64, b: f64| (a + b * t).to_radians().sin();
    let cos = |a: f64, b: f64| (a + b * t).to_radians().cos();
    // ecliptic longitude and latitude, and the horizontal parallax, in degrees (the Astronomical Almanac's low-precision series)
    let lon = 218.32 + 481_267.881 * t + 6.29 * sin(135.0, 477_198.87) - 1.27 * sin(259.3, -413_335.36) + 0.66 * sin(235.7, 890_534.22)
        + 0.21 * sin(269.9, 954_397.74) - 0.19 * sin(357.5, 35_999.05) - 0.11 * sin(186.5, 966_404.03);
    let lat = 5.13 * sin(93.3, 483_202.02) + 0.28 * sin(228.2, 960_400.89) - 0.28 * sin(318.3, 6_003.15) - 0.17 * sin(217.6, -407_332.21);
    let parallax = 0.9508 + 0.0518 * cos(135.0, 477_198.87) + 0.0095 * cos(259.3, -413_335.36) + 0.0078 * cos(235.7, 890_534.22)
        + 0.0028 * cos(269.9, 954_397.74);
    let (lon, lat) = (lon.to_radians(), lat.to_radians());
    // the Moon's place in Earth radii, equatorial axes of date
    let distance = 1.0 / parallax.to_radians().sin();
    let (l, m, n) = (lat.cos() * lon.cos(), 0.9175 * lat.cos() * lon.sin() - 0.3978 * lat.sin(), 0.3978 * lat.cos() * lon.sin() + 0.9175 * lat.sin());
    // the site, on a spherical Earth (the flattening moves the answer by a few thousandths of a degree)
    let gmst = 280.460_618_37 + 360.985_647_366_29 * days;
    let (phi, theta) = (lat_deg.to_radians(), (gmst + lon_deg).to_radians());
    let (x, y, z) = (distance * l - phi.cos() * theta.cos(), distance * m - phi.cos() * theta.sin(), distance * n - phi.sin());
    ((y.atan2(x).to_degrees().rem_euclid(360.0)) / 15.0, (z / (x * x + y * y + z * z).sqrt()).asin().to_degrees())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::separation;

    // astropy (the Moon's geocentric place minus the site's own GCRS position, equinox of date) for made-up sites
    const REFERENCE: [(f64, f64, f64, f64, f64); 6] = [
        (40.0, -100.0, 1_766_300_000.0, 18.9728, -27.2491),
        (40.0, -100.0, 1_774_017_960.0, 1.2247, 10.6422),
        (40.0, -100.0, 1_782_030_240.0, 11.4983, 0.3577),
        (40.0, -10.0, 1_766_300_000.0, 19.0342, -27.4966),
        (40.0, -10.0, 1_774_017_960.0, 1.1631, 10.7528),
        (40.0, -10.0, 1_782_030_240.0, 11.5648, 0.3564),
    ];

    #[test]
    fn the_moon_is_where_the_almanac_has_it() {
        for (lat, lon, t, ra, dec) in REFERENCE {
            let (r, d) = topocentric(t, lat, lon);
            let off = separation((r * 15.0, d), (ra * 15.0, dec));
            assert!(off < 0.3, "{t} at {lon}: {off} degrees off ({r} {d})");
        }
    }

    #[test]
    fn parallax_moves_it_about_a_degree() {
        let (a, b) = (topocentric(1_766_300_000.0, 40.0, -100.0), topocentric(1_766_300_000.0, 40.0, -10.0));
        assert!(separation((a.0 * 15.0, a.1), (b.0 * 15.0, b.1)) > 0.5);
    }
}
