// SPDX-License-Identifier: GPL-3.0-or-later
//! The Moon button's centering (design `2026-12-20-moon-button-design.md`): where the disc is in a frame, and how far to move the mount to put
//! it in the middle. The map from the mount's moves to the picture's shifts is measured with two small test moves, so nothing about the
//! mount's mode (alt-az or EQ), the camera's roll or the picture's handedness is assumed.
use serde_json::Value;

/// The exposure (ms) of the frame the disc is looked for in: the lowest the view daemon takes. The Moon is bright at it, a glow is not.
pub(crate) const FRAME_MS: u64 = 1;
/// Within this many degrees of the middle the disc counts as centered (the picture is 0.71 by 1.27 degrees, the Moon half a degree across).
pub(crate) const CENTERED_DEG: f64 = 0.05;
/// How far the two test moves go, in degrees on the sky.
pub(crate) const PROBE_DEG: f64 = 0.1;
/// The most moves toward the middle before the goto gives up where it is. On the unit (2026-12-22) a disc that started cut by the edge
/// came from 0.87 to 0.19 degree in six, the first ones falling far short.
pub(crate) const PASSES: usize = 12;
/// The search for a disc that is not in the frame: rings of eight places this far (degrees) from the computed one, nearest first.
pub(crate) const RINGS_DEG: [f64; 2] = [0.6, 1.2];

/// A recovery field is on the meridian this many degrees of Dec from the zenith's, the zenith first: a star field well above the horizon.
pub(crate) const REFERENCE_DEG: f64 = 55.0;
/// A recovery field is at least this far (degrees) from the Moon, whose glow hides the stars.
pub(crate) const KEEP_FROM_MOON_DEG: f64 = 50.0;
/// The exposure (ms) of the recovery frame, a goto's 2 s. A Moon view does not survive a jump from its short exposure to 4 s or more (on the
/// unit no frame came and the view failed).
pub(crate) const REFERENCE_EXPOSURE_MS: u64 = 2000;

/// What the stack daemon's `find_disc` saw: the disc's centroid and the picture's size, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Seen {
    pub(crate) cx: f64,
    pub(crate) cy: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) touches_edge: bool,
}

impl Seen {
    /// `None` when the reply says no disc (or is not a `find_disc` answer).
    pub(crate) fn from_reply(result: &Value) -> Option<Seen> {
        (result["found"] == true).then_some(())?;
        Some(Seen {
            cx: result["cx"].as_f64()?,
            cy: result["cy"].as_f64()?,
            width: result["width"].as_f64()?,
            height: result["height"].as_f64()?,
            touches_edge: result["touches_edge"].as_bool()?,
        })
    }

    /// How far (pixels) the disc has to move to be in the middle of the picture.
    pub(crate) fn shift(&self) -> (f64, f64) {
        (self.width / 2.0 - self.cx, self.height / 2.0 - self.cy)
    }
}

/// How the disc moves in the picture (pixels) for a move of the mount along RA and along Dec (degrees on the sky).
#[derive(Debug)]
pub(crate) struct Map {
    along_ra: (f64, f64),
    along_dec: (f64, f64),
}

impl Map {
    /// From the disc seen before and after a move of `step` degrees along RA and then one along Dec. `None` when the two moves do not shift the disc
    /// in clearly different directions (they would not tell the two axes apart).
    pub(crate) fn from_probes(base: Seen, after_ra: Seen, after_dec: Seen, step: f64) -> Option<Map> {
        let per = |s: Seen| ((s.cx - base.cx) / step, (s.cy - base.cy) / step);
        let (along_ra, along_dec) = (per(after_ra), per(after_dec));
        let (a, d) = (along_ra.0.hypot(along_ra.1), along_dec.0.hypot(along_dec.1));
        let det = along_ra.0 * along_dec.1 - along_ra.1 * along_dec.0;
        (a > 0.0 && d > 0.0 && det.abs() >= 0.2 * a * d).then_some(Map { along_ra, along_dec })
    }

    /// The move of the mount (degrees along RA, degrees of Dec) that shifts the disc by `shift` pixels.
    pub(crate) fn mount_move(&self, shift: (f64, f64)) -> (f64, f64) {
        let det = self.along_ra.0 * self.along_dec.1 - self.along_ra.1 * self.along_dec.0;
        ((shift.0 * self.along_dec.1 - shift.1 * self.along_dec.0) / det, (self.along_ra.0 * shift.1 - self.along_ra.1 * shift.0) / det)
    }
}

/// The eight places on a ring of `radius` degrees (along RA, along Dec): the four directions and the four diagonals.
pub(crate) fn ring(radius: f64) -> [(f64, f64); 8] {
    let s = radius * std::f64::consts::FRAC_1_SQRT_2;
    [(radius, 0.0), (-radius, 0.0), (0.0, radius), (0.0, -radius), (s, s), (-s, s), (s, -s), (-s, -s)]
}

/// A place on the sky moved by degrees along RA and of Dec: the (RA in hours, Dec in degrees) the mount is sent to.
pub(crate) fn moved(from: (f64, f64), along_ra: f64, dec: f64) -> (f64, f64) {
    let cos = from.1.to_radians().cos().max(0.05);
    ((from.0 + along_ra / (15.0 * cos)).rem_euclid(24.0), (from.1 + dec).clamp(-90.0, 90.0))
}

