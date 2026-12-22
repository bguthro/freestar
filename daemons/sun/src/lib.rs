// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the Sun is, so that a goto never slews near it. From the time alone (the almanac's low-precision solar coordinates, good
//! to 0.01 degrees): the observing site is not needed and never read. The Moon (`moon`) is the one thing here that takes a site, as
//! arguments: it never reads or keeps one.

pub mod moon;

/// How close to the Sun a goto may point, in degrees.
const KEEP_AWAY: f64 = 30.0;

/// The Sun's right ascension and declination of date, in degrees.
pub fn position(unix_secs: f64) -> (f64, f64) {
    // days since J2000.0
    let n = unix_secs / 86_400.0 + 2_440_587.5 - 2_451_545.0;
    let mean_longitude = 280.460 + 0.985_647_4 * n;
    let anomaly = (357.528 + 0.985_600_3 * n).to_radians();
    let ecliptic = (mean_longitude + 1.915 * anomaly.sin() + 0.020 * (2.0 * anomaly).sin()).to_radians();
    let obliquity = (23.439 - 0.000_000_4 * n).to_radians();
    let ra = (obliquity.cos() * ecliptic.sin()).atan2(ecliptic.cos());
    (ra.to_degrees().rem_euclid(360.0), (obliquity.sin() * ecliptic.sin()).asin().to_degrees())
}

/// The angle between two positions given as (RA, Dec) in degrees.
pub fn separation(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (d1, d2) = (a.1.to_radians(), b.1.to_radians());
    let cos = d1.sin() * d2.sin() + d1.cos() * d2.cos() * (a.0 - b.0).to_radians().cos();
    cos.clamp(-1.0, 1.0).acos().to_degrees()
}

/// The Sun's altitude in degrees (its center, no refraction) at a site, latitude and longitude east. The daylight check of a plan.
pub fn altitude(unix_secs: f64, lat_deg: f64, lon_deg: f64) -> f64 {
    let (ra, dec) = position(unix_secs);
    let gmst = 280.460_618_37 + 360.985_647_366_29 * (unix_secs / 86_400.0 + 2_440_587.5 - 2_451_545.0);
    let (lat, dec, ha) = (lat_deg.to_radians(), dec.to_radians(), (gmst + lon_deg - ra).to_radians());
    (lat.sin() * dec.sin() + lat.cos() * dec.cos() * ha.cos()).clamp(-1.0, 1.0).asin().to_degrees()
}

/// The local mean sidereal time in hours (0 to 24) at a longitude east: the right ascension that is on the meridian.
pub fn sidereal_hours(unix_secs: f64, lon_deg: f64) -> f64 {
    let gmst = 280.460_618_37 + 360.985_647_366_29 * (unix_secs / 86_400.0 + 2_440_587.5 - 2_451_545.0);
    ((gmst + lon_deg) / 15.0).rem_euclid(24.0)
}

/// The altitude and azimuth in degrees (no refraction) of a position (RA in hours, Dec in degrees, both of date, as the mount gives them)
/// at a site, latitude and longitude east. The azimuth runs from north through east, 0 to 360: the mount's `:GZ#` convention.
pub fn horizontal(unix_secs: f64, lat_deg: f64, lon_deg: f64, ra_hours: f64, dec_deg: f64) -> (f64, f64) {
    let ha = ((sidereal_hours(unix_secs, lon_deg) - ra_hours) * 15.0).to_radians();
    let (lat, dec) = (lat_deg.to_radians(), dec_deg.to_radians());
    let alt = (lat.sin() * dec.sin() + lat.cos() * dec.cos() * ha.cos()).clamp(-1.0, 1.0).asin();
    let az = (-dec.cos() * ha.sin()).atan2(dec.sin() * lat.cos() - dec.cos() * lat.sin() * ha.cos());
    (alt.to_degrees(), az.to_degrees().rem_euclid(360.0))
}

/// Whether a target (RA in hours, as the app and the mount give it) is too close to the Sun to slew to.
pub fn near_sun(ra_hours: f64, dec: f64, unix_secs: f64) -> bool {
    separation((ra_hours * 15.0, dec), position(unix_secs)) < KEEP_AWAY
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_altitude_follows_the_hour_angle() {
        // March equinox 14:46 UTC: local noon at 40 degrees west, local midnight at 140 degrees east (made-up sites)
        assert!(altitude(1_774_017_960.0, 0.0, -40.0) > 87.0);
        assert!(altitude(1_774_017_960.0, 0.0, 140.0) < -87.0);
        // June solstice 08:24 UTC at the Greenwich meridian on the equator: hour angle about -54 degrees, declination 23.4
        assert!((altitude(1_782_030_240.0, 0.0, 0.0) - 32.6).abs() < 1.5);
    }

    #[test]
    fn the_sidereal_time_puts_the_sun_on_the_meridian_at_local_noon() {
        // March equinox 14:46 UTC, 40 degrees west: local noon, the Sun (RA about 0 h) is on the meridian
        let h = sidereal_hours(1_774_017_960.0, -40.0);
        assert!(!(0.1..=23.9).contains(&h), "{h}");
        // twelve hours later the meridian holds RA 12 h
        assert!((sidereal_hours(1_774_017_960.0 + 43_200.0, -40.0) - 12.0).abs() < 0.1);
    }

    #[test]
    fn the_sun_is_where_the_almanac_has_it() {
        let (ra, dec) = position(1_774_017_960.0); // March equinox 2026
        assert!(separation((ra, dec), (0.0, 0.0)) < 0.2, "{ra} {dec}");
        let (ra, dec) = position(1_782_030_240.0); // June solstice 2026
        assert!(separation((ra, dec), (90.0, 23.44)) < 0.2, "{ra} {dec}");
    }

    #[test]
    fn thirty_degrees_around_the_sun_is_refused_and_no_more() {
        let t = 1_774_017_960.0;
        assert!(near_sun(0.0, 0.0, t) && near_sun(0.0, 29.0, t) && near_sun(22.1, 0.0, t));
        assert!(!near_sun(0.0, 31.0, t) && !near_sun(12.0, 0.0, t));
    }

    #[test]
    fn horizontal_puts_a_known_pose_at_the_right_altitude_and_azimuth() {
        // made-up site: latitude 0, 40 degrees west; March equinox 14:46 UTC, local sidereal time about 0 h
        let t = 1_774_017_960.0;
        // RA 21 h, Dec 0: three hours past the meridian, due west at 45 degrees
        let (alt, az) = horizontal(t, 0.0, -40.0, 21.0, 0.0);
        assert!((alt - 45.0).abs() < 0.5 && (az - 270.0).abs() < 0.5, "{alt} {az}");
        // on the meridian at latitude 40, Dec 10: due south, altitude 60
        let (alt, az) = horizontal(t, 40.0, -40.0, sidereal_hours(t, -40.0), 10.0);
        assert!((alt - 60.0).abs() < 0.5 && (az - 180.0).abs() < 0.5, "{alt} {az}");
        // six hours east of the meridian on the equator, Dec 0: on the horizon, due east
        let (alt, az) = horizontal(t, 0.0, -40.0, sidereal_hours(t, -40.0) + 6.0, 0.0);
        assert!(alt.abs() < 0.5 && (az - 90.0).abs() < 0.5, "{alt} {az}");
    }

    #[test]
    fn horizontal_agrees_with_the_suns_altitude() {
        let t = 1_782_030_240.0;
        let (ra, dec) = position(t);
        let (alt, _) = horizontal(t, 35.0, 10.0, ra / 15.0, dec);
        assert!((alt - altitude(t, 35.0, 10.0)).abs() < 1e-6);
    }
}
