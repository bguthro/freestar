// SPDX-License-Identifier: GPL-3.0-or-later
//! The three-point sequence of polar alignment, with its retries (design `2026-12-23-polar-alignment-design.md`). It drives the mount and
//! camera through `Ops`, so it is tested without them; the app's side is part 2.
#![allow(dead_code)] // wired to the app in part 2
use crate::polar_math::{knobs, pole_error, Dir, Frame, PoleError, Site};

/// What the sequence needs done. Offsets are degrees round the polar axis from the start, positive away from the meridian.
pub(crate) trait Ops {
    fn turn_to(&mut self, offset_deg: f64) -> bool;
    /// A frame solved where the telescope is now.
    fn take(&mut self) -> Option<Frame>;
    /// Whether the Sun, meridian and horizon rules let the telescope go there.
    fn allowed(&self, offset_deg: f64) -> bool;
    fn canceled(&self) -> bool;
    fn retrying(&mut self, count: u32);
    /// The error left during the knob adjustment; `stale` when the last solves failed and the figure is an old one.
    fn report(&mut self, error: PoleError, stale: bool);
}

#[derive(Debug, PartialEq)]
pub(crate) enum Stop {
    Canceled,
    Solve,
    Mount,
}

const ALTERNATES: u32 = 4;

/// Three solved frames.
pub(crate) type Points = [Frame; 3];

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

