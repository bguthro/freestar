//! Autofocus for the scenery view: sweep the focuser and keep the position whose picture has the most contrast.

use std::collections::VecDeque;

/// The positions searched: a little beyond infinity (the factory focus is near 1563) to the near end of the travel.
pub const TRAVEL: (i64, i64) = (1300, 2600);
const COARSE: i64 = 100;
const FINE: i64 = 20;
const FINE_SPAN: i64 = 80;
/// A move upward goes this far past and comes back, so every position is reached from above (the gears have play).
const OVERSHOOT: i64 = 80;
/// The best picture must beat the worst by this much, or there is nothing to focus on.
const DISTINCT: f64 = 1.15;
/// The pictures trail the focuser (the motor, then frames already on the way): this long after a move, plus 1.5 ms a step,
/// before one counts. Measured on the unit: with about 0.3 s the sweep stopped 40 steps short.
const SETTLE_MS: u64 = 800;

/// Moves the focuser. The unit's asks the stock imager, as the app's manual focus does.
pub trait Focuser: Send + Sync {
    fn position(&self) -> Option<i64>;
    /// Starts a move; it takes about 1.5 ms a step.
    fn move_to(&self, position: i64) -> bool;
}

/// How much fine detail the middle of the picture has: squared differences two pixels apart, relative to its brightness so
/// that exposure does not count.
pub fn sharpness(luma: &[u8], width: usize, height: usize) -> f64 {
    let side = (width.min(height) / 2).max(3);
    let (x0, y0) = ((width - side) / 2, (height - side) / 2);
    let (mut detail, mut light) = (0u64, 0u64);
    for y in y0..y0 + side - 2 {
        for x in x0..x0 + side - 2 {
            let p = i64::from(luma[y * width + x]);
            let right = i64::from(luma[y * width + x + 2]) - p;
            let below = i64::from(luma[(y + 2) * width + x]) - p;
            detail += (right * right + below * below) as u64;
            light += p as u64;
        }
    }
    let n = ((side - 2) * (side - 2)) as f64;
    let mean = (light as f64 / n).max(1.0);
    detail as f64 / n / (mean * mean) * 1e4
}

/// What to do after a picture.
#[derive(Default)]
pub struct Turn {
    /// Move the focuser here.
    pub go: Option<i64>,
    /// A position was measured.
    pub point: Option<(i64, f64)>,
    /// The sweep is over: the position kept, or why none was.
    pub end: Option<Result<i64, &'static str>>,
}

enum Then {
    /// Pass through: the next move follows.
    Move,
    Measure,
}

/// One sweep, a picture at a time: coarse over the whole range, fine around the best, then to the best.
pub struct Autofocus {
    origin: i64,
    at: i64,
    queue: VecDeque<(i64, Then)>,
    /// When a picture first shows the focuser where it was last sent.
    ready_ms: u64,
    measuring: bool,
    points: Vec<(i64, f64)>,
    stage: u8,
    end: Option<Result<i64, &'static str>>,
}

impl Autofocus {
    pub fn new(origin: i64) -> Autofocus {
        let queue = (0..=(TRAVEL.1 - TRAVEL.0) / COARSE).map(|i| (TRAVEL.1 - i * COARSE, Then::Measure)).collect();
        Autofocus { origin, at: origin, queue, ready_ms: 0, measuring: false, points: vec![], stage: 0, end: None }
    }

    pub fn origin(&self) -> i64 {
        self.origin
    }

    pub fn points(&self) -> &[(i64, f64)] {
        &self.points
    }

    /// Takes the sharpness of the latest picture, made at `now_ms` (any clock that only goes forward).
    pub fn step(&mut self, sharpness: f64, now_ms: u64) -> Turn {
        let mut turn = Turn::default();
        if now_ms < self.ready_ms {
            return turn;
        }
        if std::mem::take(&mut self.measuring) {
            self.points.push((self.at, sharpness));
            turn.point = Some((self.at, sharpness));
        }
        if self.queue.is_empty() {
            self.plan();
        }
        match self.queue.pop_front() {
            Some((position, then)) => {
                self.ready_ms = now_ms + SETTLE_MS + (position - self.at).unsigned_abs() * 3 / 2;
                self.measuring = matches!(then, Then::Measure);
                self.at = position;
                turn.go = Some(position);
            }
            None => turn.end = self.end,
        }
        turn
    }

    fn best(&self) -> i64 {
        self.points.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or(self.origin, |p| p.0)
    }

