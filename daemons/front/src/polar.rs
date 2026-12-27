// SPDX-License-Identifier: GPL-3.0-or-later
//! The three-point sequence of polar alignment, with its retries (design `2026-12-23-polar-alignment-design.md`). It drives the mount and
//! camera through `Ops`, so it is tested without them; the app's side is part 2.
#![allow(dead_code)] // wired to the app in part 2
use crate::polar_math::{angle, axis, knob_turn, rotate, tracked, Dir, Site};

/// What the sequence needs done. Offsets are degrees round the polar axis from the start, positive away from the meridian.
pub(crate) trait Ops {
    fn turn_to(&mut self, offset_deg: f64) -> bool;
    /// A frame solved where the telescope is now: the direction and its time.
    fn take(&mut self) -> Option<(Dir, f64)>;
    /// Whether the Sun, meridian and horizon rules let the telescope go there.
    fn allowed(&self, offset_deg: f64) -> bool;
    fn canceled(&self) -> bool;
    fn retrying(&mut self, count: u32);
}

#[derive(Debug, PartialEq)]
pub(crate) enum Stop {
    Canceled,
    Solve,
    Mount,
}

const ALTERNATES: u32 = 4;

/// Three solved directions, each with its time.
pub(crate) type Points = [(Dir, f64); 3];

/// Another spot after a failed one: further round in half steps from the farthest tried, then past the start on the other side; never
/// within half a step of a solved point, so the circle stays well defined.
pub(crate) fn next_spot(step: f64, tried: &[f64], good: &[f64], allowed: &dyn Fn(f64) -> bool) -> Option<f64> {
    let half = step / 2.0;
    let far = tried.iter().copied().fold(0.0, f64::max);
    let near = tried.iter().copied().fold(0.0, f64::min);
    let out = (1..).map(move |i| far + half * f64::from(i)).take_while(|&c| c <= 180.0);
    let back = (1..).map(move |i| near - half * f64::from(i)).take_while(|&c| c >= -180.0);
    out.chain(back).find(|&c| good.iter().all(|g| (c - g).abs() >= half) && allowed(c))
}

/// Where to do the knob adjustment: the offset nearest the third point where both knobs can be told apart, predicted from the points.
pub(crate) fn measurable_spot(points: Points, offsets: [f64; 3], site: Site, allowed: &dyn Fn(f64) -> bool) -> Option<f64> {
    let axis = axis(points.map(|p| p.0), site)?;
    let [_, second, third] = points;
    // which way round a rising offset turns, seen in the last move once tracking is taken out
    let moved = rotate(third.0, axis, -tracked(site, third.1 - second.1));
    let turned = |way: f64| rotate(second.0, axis, way * (offsets[2] - offsets[1]));
    let way = if angle(turned(1.0), moved) <= angle(turned(-1.0), moved) { 1.0 } else { -1.0 };
    (0..=36).flat_map(|i| [f64::from(i) * 5.0, f64::from(i) * -5.0]).map(|d| (offsets[2] + d, d)).find_map(|(spot, d)| {
        let there = (rotate(third.0, axis, way * d), third.1);
        (spot.abs() <= 180.0 && allowed(spot) && knob_turn(axis, there, there, site).is_some()).then_some(spot)
    })
}