pub(crate) fn measure(ops: &mut dyn Ops, step: f64) -> Result<Points, Stop> {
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
                if let [a, b, c] = points[..] {
                    return Ok([a, b, c]);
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

const FAILURES: u32 = 5;

/// After the three points: solve again and again where the third was taken (tracking off), and report the error as the wedge's knobs
/// are turned. Each frame is measured from the third point, so nothing adds up and a bad frame costs only itself. Runs until stopped.
pub(crate) fn adjust(ops: &mut dyn Ops, axis: Dir, third: Frame, site: Site) {
    let (mut now, mut failed) = (axis, 0);
    while !ops.canceled() {
        match ops.take().and_then(|frame| knobs(axis, third, frame)) {
            Some(new) => (now, failed) = (new, 0),
            None => failed += 1,
        }
        ops.report(pole_error(now, site), failed >= FAILURES);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::polar_math::{dir, rotate, tests::turned};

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
        fn take(&mut self) -> Option<Frame> {
            let at = self.at;
            if let Some(b) = self.bad.iter_mut().find(|b| b.0 == at && b.1 > 0) {
                b.1 -= 1;
                return None;
            }
            Some([[at, 0.0, 0.0]; 3])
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
        fn report(&mut self, _: PoleError, _: bool) {}
    }

    /// Where each point was taken, which the fake writes into its frame.
    fn offsets(r: Result<Points, Stop>) -> Vec<f64> {
        r.unwrap().iter().map(|p| p[0][0]).collect()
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

    const NORTH: Site = (45.0, 10.0);
    const SOUTH: Site = (-35.0, 150.0);

    /// A mount with a wrong axis, tracking off, its knobs turned between frames.
    struct Sim {
        site: Site,
        axis: Dir,
        telescope: Frame,
        at: f64,
        takes: u32,
        /// Knob turns (azimuth, altitude) made before the take with this number.
        knobs: Vec<(u32, f64, f64)>,
        /// Takes that solve to nothing, and takes that solve to a wrong place.
        lost: Vec<u32>,
        wrong: Vec<u32>,
        reports: Vec<(f64, bool)>,
        stop_after: usize,
    }

    /// How far the axis is from the pole, degrees of azimuth and height together.
    fn off(e: PoleError) -> f64 {
        e.az_deg.hypot(e.alt_deg)
    }

    impl Sim {
        /// Looking `alt`, `az` to begin with.
        fn new(site: Site, alt: f64, az: f64) -> Sim {
            let (pole_alt, pole_az) = (site.0.abs(), if site.0 >= 0.0 { 0.0 } else { 180.0 });
            let b = dir(alt, az);
            let x = dir(0.0, az + 90.0);
            let cross = [b[1] * x[2] - b[2] * x[1], b[2] * x[0] - b[0] * x[2], b[0] * x[1] - b[1] * x[0]];
            let axis = dir(pole_alt - 0.8, pole_az + 1.2);
            Sim { site, axis, telescope: [b, x, cross], at: 0.0, takes: 0, knobs: vec![], lost: vec![], wrong: vec![], reports: vec![], stop_after: 30 }
        }
        fn truth(&self) -> f64 {
            off(pole_error(self.axis, self.site))
        }
        /// The three points and then the adjustment, as a run does them.
        fn run(&mut self) {
            // the knobs are touched only once the three points are taken
            let knobs = std::mem::take(&mut self.knobs);
            let points = measure(self, 22.0).unwrap();
            self.knobs = knobs;
            self.takes = 0;
            let site = self.site;
            let axis = crate::polar_math::axis(points.map(|p| p[0]), site).unwrap();
            adjust(self, axis, points[2], site);
        }
        fn assert_follows(&self) {
            let (got, stale) = *self.reports.last().unwrap();
            assert!((got - self.truth()).abs() < 0.01 && !stale, "{:?}: said {got}, is {}", self.site, self.truth());
        }
    }

    impl Ops for Sim {
        fn turn_to(&mut self, offset: f64) -> bool {
            self.telescope = self.telescope.map(|v| rotate(v, self.axis, offset - self.at));
            self.at = offset;
            true
        }
        fn take(&mut self) -> Option<Frame> {
            self.takes += 1;
            let was = self.axis;
            for &(_, az, alt) in self.knobs.iter().filter(|k| k.0 == self.takes) {
                self.telescope = self.telescope.map(|v| turned(v, was, az, alt));
                self.axis = turned(was, was, az, alt);
            }
            if self.lost.contains(&self.takes) {
                return None;
            }
            let wrong = if self.wrong.contains(&self.takes) { 9.0 } else { 0.0 };
            Some(self.telescope.map(|v| rotate(v, self.telescope[0], wrong)))
        }
        fn allowed(&self, _: f64) -> bool {
            true
        }
        fn canceled(&self) -> bool {
            self.reports.len() >= self.stop_after
        }
        fn retrying(&mut self, _: u32) {}
        fn report(&mut self, error: PoleError, stale: bool) {
            self.reports.push((off(error), stale));
        }
    }

    #[test]
    fn knob_turns_are_followed_near_the_zenith_where_stock_measures() {
        for site in [NORTH, SOUTH] {
            for (alt, az) in [(80.0, 270.0), (89.0, 45.0), (45.0, 100.0)] {
                let mut s = Sim::new(site, alt, az);
                s.knobs = (3..13).map(|n| (n, -0.1, 0.06)).collect();
                let start = s.truth();
                s.run();
                assert!(start - s.truth() > 0.5, "the knobs changed something: {start} {}", s.truth());
                s.assert_follows();
            }
        }
    }

    #[test]
    fn a_very_large_turn_and_a_turn_back_are_followed() {
        let mut s = Sim::new(NORTH, 80.0, 270.0);
        s.knobs = vec![(3, 0.0, -20.0), (6, 25.0, 0.0), (9, -25.0, 20.0)];
        s.run();
        s.assert_follows();
    }

    #[test]
    fn five_failed_solves_mark_the_figure_stale_until_a_good_one() {
        let mut s = Sim::new(NORTH, 80.0, 270.0);
        s.lost = (4..11).collect();
        s.run();
        let stale: Vec<bool> = s.reports.iter().map(|f| f.1).collect();
        // one report for each take: the fifth failure in a row is take 8
        assert_eq!(&stale[..12], [false, false, false, false, false, false, false, true, true, true, false, false]);
        s.assert_follows();
    }

    #[test]
    fn a_wrong_solve_does_not_move_the_figure() {
        let mut s = Sim::new(NORTH, 80.0, 270.0);
        s.wrong = vec![4, 5, 7];
        s.run();
        assert!(s.reports.iter().all(|(e, stale)| (e - s.truth()).abs() < 0.01 && !stale), "{:?}", s.reports);
    }

    #[test]
    fn stop_ends_the_adjustment_without_another_frame() {
        let mut s = Sim::new(NORTH, 80.0, 270.0);
        s.stop_after = 1;
        s.run();
        assert_eq!(s.takes, 1);
    }
}
