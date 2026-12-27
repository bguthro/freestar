// SPDX-License-Identifier: GPL-3.0-or-later
//! The three-point sequence of polar alignment, with its retries (design `2026-12-23-polar-alignment-design.md`). It drives the mount and
//! camera through `Ops`, so it is tested without them; the app's side is part 2.
#![allow(dead_code)] // wired to the app in part 2
use crate::polar_math::Dir;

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