    /// Puts a move to `position` in the queue, from above.
    fn approach(&mut self, from: i64, position: i64, then: Then) {
        if position > from {
            self.queue.push_back(((position + OVERSHOOT).min(TRAVEL.1), Then::Move));
        }
        self.queue.push_back((position, then));
    }

    /// The next moves, when the queue has run out.
    fn plan(&mut self) {
        self.stage += 1;
        match self.stage {
            1 => {
                let most = self.points.iter().fold(0.0f64, |m, p| m.max(p.1));
                let least = self.points.iter().fold(f64::MAX, |m, p| m.min(p.1));
                if most <= least * DISTINCT {
                    self.end = Some(Err("nothing to focus on"));
                    let (at, origin) = (self.at, self.origin);
                    self.approach(at, origin, Then::Move);
                    return;
                }
                let best = self.best();
                let (from, to) = ((best + FINE_SPAN).min(TRAVEL.1), (best - FINE_SPAN).max(TRAVEL.0));
                self.approach(self.at, from, Then::Measure);
                (1..=(from - to) / FINE).for_each(|i| self.queue.push_back((from - i * FINE, Then::Measure)));
            }
            2 if self.end.is_none() => {
                let best = self.best();
                self.end = Some(Ok(best));
                self.approach(self.at, best, Then::Move);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vertical stripes `period` pixels apart with the given contrast around mid grey.
    fn stripes(period: usize, amplitude: u8) -> Vec<u8> {
        (0..64 * 64).map(|i| if (i % 64 / period).is_multiple_of(2) { 128 - amplitude } else { 128 + amplitude }).collect()
    }

    #[test]
    fn a_crisper_picture_scores_higher_and_brightness_alone_does_not() {
        assert!(sharpness(&stripes(4, 60), 64, 64) > sharpness(&stripes(4, 20), 64, 64) * 4.0);
        assert_eq!(sharpness(&vec![90; 64 * 64], 64, 64), 0.0);
        let dim: Vec<u8> = stripes(4, 60).iter().map(|&p| p / 2).collect();
        let (a, b) = (sharpness(&stripes(4, 60), 64, 64), sharpness(&dim, 64, 64));
        assert!((a - b).abs() / a < 0.1, "{a} {b}");
    }

    /// Drives the sweep on a scene whose contrast peaks at `peak`, ten pictures a second, each showing where the focuser was
    /// `lag_ms` before it; returns the moves made and how it ended.
    fn run(origin: i64, lag_ms: u64, contrast: impl Fn(i64) -> f64) -> (Vec<i64>, Result<i64, &'static str>, usize) {
        let mut af = Autofocus::new(origin);
        let (mut history, mut moves, mut points) = (vec![(0, origin)], vec![], 0);
        for picture in 0..2000u64 {
            let now = picture * 100;
            let seen = history.iter().rev().find(|h| h.0 + lag_ms <= now).map_or(origin, |h| h.1);
            let turn = af.step(contrast(seen), now);
            points += usize::from(turn.point.is_some());
            if let Some(p) = turn.go {
                assert!((TRAVEL.0..=TRAVEL.1).contains(&p) || p == origin, "{p}");
                history.push((now, p));
                moves.push(p);
            }
            if let Some(end) = turn.end {
                return (moves, end, points);
            }
        }
        panic!("never ended: {moves:?}");
    }

    #[test]
    fn finds_the_peak_and_arrives_from_above() {
        for peak in [1340, 1563, 1923, 2570] {
            let (moves, end, points) = run(1298, 0, |p| 100.0 + 5000.0 / (1.0 + ((p - peak) as f64 / 60.0).powi(2)));
            let best = end.unwrap();
            assert!((best - peak).abs() <= 20, "peak {peak}: {best}");
            assert_eq!(moves.last(), Some(&best));
            assert!(moves[moves.len() - 2] > best || best == TRAVEL.1, "backlash is taken up from above: {moves:?}");
            assert!((15..=30).contains(&points), "{points}");
        }
    }

    #[test]
    fn pictures_that_trail_the_focuser_do_not_pull_the_result_short() {
        // Seen on the unit: the pictures trail a move by several frames, and the sweep stopped 40 steps short of the peak.
        let (_, end, _) = run(1563, 600, |p| 3.0 + 100.0 / (1.0 + ((p - 1920) as f64 / 30.0).powi(2)));
        assert!((end.unwrap() - 1920).abs() <= 20, "{end:?}");
    }

    #[test]
    fn a_scene_with_nothing_to_focus_on_goes_back_where_it_was() {
        let (moves, end, _) = run(1700, 0, |p| 100.0 + (p % 3) as f64);
        assert!(end.is_err());
        assert_eq!(moves.last(), Some(&1700));
    }
}