/// The three points and how far round each was taken.
pub(crate) fn measure(ops: &mut dyn Ops, step: f64) -> Result<(Points, [f64; 3]), Stop> {
    let (mut points, mut good, mut tried) = (Vec::new(), Vec::<f64>::new(), Vec::<f64>::new());
    let (mut at, mut alternates, mut retries, mut moving_on) = (0.0, 0, 0, false);
    loop {
        let planned = good.iter().copied().reduce(f64::max).map_or(0.0, |g| g + step);
        let spot = if !moving_on && !tried.contains(&planned) && ops.allowed(planned) {
            planned
        } else {
            next_spot(step, &tried, &good, &|c| ops.allowed(c)).ok_or(Stop::Solve)?
        };
        if ops.canceled() {
            return Err(Stop::Canceled);
        }
        if spot != at {
            if !ops.turn_to(spot) {
                return Err(Stop::Mount);
            }
            at = spot;
        }
        tried.push(spot);
        let mut point = ops.take();
        if point.is_none() {
            retries += 1;
            ops.retrying(retries);
            if ops.canceled() {
                return Err(Stop::Canceled);
            }
            point = ops.take();
        }
        moving_on = point.is_none();
        match point {
            Some(p) => {
                points.push(p);
                good.push(spot);
                if let ([a, b, c], [x, y, z]) = (&points[..], &good[..]) {
                    return Ok(([*a, *b, *c], [*x, *y, *z]));
                }
            }
            None if alternates == ALTERNATES => return Err(Stop::Solve),
            None => {
                alternates += 1;
                retries += 1;
                ops.retrying(retries);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::polar_math::dir;

    /// A telescope whose takes fail as scripted: `bad` holds (offset, how many times its take fails).
    struct Fake {
        at: f64,
        turns: Vec<f64>,
        bad: Vec<(f64, u32)>,
        limit: f64,
        retries: Vec<u32>,
        stop_at_retry: bool,
    }

    fn fake(bad: &[(f64, u32)]) -> Fake {
        Fake { at: 0.0, turns: vec![], bad: bad.to_vec(), limit: 180.0, retries: vec![], stop_at_retry: false }
    }

    impl Ops for Fake {
        fn turn_to(&mut self, offset: f64) -> bool {
            self.at = offset;
            self.turns.push(offset);
            true
        }
        fn take(&mut self) -> Option<(Dir, f64)> {
            let at = self.at;
            if let Some(b) = self.bad.iter_mut().find(|b| b.0 == at && b.1 > 0) {
                b.1 -= 1;
                return None;
            }
            Some(([at, 0.0, 0.0], 0.0))
        }
        fn allowed(&self, offset: f64) -> bool {
            offset <= self.limit
        }
        fn canceled(&self) -> bool {
            self.stop_at_retry && !self.retries.is_empty()
        }
        fn retrying(&mut self, count: u32) {
            self.retries.push(count);
        }
    }

    /// The offsets returned, which the fake also writes into each point's direction.
    fn offsets(r: Result<(Points, [f64; 3]), Stop>) -> Vec<f64> {
        let (points, at) = r.unwrap();
        assert_eq!(points.map(|p| p.0[0]), at);
        at.to_vec()
    }

    const NORTH: Site = (45.0, 10.0);
    const SOUTH: Site = (-35.0, 150.0);

    /// Three points 30 degrees apart round the pole, the last one looking along `az`; `way` is which way round a rising offset turns.
    fn around(site: Site, az: f64, way: f64) -> (Points, [f64; 3], Dir) {
        let (pole_alt, pole_az) = (site.0.abs(), if site.0 >= 0.0 { 0.0 } else { 180.0 });
        let axis = dir(pole_alt, pole_az);
        let third = dir(40.0, az);
        ([-60.0, -30.0, 0.0].map(|back| (rotate(third, axis, way * back), 0.0)), [0.0, 30.0, 60.0], axis)
    }

    fn usable(axis: Dir, v: Dir, site: Site) -> bool {
        knob_turn(axis, (v, 0.0), (v, 0.0), site).is_some()
    }

    #[test]
    fn a_usable_third_point_needs_no_move() {
        // well away from the pole, where the three points are far enough apart for a circle
        for (site, az) in [(NORTH, 150.0), (SOUTH, 30.0)] {
            let (points, at, _) = around(site, az, 1.0);
            assert_eq!(measurable_spot(points, at, site, &|_| true), Some(60.0));
        }
    }

    #[test]
    fn a_third_point_due_east_turns_to_the_nearest_usable_one() {
        for (site, way) in [(NORTH, 1.0), (NORTH, -1.0), (SOUTH, 1.0), (SOUTH, -1.0)] {
            let (points, at, axis) = around(site, 90.0, way);
            assert!(!usable(axis, points[2].0, site));
            let spot = measurable_spot(points, at, site, &|_| true).unwrap();
            assert!(spot != 60.0 && (spot - 60.0).abs() <= 45.0, "{site:?} {way}: {spot}");
            assert!(usable(axis, rotate(points[2].0, axis, way * (spot - 60.0)), site), "{site:?} {way}: {spot}");
            // nothing nearer would have done
            let nearer = (spot - 60.0).abs() - 5.0;
            assert!([-nearer, nearer].iter().all(|d| *d == 0.0 || !usable(axis, rotate(points[2].0, axis, way * d), site)));
        }
    }

    #[test]
    fn a_limit_is_obeyed_and_no_allowed_spot_is_none() {
        let (points, at, _) = around(NORTH, 90.0, 1.0);
        let spot = measurable_spot(points, at, NORTH, &|o| o < 60.0).unwrap();
        assert!(spot < 60.0);
        assert_eq!(measurable_spot(points, at, NORTH, &|_| false), None);
    }

    #[test]
    fn three_good_points_turn_twice() {
        let mut f = fake(&[]);
        assert_eq!(offsets(measure(&mut f, 30.0)), [0.0, 30.0, 60.0]);
        assert_eq!((f.turns, f.retries), (vec![30.0, 60.0], vec![]));
    }

    #[test]
    fn a_point_that_fails_once_is_retaken_where_it_is() {
        let mut f = fake(&[(30.0, 1)]);
        assert_eq!(offsets(measure(&mut f, 30.0)), [0.0, 30.0, 60.0]);
        assert_eq!((f.turns, f.retries), (vec![30.0, 60.0], vec![1]));
    }

    #[test]
    fn a_point_that_fails_twice_moves_half_a_step_on() {
        let mut f = fake(&[(30.0, 2)]);
        assert_eq!(offsets(measure(&mut f, 30.0)), [0.0, 45.0, 75.0]);
        assert_eq!(f.turns, [30.0, 45.0, 75.0]);
    }

    #[test]
    fn the_first_point_moves_on_too() {
        let mut f = fake(&[(0.0, 2)]);
        assert_eq!(offsets(measure(&mut f, 30.0)), [15.0, 45.0, 75.0]);
    }

    #[test]
    fn a_limit_sends_it_back_past_the_start() {
        let mut f = fake(&[(60.0, 2)]);
        f.limit = 60.0;
        assert_eq!(offsets(measure(&mut f, 30.0)), [0.0, 30.0, -15.0]);
    }

    #[test]
    fn four_alternates_then_it_gives_up() {
        let mut f = fake(&[(0.0, 9), (15.0, 9), (30.0, 9), (45.0, 9), (60.0, 9)]);
        assert_eq!(measure(&mut f, 30.0).err(), Some(Stop::Solve));
        assert_eq!(f.turns, [15.0, 30.0, 45.0, 60.0]);
        assert_eq!(f.retries, (1..=9).collect::<Vec<_>>());
    }

    #[test]
    fn stop_during_a_retry_turns_no_more() {
        let mut f = fake(&[(0.0, 9)]);
        f.stop_at_retry = true;
        assert_eq!(measure(&mut f, 30.0).err(), Some(Stop::Canceled));
        assert_eq!(f.turns, Vec::<f64>::new());
    }
}
