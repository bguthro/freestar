//! The metrics `freestar-stackd` keeps (names and labels in `docs/superpowers/specs/2026-12-12-telemetry-design.md`).
//! Labels come from fixed sets: a drop reason the solver invents lands in `other`, so the series count never grows with the sky.

use freestar_telemetry::{Counter, Gauge, Histogram, Registry};
use std::time::Duration;

static SECONDS: [f64; 13] = [0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 60.0, 120.0, 600.0];
const REASONS: [&str; 15] = [
    "not_grbg",
    "off_target",
    "size_mismatch",
    "no_match",
    "no_tile",
    "no_hint",
    "too_few_stars",
    "timeout",
    "bad_fits",
    "tile_load_failed",
    "too_few_matches",
    "improbable",
    "mirrored",
    "poor_quality",
    "other",
];

/// The label for a drop reason: one of the fixed set, else `other`.
pub fn reason_label(reason: &str) -> &'static str {
    REASONS.iter().find(|r| **r == reason).copied().unwrap_or("other")
}

pub struct StackMetrics {
    stacked: Counter,
    dropped: Vec<(&'static str, Counter)>,
    capture: Histogram,
    solve: Histogram,
    stack: Histogram,
    frames: Gauge,
    failed: Counter,
    dark_ok: Counter,
    dark_stopped: Counter,
    dark_failed: Counter,
    soc: Gauge,
    sensor: Gauge,
    unsaved: Vec<(&'static str, Counter)>,
}

impl StackMetrics {
    pub fn new(r: &Registry) -> StackMetrics {
        const FRAMES: &str = "Frames offered to the live stack, by result.";
        let stage = |s| r.histogram("freestar_frame_seconds", "Seconds a frame spends in each stage.", &[("stage", s)], &SECONDS);
        let dark = |s| r.counter("freestar_dark_runs_total", "Dark-library runs, by result.", &[("result", s)]);
        StackMetrics {
            stacked: r.counter("freestar_stack_frames_total", FRAMES, &[("result", "stacked"), ("reason", "")]),
            dropped: REASONS.iter().map(|x| (*x, r.counter("freestar_stack_frames_total", FRAMES, &[("result", "dropped"), ("reason", x)]))).collect(),
            capture: stage("capture"),
            solve: stage("solve"),
            stack: stage("stack"),
            frames: r.gauge("freestar_stack_frames", "Frames in the current stack.", &[]),
            failed: r.counter("freestar_stack_failed_total", "Stacks ended by a camera failure.", &[]),
            dark_ok: dark("ok"),
            dark_stopped: dark("stopped"),
            dark_failed: dark("failed"),
            soc: r.gauge("freestar_soc_temperature_celsius", "SoC temperature.", &[]),
            sensor: r.gauge("freestar_sensor_temperature_celsius", "Sensor temperature from the IMU, C (what stock names its dark masters by).", &[]),
            unsaved: ["no_room", "write_failed"].iter().map(|x| (*x, r.counter("freestar_subframes_unsaved_total", "Sub-frames not saved to the album, by reason.", &[("reason", x)]))).collect(),
        }
    }

    pub fn capture(&self, d: Duration) {
        self.capture.observe(d.as_secs_f64());
    }
    /// A frame went through: its solve and stack times, and the stack size after it.
    pub fn stacked(&self, solve: Duration, stack: Duration, frames: u64) {
        self.solve.observe(solve.as_secs_f64());
        self.stack.observe(stack.as_secs_f64());
        self.stacked.inc();
        self.frames.set(frames as f64);
    }
    /// A new stack has no frames yet: the last one's count must not linger.
    pub fn stack_started(&self) {
        self.frames.set(0.0);
    }
    pub fn dropped(&self, reason: &str, solve: Duration) {
        // a frame refused before the solver saw it (`not_grbg`, `size_mismatch`) has no solve time
        if !solve.is_zero() {
            self.solve.observe(solve.as_secs_f64());
        }
        let label = reason_label(reason);
        if let Some((_, c)) = self.dropped.iter().find(|(l, _)| *l == label) {
            c.inc();
        }
    }
    pub fn failed(&self) {
        self.failed.inc();
    }
    pub fn dark_run(&self, result: &str) {
        match result {
            "ok" => self.dark_ok.inc(),
            "stopped" => self.dark_stopped.inc(),
            _ => self.dark_failed.inc(),
        }
    }
    /// A sub-frame was not saved: `no_room` (the partition is nearly full) or `write_failed`.
    pub fn unsaved(&self, reason: &str) {
        if let Some((_, c)) = self.unsaved.iter().find(|(l, _)| *l == reason) {
            c.inc();
        }
    }
    pub fn soc(&self, celsius: f64) {
        self.soc.set(celsius);
    }
    pub fn sensor(&self, celsius: f64) {
        self.sensor.set(celsius);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_dropped_before_the_solver_takes_no_solve_time_and_a_new_stack_starts_at_no_frames() {
        let r = Registry::new();
        let m = StackMetrics::new(&r);
        m.stacked(Duration::from_secs(1), Duration::from_secs(1), 7);
        m.dropped("size_mismatch", Duration::ZERO);
        m.stack_started();
        let text = r.render();
        assert!(text.contains("freestar_frame_seconds_count{stage=\"solve\"} 1"), "{text}");
        assert!(text.contains("\nfreestar_stack_frames 0\n"), "{text}");
    }

    #[test]
    fn a_reason_outside_the_fixed_set_is_other() {
        assert_eq!(reason_label("no_match"), "no_match");
        assert_eq!(reason_label("not_grbg"), "not_grbg");
        assert_eq!(reason_label("size_mismatch"), "size_mismatch");
        assert_eq!(reason_label("no_tile"), "no_tile");
        assert_eq!(reason_label("no_hint"), "no_hint");
        for r in ["too_few_stars", "timeout", "bad_fits", "tile_load_failed", "too_few_matches", "improbable", "mirrored", "poor_quality"] {
            assert_eq!(reason_label(r), r);
        }
        assert_eq!(reason_label("anything else"), "other");
        assert_eq!(reason_label(""), "other");
    }
}
