// SPDX-License-Identifier: GPL-3.0-or-later
//! The three-point sequence of polar alignment, with its retries (design `2026-12-23-polar-alignment-design.md`). It drives the mount and
//! camera through `Ops`, so it is tested without them; the app's side is part 2.
#![allow(dead_code)] // wired to the app in part 2
use crate::polar_math::{angle, axis, knob_turn, pole_error, rotate, tracked, Dir, PoleError, Site};

/// What the sequence needs done. Offsets are degrees round the polar axis from the start, positive away from the meridian.
pub(crate) trait Ops {
    fn turn_to(&mut self, offset_deg: f64) -> bool;
    /// A frame solved where the telescope is now: the direction and its time.
    fn take(&mut self) -> Option<(Dir, f64)>;
    /// Whether the Sun, meridian and horizon rules let the telescope go there.
    fn allowed(&self, offset_deg: f64) -> bool;
    fn canceled(&self) -> bool;
    fn retrying(&mut self, count: u32);
    /// Whether the rules still hold where tracking has taken the telescope.
    fn safe(&self) -> bool;
    /// The error left during the knob adjustment; `stale` when the last solves failed and the figure is an old one.
    fn report(&mut self, error: PoleError, stale: bool);
}

#[derive(Debug, PartialEq)]
pub(crate) enum Stop {
    Canceled,
    Solve,
    Mount,
    /// The rules leave no spot where the knobs can be measured.
    NoSpot,
    /// The first frame after the move does not fit the three points: a knob or the mount moved, so they must be taken again.
    Moved,
    /// Tracking reached a limit.
    Limit,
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

/// How long a spot must stay measurable while the telescope tracks.
const STAY_S: f64 = 1800.0;

/// Where to do the knob adjustment: the offset nearest the third point where both knobs can be told apart, now and after half an hour
/// of tracking, predicted from the points.
pub(crate) fn measurable_spot(points: Points, offsets: [f64; 3], site: Site, allowed: &dyn Fn(f64) -> bool) -> Option<f64> {
    let axis = axis(points.map(|p| p.0), site)?;
    let third = points[2];
    let way = way_round(axis, points, offsets, site);
    (0..=36).flat_map(|i| [(i, 5.0), (i, -5.0)]).find_map(|(i, step)| {
        let (d, spot) = (f64::from(i) * step, offsets[2] + f64::from(i) * step);
        let there = rotate(third.0, axis, way * d);
        let later = tracked(site, STAY_S);
        // the whole way there must be allowed, and where tracking takes it afterwards
        let open = (1..=i).all(|j| allowed(offsets[2] + f64::from(j) * step)) && allowed(spot) && allowed(spot + way * later);
        (spot.abs() <= 180.0 && open && measurable(axis, there, site) && measurable(axis, rotate(there, axis, later), site)).then_some(spot)
    })
}

/// Which way round a rising offset turns (1 or -1), seen in the last move once tracking is taken out.
fn way_round(axis: Dir, points: Points, offsets: [f64; 3], site: Site) -> f64 {
    let [_, second, third] = points;
    let moved = rotate(third.0, axis, -tracked(site, third.1 - second.1));
    let turned = |way: f64| rotate(second.0, axis, way * (offsets[2] - offsets[1]));
    if angle(turned(1.0), moved) <= angle(turned(-1.0), moved) { 1.0 } else { -1.0 }
}

/// Whether both knobs can be told apart where the telescope points.
fn measurable(axis: Dir, v: Dir, site: Site) -> bool {
    knob_turn(axis, (v, 0.0), (v, 0.0), site).is_some()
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

/// Farther than this between two frames is a wrong solve, or a large move that the next frame must confirm.
const JUMP_DEG: f64 = 5.0;
const FAILURES: u32 = 5;
/// The first frame after a move must lie this near the circle of the three points (a mount's turn cannot leave it, a knob does),
const OFF_CIRCLE_DEG: f64 = 0.05;
/// and this near where the move should have put it along the circle.
const ALONG_DEG: f64 = 0.5;

/// After the three points: solve again and again with tracking on, and report the error as the wedge's knobs are turned. The axis is
/// carried from one good frame to the next, so tracking about a wrong axis does not add up. Runs until stopped.
pub(crate) fn adjust(ops: &mut dyn Ops, points: Points, offsets: [f64; 3], site: Site) -> Stop {
    let Some(mut axis) = axis(points.map(|p| p.0), site) else { return Stop::Solve };
    let Some(spot) = measurable_spot(points, offsets, site, &|o| ops.allowed(o)) else { return Stop::NoSpot };
    if ops.canceled() {
        return Stop::Canceled;
    }
    let mut last = Some(points[2]);
    if spot != offsets[2] {
        if !ops.turn_to(spot) {
            return Stop::Mount;
        }
        // the picture moved with the mount: the knobs are measured from the next frame on
        last = None;
    }
    // where the telescope should be after the move, before tracking is added
    let third = points[2];
    let expected = rotate(third.0, axis, way_round(axis, points, offsets, site) * (spot - offsets[2]));
    let radius = angle(third.0, axis);
    let (mut jumped, mut failed, mut misfits) = (None::<(Dir, f64)>, 0, 0);
    while !ops.canceled() {
        if !ops.safe() {
            return Stop::Limit;
        }
        let mut good = false;
        if let Some(frame) = ops.take() {
            if let Some(before) = last {
                let near = |from: (Dir, f64)| angle(rotate(from.0, axis, tracked(site, frame.1 - from.1)), frame.0) <= JUMP_DEG;
                if !near(before) && !jumped.is_some_and(near) {
                    jumped = Some(frame);
                } else if measurable(axis, frame.0, site) {
                    // only such a frame may be the next one measured from, or the loop could never leave it
                    if let Some(new) = knob_turn(axis, before, frame, site) {
                        (axis, good) = (new, true);
                    }
                }
            } else {
                let there = rotate(expected, axis, tracked(site, frame.1 - third.1));
                good = (angle(frame.0, axis) - radius).abs() <= OFF_CIRCLE_DEG && angle(frame.0, there) <= ALONG_DEG;
                misfits += u32::from(!good);
                if misfits == FAILURES {
                    return Stop::Moved;
                }
            }
            if good {
                (last, jumped) = (Some(frame), None);
            }
        } else {
            // only the very next frame can confirm a jump
            jumped = None;
        }
        failed = if good { 0 } else { failed + 1 };
        // until a frame has confirmed the move, the figure is the old one
        ops.report(pole_error(axis, site), last.is_none() || failed >= FAILURES);
    }
    Stop::Canceled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::polar_math::{dir, tests::turned};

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
        fn report(&mut self, _: PoleError, _: bool) {}
        fn safe(&self) -> bool {
            true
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
            assert!(spot != 60.0 && (spot - 60.0).abs() <= 60.0, "{site:?} {way}: {spot}");
            assert!(usable(axis, rotate(points[2].0, axis, way * (spot - 60.0)), site), "{site:?} {way}: {spot}");
            // nothing nearer would have done
            let nearer = (spot - 60.0).abs() - 5.0;
            let lasts = |d: f64| {
                let there = rotate(points[2].0, axis, way * d);
                usable(axis, there, site) && usable(axis, rotate(there, axis, tracked(site, STAY_S)), site)
            };
            assert!([-nearer, nearer].iter().all(|d| *d == 0.0 || !lasts(*d)));
        }
    }

    #[test]
    fn the_spot_stays_measurable_while_the_knobs_are_turned() {
        for (site, az) in [(NORTH, 90.0), (NORTH, 270.0), (SOUTH, 90.0), (SOUTH, 270.0)] {
            for way in [1.0, -1.0] {
                let (points, at, axis) = around(site, az, way);
                let spot = measurable_spot(points, at, site, &|_| true).unwrap();
                let there = rotate(points[2].0, axis, way * (spot - 60.0));
                for minutes in [0.0, 10.0, 20.0, 30.0] {
                    assert!(usable(axis, rotate(there, axis, tracked(site, 60.0 * minutes)), site), "{site:?} {az} {way}: {spot} after {minutes} min");
                }
            }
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

    /// A mount with a wrong axis under a turning sky: ten seconds a frame, tracking on, knobs that can be turned between frames.
    struct Sim {
        site: Site,
        axis: Dir,
        pointing: Dir,
        at: f64,
        now: f64,
        takes: u32,
        turns: u32,
        /// Knob turns (azimuth, altitude) made before the take with this number.
        knobs: Vec<(u32, f64, f64)>,
        /// Takes that solve to nothing, and takes that solve to a wrong place.
        lost: Vec<u32>,
        wrong: Vec<u32>,
        reports: Vec<(PoleError, bool)>,
        stop_after: usize,
        /// A knob turn (azimuth, altitude) made while the telescope moves, and how far the move misses, degrees.
        on_move: (f64, f64),
        slip: f64,
        barred: (f64, f64),
        unsafe_from: u32,
        /// Every wrong solve lands the same way off.
        same_wrong: bool,
    }

    fn sim(site: Site) -> Sim {
        let (pole_alt, pole_az) = (site.0.abs(), if site.0 >= 0.0 { 0.0 } else { 180.0 });
        Sim {
            site,
            axis: dir(pole_alt - 0.8, pole_az + 1.2),
            pointing: dir(40.0, pole_az + 230.0),
            at: 0.0,
            now: 0.0,
            takes: 0,
            turns: 0,
            knobs: vec![],
            lost: vec![],
            wrong: vec![],
            reports: vec![],
            stop_after: 30,
            on_move: (0.0, 0.0),
            slip: 0.0,
            barred: (999.0, 999.0),
            unsafe_from: u32::MAX,
            same_wrong: false,
        }
    }

    impl Sim {
        fn knob(&mut self, az: f64, alt: f64) {
            let was = self.axis;
            self.pointing = turned(self.pointing, was, az, alt);
            self.axis = turned(was, was, az, alt);
        }
        /// Three points already taken, the last one looking along `az`, and the adjustment run from there.
        fn run_from(&mut self, az: f64) -> Stop {
            let third = dir(40.0, az);
            let points = [-60.0, -30.0, 0.0].map(|back| (rotate(third, self.axis, back), 0.0));
            (self.pointing, self.at) = (third, 60.0);
            let site = self.site;
            adjust(self, points, [0.0, 30.0, 60.0], site)
        }
        /// How far the axis is from the pole now, arcseconds.
        fn truth(&self) -> f64 {
            pole_error(self.axis, self.site).total_arcsec
        }
        fn run(&mut self) -> Stop {
            // the knobs are touched only once the three points are taken
            let knobs = std::mem::take(&mut self.knobs);
            let (points, at) = measure(self, 30.0).unwrap();
            self.knobs = knobs;
            self.takes = 0;
            self.turns = 0;
            let site = self.site;
            adjust(self, points, at, site)
        }
        /// The reports, as (total error in arcseconds, stale).
        fn figures(&self) -> Vec<(f64, bool)> {
            self.reports.iter().map(|(e, stale)| (e.total_arcsec, *stale)).collect()
        }
    }

    impl Ops for Sim {
        fn turn_to(&mut self, offset: f64) -> bool {
            self.pointing = rotate(self.pointing, self.axis, offset - self.at + self.slip);
            self.knob(self.on_move.0, self.on_move.1);
            self.at = offset;
            self.turns += 1;
            true
        }
        fn take(&mut self) -> Option<(Dir, f64)> {
            self.takes += 1;
            self.now += 10.0;
            self.pointing = rotate(self.pointing, self.axis, tracked(self.site, 10.0));
            let takes = self.takes;
            for (_, az, alt) in self.knobs.clone().into_iter().filter(|k| k.0 == takes) {
                self.knob(az, alt);
            }
            if self.lost.contains(&self.takes) {
                return None;
            }
            let off = if self.wrong.contains(&self.takes) { 20.0 } else { 0.0 };
            Some((rotate(self.pointing, [0.0, 0.0, 1.0], off * if self.same_wrong { 0.5 } else { f64::from(self.takes) }), self.now))
        }
        fn allowed(&self, offset: f64) -> bool {
            offset < self.barred.0 || offset > self.barred.1
        }
        fn safe(&self) -> bool {
            self.takes < self.unsafe_from
        }
        fn canceled(&self) -> bool {
            self.reports.len() >= self.stop_after
        }
        fn retrying(&mut self, _: u32) {}
        fn report(&mut self, error: PoleError, stale: bool) {
            self.reports.push((error, stale));
        }
    }

    fn assert_follows(sim: &Sim) {
        let (got, stale) = *sim.figures().last().unwrap();
        assert!((got - sim.truth()).abs() < 30.0 && !stale, "{:?}: said {got}, is {}", sim.site, sim.truth());
    }

    #[test]
    fn a_knob_turn_made_in_steps_is_followed_with_tracking_running() {
        for site in [NORTH, SOUTH] {
            let mut s = sim(site);
            s.knobs = (3..13).map(|n| (n, -0.1, 0.06)).collect();
            let start = s.truth();
            assert_eq!(s.run(), Stop::Canceled);
            assert!(start - s.truth() > 1800.0, "the knobs changed something: {start} {}", s.truth());
            assert_follows(&s);
        }
    }

    #[test]
    fn with_no_knob_turn_the_figure_stays_for_ten_minutes() {
        let mut s = sim(NORTH);
        s.stop_after = 60;
        s.run();
        assert!(s.figures().iter().all(|(e, stale)| (e - s.truth()).abs() < 30.0 && !stale), "{:?}", s.figures());
    }

    #[test]
    fn five_failed_solves_mark_the_figure_stale_until_a_good_one() {
        let mut s = sim(NORTH);
        s.lost = (4..11).collect();
        s.run();
        let stale: Vec<bool> = s.figures().iter().map(|f| f.1).collect();
        // one report for each take: the fifth failure in a row is take 8
        assert_eq!(&stale[..12], [false, false, false, false, false, false, false, true, true, true, false, false]);
        assert_follows(&s);
    }

    #[test]
    fn a_wrong_solve_does_not_move_the_figure() {
        let mut s = sim(NORTH);
        s.wrong = vec![4, 5, 7];
        s.run();
        assert!(s.figures().iter().all(|(e, stale)| (e - s.truth()).abs() < 30.0 && !stale), "{:?}", s.figures());
    }

    #[test]
    fn a_big_knob_turn_is_accepted_when_the_next_frame_agrees() {
        let mut s = sim(NORTH);
        s.knobs = vec![(4, 0.0, -8.0)];
        s.run();
        assert_follows(&s);
    }

    #[test]
    fn stop_ends_the_adjustment_without_another_frame_or_move() {
        let mut s = sim(NORTH);
        s.stop_after = 1;
        assert_eq!(s.run(), Stop::Canceled);
        assert_eq!((s.takes, s.turns), (1, 0));
    }

    #[test]
    fn with_nowhere_to_measure_it_stops_without_a_frame() {
        let (points, at, _) = around(NORTH, 90.0, 1.0);
        let mut f = fake(&[]);
        f.limit = -200.0;
        assert_eq!(adjust(&mut f, points, at, NORTH), Stop::NoSpot);
        assert_eq!(f.turns, Vec::<f64>::new());
    }

    #[test]
    fn a_knob_touched_during_the_move_is_not_read_as_aligned() {
        for site in [NORTH, SOUTH] {
            for on_move in [(2.0, 0.0), (-2.0, 0.0), (0.0, 2.0), (0.0, -2.0)] {
                let mut s = sim(site);
                s.on_move = on_move;
                assert_eq!(s.run_from(90.0), Stop::Moved, "{site:?} {on_move:?}");
                assert_eq!(s.turns, 1);
                // the old figure may be shown, but never as a live one
                assert!(s.figures().iter().all(|f| f.1), "{site:?} {on_move:?}: {:?}", s.figures());
            }
        }
    }

    #[test]
    fn a_mount_that_moves_a_little_wrong_is_followed() {
        for site in [NORTH, SOUTH] {
            let mut s = sim(site);
            s.slip = 0.4;
            s.knobs = vec![(5, 0.3, -0.2)];
            assert_eq!(s.run_from(90.0), Stop::Canceled);
            assert_follows(&s);
        }
    }

    #[test]
    fn a_wrong_first_solve_after_the_move_is_passed_over() {
        let mut s = sim(NORTH);
        s.wrong = vec![1];
        s.knobs = vec![(5, 0.3, -0.2)];
        assert_eq!(s.run_from(90.0), Stop::Canceled);
        assert_follows(&s);
    }

    #[test]
    fn swinging_into_the_blind_band_and_back_recovers() {
        let mut s = sim(NORTH);
        // the altitude knob carries the telescope toward the plane where the knobs cannot be told apart
        s.knobs = (3..13).map(|n| (n, 0.0, -1.0)).chain((20..30).map(|n| (n, 0.0, 1.0))).collect();
        s.stop_after = 60;
        assert_eq!(s.run_from(103.0), Stop::Canceled);
        assert_follows(&s);
    }

    #[test]
    fn the_rules_are_applied_while_it_tracks() {
        let mut s = sim(NORTH);
        s.unsafe_from = 3;
        assert_eq!(s.run_from(150.0), Stop::Limit);
        assert_eq!(s.takes, 3);
    }

    #[test]
    fn a_move_does_not_cross_what_is_barred() {
        let mut s = sim(NORTH);
        s.run_from(90.0);
        let free = s.at;
        let (low, high) = if free > 60.0 { (62.0, 68.0) } else { (52.0, 58.0) };
        let mut s = sim(NORTH);
        s.barred = (low, high);
        s.run_from(90.0);
        assert!((s.at - 60.0).signum() != (free - 60.0).signum(), "{free} {}", s.at);
    }

    #[test]
    fn a_wrong_solve_seen_again_only_after_a_lost_frame_is_not_believed() {
        let mut s = sim(NORTH);
        s.wrong = vec![4, 6];
        s.lost = vec![5];
        s.same_wrong = true;
        s.run_from(150.0);
        assert!(s.figures().iter().all(|(e, _)| (e - s.truth()).abs() < 30.0), "{:?}", s.figures());
    }
}
