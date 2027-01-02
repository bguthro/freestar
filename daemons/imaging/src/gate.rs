// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame quality gate: judges a frame by how it compares with the frames accepted before it.

use freestar_solver::extract::{median, Quality};

/// Frames accepted without a judgement, so there is a history to judge by.
pub const WARMUP: usize = 5;
/// A frame with fewer stars than this share of the median is bad (cloud, dew, a washed-out sky).
pub const MIN_STAR_SHARE: f64 = 0.5;
/// A frame whose star width or elongation is over this many times the median is bad (wind, a tracking slip, focus drift).
/// Tuned on the sky 2026-12-20: good frames of one field vary by about 5 percent in width and elongation, and 200 steps of defocus
/// widen the stars 1.4 to 1.5 times; 1.3 keeps a wide margin over the first and catches the second.
pub const MAX_SPREAD: f64 = 1.3;

/// A frame whose stars are this many times longer than wide is trailed beyond use, whatever came before it: it is left out even during
/// the warm-up, or a stack that starts badly takes its trails as the measure (and its first frame as the reference). Seen 2026-12-30:
/// good frames 1.07 to 1.23, mild trailing up to 2.15, an untracked mount 6.7 to 8.7.
pub const MAX_ELONGATION: f64 = 3.0;

/// The qualities of the frames accepted so far (the gate never takes a rejected one in).
#[derive(Default, Clone)]
pub struct Gate {
    history: Vec<Quality>,
}

impl Gate {
    /// True to stack the frame (it joins the history), false to leave it out.
    pub fn judge(&mut self, q: Quality) -> bool {
        if q.elongation > MAX_ELONGATION || q.doubled || (self.history.len() >= WARMUP && !self.fits(q)) {
            return false;
        }
        self.history.push(q);
        true
    }

    pub fn reset(&mut self) {
        self.history.clear();
    }

    fn fits(&self, q: Quality) -> bool {
        let med = |f: fn(&Quality) -> f64| median(&mut self.history.iter().map(f).collect::<Vec<_>>());
        let (stars, width, elongation) = (med(|h| h.stars as f64), med(|h| h.width), med(|h| h.elongation));
        // a median of 0 (no stars in the history) gives nothing to compare with, so that check is skipped
        (q.stars as f64) >= MIN_STAR_SHARE * stars && (width <= 0.0 || q.width <= MAX_SPREAD * width) && (elongation <= 0.0 || q.elongation <= MAX_SPREAD * elongation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(stars: usize, width: f64, elongation: f64) -> Quality {
        Quality { stars, width, elongation, doubled: false }
    }

    /// A gate past its warm-up, whose history is five frames of 40 stars, width 2.0, elongation 1.1.
    fn warm() -> Gate {
        let mut g = Gate::default();
        for _ in 0..WARMUP {
            assert!(g.judge(q(40, 2.0, 1.1)));
        }
        g
    }

    #[test]
    fn a_doubled_frame_is_rejected_from_the_first() {
        assert!(!Gate::default().judge(Quality { doubled: true, ..q(40, 2.0, 1.1) }));
        assert!(!warm().judge(Quality { doubled: true, ..q(40, 2.0, 1.1) }));
    }

    #[test]
    fn the_first_five_frames_always_pass() {
        let mut g = Gate::default();
        for (i, frame) in [q(0, 0.0, 0.0), q(3, 9.0, 2.5), q(40, 2.0, 1.1), q(1, 1.0, 1.0), q(90, 2.0, 1.1)].into_iter().enumerate() {
            assert!(g.judge(frame), "frame {i}");
        }
    }

    #[test]
    fn a_trailed_frame_is_rejected_from_the_first_and_never_sets_the_baseline() {
        // a mount that was not yet tracking when the stack began (2026-12-30, M 97): streaks 7 to 9 times longer than wide
        let mut g = Gate::default();
        for _ in 0..8 {
            assert!(!g.judge(q(3, 5.0, 8.0)), "nothing before it to compare with, and still no use");
        }
        for _ in 0..WARMUP {
            assert!(g.judge(q(16, 0.8, 1.2)), "the warm-up starts at the first good frame");
        }
        assert!(!g.judge(q(16, 0.8, 1.7)), "and it is the good frames that set the measure");
        assert!(Gate::default().judge(q(20, 1.9, 3.0)), "the limit itself passes");
    }

    #[test]
    fn a_frame_with_under_half_the_median_stars_is_rejected() {
        let mut g = warm();
        assert!(!g.judge(q(19, 2.0, 1.1)));
        assert!(g.judge(q(20, 2.0, 1.1)));
    }

    #[test]
    fn a_frame_wider_or_more_elongated_than_one_and_three_tenths_times_the_median_is_rejected() {
        let mut g = warm();
        assert!(!g.judge(q(40, 2.7, 1.1)), "wider");
        assert!(!g.judge(q(40, 2.0, 1.5)), "trailed");
        assert!(g.judge(q(40, 2.5, 1.4)), "within 1.3 times of each");
    }

    #[test]
    fn a_rejected_frame_is_not_in_the_history() {
        let mut g = warm();
        for _ in 0..20 {
            assert!(!g.judge(q(5, 2.0, 1.1)), "judged against the same medians every time");
        }
    }

    #[test]
    fn no_stars_in_the_warmup_does_not_reject_or_divide_by_zero() {
        let mut g = Gate::default();
        for _ in 0..WARMUP {
            assert!(g.judge(q(0, 0.0, 0.0)));
        }
        assert!(g.judge(q(0, 0.0, 0.0)));
        assert!(g.judge(q(30, 2.0, 1.1)), "stars appearing after an empty warm-up are not rejected");
    }

    #[test]
    fn a_sparse_steady_field_passes() {
        let mut g = Gate::default();
        for _ in 0..40 {
            assert!(g.judge(q(4, 2.0, 1.1)));
        }
    }

    #[test]
    fn reset_starts_the_warmup_again() {
        let mut g = warm();
        assert!(!g.judge(q(5, 2.0, 1.1)));
        g.reset();
        assert!(g.judge(q(5, 2.0, 1.1)));
    }
}
