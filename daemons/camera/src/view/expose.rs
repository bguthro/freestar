//! Auto exposure for the scenery view: hold the picture's mean brightness near a target.

/// The mean luma to hold (stock's `ae_bri_percent` 50 is near the middle; this is a little under it).
pub const TARGET: u8 = 75;
/// The `ae_bri_percent` a view starts from, which holds `TARGET`.
pub const SCENERY_BRIGHTNESS: f64 = 50.0;

/// The mean luma for a brightness setting: a stop less at 0, a stop more at 100.
pub fn target(percent: f64) -> u8 {
    (f64::from(TARGET) * 2f64.powf((percent.clamp(0.0, 100.0) - SCENERY_BRIGHTNESS) / SCENERY_BRIGHTNESS)).round() as u8
}
const DEADBAND: u8 = 8;
/// Pictures between changes: a change takes a few frames to reach the picture.
const EVERY: u8 = 3;
const MIN_US: f64 = 30.0;
/// The longest exposure that keeps ten pictures a second, and the longest at all.
const SMOOTH_US: f64 = 100_000.0;
const MAX_US: f64 = 1_000_000.0;
/// The highest gain whose black level is held (`sensor::BLACK_OK_MAX_GAIN`); 0.3 dB a step.
const MAX_GAIN: f64 = 150.0;
const DECADES_PER_STEP: f64 = 0.015;

/// Holds one number, the total exposure (microseconds at gain 0), and splits it into exposure and gain.
pub struct AutoExposure {
    total: f64,
    waited: u8,
    last: (u64, u32),
    /// The mean luma to hold.
    pub target: u8,
}

fn gain_factor(gain: f64) -> f64 {
    10f64.powf(gain * DECADES_PER_STEP)
}

/// Exposure first, to 100 ms; then gain; then exposure to 1 s.
fn split(total: f64) -> (u64, u32) {
    let mut exposure = total.min(SMOOTH_US);
    let mut gain = 0.0;
    if total > SMOOTH_US {
        gain = ((total / SMOOTH_US).log10() / DECADES_PER_STEP).min(MAX_GAIN).round();
        if gain >= MAX_GAIN {
            exposure = (total / gain_factor(MAX_GAIN)).clamp(SMOOTH_US, MAX_US);
        }
    }
    (exposure.round() as u64, gain as u32)
}

impl AutoExposure {
    pub fn new(exposure_us: u64, gain: u32) -> AutoExposure {
        AutoExposure { total: exposure_us as f64 * gain_factor(f64::from(gain)), waited: 0, last: (exposure_us, gain), target: TARGET }
    }

    /// Takes a picture's mean luma; new exposure and gain when they should change.
    pub fn update(&mut self, mean_luma: u8) -> Option<(u64, u32)> {
        self.waited += 1;
        if self.waited < EVERY || mean_luma.abs_diff(self.target) <= DEADBAND {
            return None;
        }
        self.waited = 0;
        // half of the way in linear light (the picture is gamma 2.2), at most a doubling or a halving
        let ratio = (f64::from(self.target) / f64::from(mean_luma.max(1))).powf(2.2);
        self.total = (self.total * ratio.sqrt().clamp(0.5, 2.0)).clamp(MIN_US, MAX_US * gain_factor(MAX_GAIN));
        let next = split(self.total);
        (next != self.last).then(|| {
            self.last = next;
            next
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_brightness_setting_moves_the_target() {
        assert_eq!([target(0.0), target(50.0), target(100.0)], [38, TARGET, 150]);
        let settle = |bri: f64| {
            let mut ae = AutoExposure::new(20_000, 28);
            ae.target = target(bri);
            let mut now = (20_000, 28);
            for _ in 0..200 {
                now = ae.update(luma(2e-5, now.0, now.1)).unwrap_or(now);
            }
            luma(2e-5, now.0, now.1)
        };
        for bri in [0.0, 50.0, 100.0] {
            assert!(settle(bri).abs_diff(target(bri)) <= DEADBAND, "{bri}: {}", settle(bri));
        }
    }

    /// A scene seen through the display curve: `light` is how much linear signal a microsecond at gain 0 gives.
    fn luma(light: f64, exposure_us: u64, gain: u32) -> u8 {
        let linear = (light * exposure_us as f64 * 10f64.powf(f64::from(gain) * 0.015)).min(1.0);
        (linear.powf(1.0 / 2.2) * 255.0) as u8
    }

    /// Runs the loop on a scene; returns the settled controls, brightness and how many changes came in the last 30 steps.
    fn run(light: f64, start: (u64, u32)) -> ((u64, u32), u8, usize) {
        let mut ae = AutoExposure::new(start.0, start.1);
        let (mut now, mut late) = (start, 0);
        for i in 0..150 {
            if let Some(next) = ae.update(luma(light, now.0, now.1)) {
                now = next;
                late += usize::from(i >= 120);
            }
        }
        (now, luma(light, now.0, now.1), late)
    }

    #[test]
    fn converges_from_too_dark_and_from_too_bright_and_stays() {
        for (light, start) in [(1e-5, (30, 0)), (1e-5, (1_000_000, 150)), (1e-3, (20_000, 28)), (2e-7, (20_000, 28))] {
            let (_, y, late) = run(light, start);
            assert!(y.abs_diff(TARGET) <= 10, "light {light}: {y}");
            assert_eq!(late, 0, "light {light}: still moving");
        }
    }

    #[test]
    fn exposure_moves_first_gain_only_past_100_ms_and_long_exposures_last() {
        let ((exp, gain), ..) = run(1e-5, (30, 0));
        assert!(exp < 100_000 && gain == 0, "{exp} {gain}");
        let ((exp, gain), ..) = run(4.3e-7, (30, 0));
        assert!(exp == 100_000 && gain > 0 && gain < 150, "{exp} {gain}");
        let ((exp, gain), ..) = run(1.7e-9, (30, 0));
        assert!(exp > 100_000 && gain == 150, "{exp} {gain}");
    }

    #[test]
    fn stops_at_both_limits() {
        assert_eq!(run(0.0, (20_000, 28)).0, (1_000_000, 150));
        assert_eq!(run(1.0, (20_000, 28)).0, (30, 0));
    }

    #[test]
    fn waits_for_a_change_to_reach_the_picture() {
        let mut ae = AutoExposure::new(20_000, 28);
        let changes: Vec<bool> = (0..6).map(|_| ae.update(0).is_some()).collect();
        assert_eq!(changes, [false, false, true, false, false, true]);
    }
}
