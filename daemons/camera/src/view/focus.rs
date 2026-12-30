//! Autofocus for the scenery view: step the focuser toward the picture with the most contrast, then settle in finer steps.

use std::collections::VecDeque;

/// The positions searched: a little beyond infinity (the factory focus is near 1563) to the near end of the travel.
pub const TRAVEL: (i64, i64) = (1300, 2600);
/// The steps of the climb from where the focuser is, and of the settling.
const CLIMB: i64 = 60;
const FINE: i64 = 20;
/// The step of the search over the whole travel, made only when the climb finds no slope.
const SEARCH: i64 = 100;
/// A move upward goes this far past and comes back, so every position is reached from above (the gears have play).
const OVERSHOOT: i64 = 80;
/// The best picture must beat the worst by this much, or there is nothing to focus on.
const DISTINCT: f64 = 1.15;
/// The pictures trail the focuser (the motor, then frames already on the way): this long after a move, plus 1.5 ms a step,
/// before one counts. Measured on the unit: with about 0.3 s the sweep stopped 40 steps short.
const SETTLE_MS: u64 = 800;

/// Moves the focuser. The unit's asks `freestar-optics`, as the app's manual focus does.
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

#[derive(Clone, Copy)]
enum Stage {
    /// Where it stands.
    Start,
    /// Climbing from the start, toward lower positions (-1) or higher (1).
    Climb(i64),
    /// The whole travel, top down.
    Search,
    /// Finer steps downward, from the first point of this stage.
    Settle { first: usize, retried: bool },
    Done,
}

/// One focus run, a picture at a time.
pub struct Autofocus {
    origin: i64,
    at: i64,
    queue: VecDeque<(i64, Then)>,
    /// When a picture first shows the focuser where it was last sent.
    ready_ms: u64,
    measuring: bool,
    points: Vec<(i64, f64)>,
    stage: Stage,
    end: Option<Result<i64, &'static str>>,
}

impl Autofocus {
    pub fn new(origin: i64) -> Autofocus {
        let queue = VecDeque::from([(origin.clamp(TRAVEL.0, TRAVEL.1), Then::Measure)]);
        Autofocus { origin, at: origin, queue, ready_ms: 0, measuring: false, points: vec![], stage: Stage::Start, end: None }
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

    /// Puts a move to `position` in the queue, from above.
    fn approach(&mut self, from: i64, position: i64, then: Then) {
        if position > from {
            self.queue.push_back(((position + OVERSHOOT).min(TRAVEL.1), Then::Move));
        }
        self.queue.push_back((position, then));
    }

    /// The next moves, when the queue has run out: one more step of the stage, or the next stage.
    fn plan(&mut self) {
        let Some(&(at, value)) = self.points.last() else { return };
        let best = most(&self.points);
        let least = self.points.iter().fold(f64::MAX, |m, p| m.min(p.1));
        let distinct = best.1 > least * DISTINCT;
        match self.stage {
            Stage::Start => self.climb(-1, self.points[0].0),
            Stage::Climb(way) => {
                let start = self.points[0].1;
                // the best found going this way, and how many steps that was
                let side: Vec<f64> = self.points[1..].iter().filter(|p| (p.0 - self.points[0].0) * way > 0).map(|p| p.1).collect();
                let rose = side.iter().any(|&v| v > start * 1.1);
                let end = if way < 0 { at <= TRAVEL.0 } else { at >= TRAVEL.1 };
                if way < 0 {
                    if rose && (end || value < best.1 * 0.75) {
                        self.settle(best.0 + 3 * FINE);
                    } else if !rose && (end || value < start * 0.9 || side.len() >= 3) {
                        self.climb(1, self.points[0].0);
                    } else {
                        self.climb(way, at);
                    }
                } else if distinct && (end || value < best.1 * 0.75) {
                    self.settle(best.0 + 3 * FINE);
                } else if end || (side.len() >= 4 && !distinct) {
                    self.search();
                } else {
                    self.climb(way, at);
                }
            }
            Stage::Search => {
                if !distinct {
                    self.end = Some(Err("nothing to focus on"));
                    self.stage = Stage::Done;
                    self.approach(at, self.origin, Then::Move);
                } else {
                    self.settle(best.0 + 3 * FINE);
                }
            }
            Stage::Settle { first, retried } => {
                let fine = &self.points[first..];
                let top = most(fine);
                let fell = fine.len() >= 3 && value < top.1 * 0.8;
                // the peak may be above where the settling began
                if fell && top.0 == fine[0].0 && !retried && fine[0].0 < TRAVEL.1 {
                    let from = (fine[0].0 + 4 * FINE).min(TRAVEL.1);
                    self.stage = Stage::Settle { first: self.points.len(), retried: true };
                    self.approach(at, from, Then::Measure);
                } else if (fell && top.1 >= best.1 * 0.6) || at <= TRAVEL.0 || fine.len() >= 15 {
                    self.stage = Stage::Done;
                    self.end = Some(Ok(top.0));
                    self.approach(at, top.0, Then::Move);
                } else {
                    self.queue.push_back(((at - FINE).max(TRAVEL.0), Then::Measure));
                }
            }
            Stage::Done => {}
        }
    }

    /// One climbing step from `from`. It goes straight there: only the settling needs positions to be exact.
    fn climb(&mut self, way: i64, from: i64) {
        self.stage = Stage::Climb(way);
        self.queue.push_back(((from + way * CLIMB).clamp(TRAVEL.0, TRAVEL.1), Then::Measure));
    }

    fn search(&mut self) {
        self.stage = Stage::Search;
        self.queue = (0..=(TRAVEL.1 - TRAVEL.0) / SEARCH).map(|i| (TRAVEL.1 - i * SEARCH, Then::Measure)).collect();
    }

    /// Starts the fine steps, the first reached from above.
    fn settle(&mut self, from: i64) {
        self.stage = Stage::Settle { first: self.points.len(), retried: false };
        self.approach(self.at, from.min(TRAVEL.1), Then::Measure);
    }
}

/// The sharpest point.
fn most(points: &[(i64, f64)]) -> (i64, f64) {
    points.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vertical stripes `period` pixels apart with the given contrast around mid gray.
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
            assert!((5..=45).contains(&points), "{points}");
        }
    }

    #[test]
    fn near_focus_it_steps_there_without_crossing_the_travel() {
        for (origin, peak) in [(1900, 1920), (1920, 1920), (1760, 1920), (2080, 1920)] {
            let (moves, end, points) = run(origin, 0, |p| 3.0 + 100.0 / (1.0 + ((p - peak) as f64 / 40.0).powi(2)));
            let best = end.unwrap();
            assert!((best - peak).abs() <= 20, "{origin}: {best}");
            assert!(points <= 16, "{origin}: {points} {moves:?}");
            let (low, high) = (origin.min(peak) - 200, origin.max(peak) + 200);
            assert!(moves.iter().all(|&p| (low..=high).contains(&p)), "{origin}: {moves:?}");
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
