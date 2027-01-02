// SPDX-License-Identifier: GPL-3.0-or-later
//! Comet stacking (D31): the comet's place in two solved frames gives its motion, taken as even between and around them, and each frame
//! is shifted by what the comet has moved since the reference frame. The comet stays put; the stars trail and the clip takes most out.

use crate::register::{sky_to_pixel, Pose};

/// A comet's motion: where it was (RA, Dec in radians) at two times (seconds).
#[derive(Debug, Clone, Copy)]
pub struct Comet {
    first: (f64, (f64, f64)),
    last: (f64, (f64, f64)),
}

impl Comet {
    /// `None` when the two marks are of the same moment.
    pub fn new(first: (f64, (f64, f64)), last: (f64, (f64, f64))) -> Option<Comet> {
        (first.0 != last.0).then_some(Comet { first, last })
    }

    /// Where the comet is at `time`. Over a night's few degrees at most, RA and Dec are even enough.
    fn at(&self, time: f64) -> (f64, f64) {
        let k = (time - self.first.0) / (self.last.0 - self.first.0);
        let (a, b) = (self.first.1, self.last.1);
        let turn = std::f64::consts::TAU;
        let ra = (b.0 - a.0 + turn / 2.0).rem_euclid(turn) - turn / 2.0;
        (a.0 + k * ra, a.1 + k * (b.1 - a.1))
    }

    /// How far the comet has moved from `from` to `time`, in pixels of the reference frame.
    pub fn shift(&self, reference: &Pose, from: f64, time: f64, width: usize, height: usize) -> (f64, f64) {
        let pixel = |t| {
            let (ra, dec) = self.at(t);
            sky_to_pixel(reference, width, height, ra, dec)
        };
        let (a, b) = (pixel(from), pixel(time));
        (b.0 - a.0, b.1 - a.1)
    }

    /// The comet's speed on the sky, for the person who marked it to judge the marks by.
    pub fn arcsec_per_hour(&self) -> f64 {
        let (a, b) = (self.first.1, self.last.1);
        let ra = (b.0 - a.0 + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
        let d = (ra * ((a.1 + b.1) / 2.0).cos()).hypot(b.1 - a.1);
        d.to_degrees() * 3600.0 * 3600.0 / (self.last.0 - self.first.0).abs()
    }
}

/// `DATE-OBS` (`YYYY-MM-DDTHH:MM:SS[.sss]`) as seconds since 1970.
pub fn seconds(stamp: &str) -> Option<f64> {
    let (date, time) = stamp.trim().split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.split(':').map(|p| p.parse::<f64>().ok());
    let (h, min, s) = (t.next()??, t.next()??, t.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || !(0.0..24.0).contains(&h) || !(0.0..60.0).contains(&min) || !(0.0..61.0).contains(&s) {
        return None;
    }
    // days from the civil date (Hinnant)
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days as f64 * 86_400.0 + h * 3_600.0 + min * 60.0 + s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::register::{pixel_to_sky, Pose};

    fn pose() -> Pose {
        Pose { ra_deg: 10.0, dec_deg: 20.0, roll_deg: 30.0, scale_arcsec_per_px: 2.4 }
    }

    #[test]
    fn a_time_stamp_is_read_to_the_second_and_across_midnight() {
        assert_eq!(seconds("1970-01-02T00:00:01"), Some(86_401.0));
        assert_eq!(seconds("2027-01-02T00:00:00.500").unwrap() - seconds("2027-01-01T23:59:59").unwrap(), 1.5);
        assert_eq!(seconds("2027-13-02T00:00:00"), None);
        assert_eq!(seconds("yesterday"), None);
    }

    #[test]
    fn the_comet_moves_evenly_between_the_two_marks_and_on_past_them() {
        let (w, h) = (1080, 1920);
        let c = Comet::new((100.0, pixel_to_sky(&pose(), w, h, 500.0, 900.0)), (200.0, pixel_to_sky(&pose(), w, h, 540.0, 880.0))).unwrap();
        for (t, want) in [(100.0, (0.0, 0.0)), (150.0, (20.0, -10.0)), (300.0, (80.0, -40.0))] {
            let (dx, dy) = c.shift(&pose(), 100.0, t, w, h);
            assert!((dx - want.0).abs() < 0.01 && (dy - want.1).abs() < 0.01, "at {t}: {dx} {dy}");
        }
        // 44.72 pixels of 2.4 arcsec in 100 s
        assert!((c.arcsec_per_hour() - 44.7214 * 2.4 * 36.0).abs() < 1.0, "{}", c.arcsec_per_hour());
    }

    #[test]
    fn two_marks_at_one_moment_are_no_motion() {
        assert!(Comet::new((5.0, (0.1, 0.2)), (5.0, (0.2, 0.2))).is_none());
    }
}