/// A star field to sync the mount on when the Moon's disc cannot be found, for a sky at local sidereal time `lst` (hours) and latitude `lat`:
/// the zenith, else a field on the meridian `REFERENCE_DEG` of Dec north or south of it (over the pole when that passes 90 degrees). The first
/// at least `KEEP_FROM_MOON_DEG` from the Moon (RA hours, Dec); when none is, the farthest. Nothing here needs an altitude or an azimuth.
pub(crate) fn reference_field(lst: f64, lat: f64, moon: (f64, f64)) -> (f64, f64) {
    let over = |dec: f64| if dec.abs() <= 90.0 { (lst, dec) } else { ((lst + 12.0).rem_euclid(24.0), dec.signum() * (180.0 - dec.abs())) };
    let candidates = [(lst, lat), over(lat + REFERENCE_DEG), over(lat - REFERENCE_DEG)];
    let apart = |c: &(f64, f64)| freestar_sun::separation((c.0 * 15.0, c.1), (moon.0 * 15.0, moon.1));
    candidates
        .iter()
        .find(|c| apart(c) >= KEEP_FROM_MOON_DEG)
        .or_else(|| candidates.iter().max_by(|a, b| apart(a).total_cmp(&apart(b))))
        .copied()
        .unwrap_or((lst, lat))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(cx: f64, cy: f64) -> Seen {
        Seen { cx, cy, width: 1080.0, height: 1920.0, touches_edge: false }
    }

    #[test]
    fn the_map_is_read_from_two_test_moves_whatever_the_roll_or_handedness() {
        // a picture turned 30 degrees and mirrored: 1500 pixels a degree
        let (c, s) = (30f64.to_radians().cos() * 1500.0, 30f64.to_radians().sin() * 1500.0);
        let show = |a: f64, d: f64| seen(540.0 - (c * a - s * d), 960.0 + (s * a + c * d));
        // the disc is (0.4, -0.3) degrees off the pointing, so each test move of the mount (+0.1) takes that much off it
        let map = Map::from_probes(show(0.4, -0.3), show(0.3, -0.3), show(0.4, -0.4), 0.1).expect("a map");
        // the mount has to go where the disc is
        let (a, d) = map.mount_move(show(0.4, -0.3).shift());
        assert!((a - 0.4).abs() < 1e-6 && (d + 0.3).abs() < 1e-6, "{a} {d}");
    }

    #[test]
    fn two_moves_that_shift_the_disc_the_same_way_make_no_map() {
        assert!(Map::from_probes(seen(500.0, 900.0), seen(600.0, 900.0), seen(700.0, 900.0), 0.1).is_none());
        assert!(Map::from_probes(seen(500.0, 900.0), seen(500.0, 900.0), seen(500.0, 1000.0), 0.1).is_none(), "RA did not move it");
    }

    #[test]
    fn a_reply_without_a_disc_is_not_seen() {
        assert_eq!(Seen::from_reply(&serde_json::json!({"found": false})), None);
        assert_eq!(Seen::from_reply(&serde_json::json!(0)), None);
        assert!(Seen::from_reply(&serde_json::json!({"found": true, "cx": 1.0, "cy": 2.0, "width": 1080, "height": 1920, "touches_edge": false})).is_some());
    }

    #[test]
    fn a_move_along_ra_is_wider_in_hours_the_nearer_the_pole() {
        let (ra, dec) = moved((6.0, 60.0), 0.3, 0.1);
        assert!((ra - 6.0 - 0.3 / (15.0 * 0.5)).abs() < 1e-6 && (dec - 60.1).abs() < 1e-9, "{ra} {dec}");
        assert!((moved((23.99, 0.0), 0.3, 0.0).0 - (23.99 + 0.02 - 24.0)).abs() < 1e-9, "wraps past 24 hours");
    }

    #[test]
    fn the_reference_field_is_the_zenith_unless_the_moon_is_near_it_and_never_within_fifty_degrees_of_the_moon() {
        let (lst, lat) = (5.0, 40.0);
        // the Moon low in the east, 90 degrees from the zenith: the zenith will do
        assert_eq!(reference_field(lst, lat, (11.0, 0.0)), (lst, lat));
        // the Moon at the zenith, and near it (several places): another field on the meridian, 50 degrees or more from the Moon
        for moon in [(lst, lat), (lst + 0.5, lat + 3.0), (lst - 1.0, lat - 10.0)] {
            let field = reference_field(lst, lat, moon);
            assert_ne!(field, (lst, lat), "{moon:?}");
            let ra_off = (field.0 - lst).rem_euclid(12.0);
            assert!(!(1e-9..=12.0 - 1e-9).contains(&ra_off) && field.1.abs() <= 90.0, "on the meridian, either side of the pole: {field:?}");
            assert!(freestar_sun::separation((field.0 * 15.0, field.1), (moon.0 * 15.0, moon.1)) >= KEEP_FROM_MOON_DEG, "{field:?} {moon:?}");
        }
    }

    #[test]
    fn a_ring_is_eight_places_at_its_radius() {
        assert!(ring(0.6).iter().all(|(a, d): &(f64, f64)| (a.hypot(*d) - 0.6).abs() < 1e-9));
    }
}
