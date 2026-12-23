//! Exposure and gain arithmetic for the IMX462 sensor controls.

use crate::error::CaptureError;

/// The sensor's real line time (HMAX 4400 at 148.5 MHz), microseconds. The board file's 29.0 makes stock's exposures 1.2 to 3.3% short.
pub const LINE_TIME_US: f64 = 29.63;
/// From this many lines (about 3 s) the sensor driver times the exposure from the SoC (slave mode), and restarts its stream to get there.
pub const SLAVE_LINES: u32 = 101_252;
/// The longest exposure accepted, microseconds.
pub const MAX_EXPOSURE_US: u64 = 600_000_000;
/// The highest `ANALOGUE_GAIN`.
pub const MAX_GAIN: u32 = 240;

/// The `EXPOSURE` control value (lines) for an exposure in microseconds.
pub fn exposure_lines(exposure_us: u64) -> Result<u32, CaptureError> {
    if exposure_us == 0 || exposure_us > MAX_EXPOSURE_US {
        return Err(CaptureError::BadExposure);
    }
    Ok((exposure_us as f64 / LINE_TIME_US).floor() as u32)
}

/// The sensor's frame height in lines, and the shortest vertical total (VMAX 1125, so 45 lines of blanking).
const ACTIVE_LINES: u32 = 1080;
const MIN_VMAX: u32 = 1125;

/// The `VBLANK` control value that lets `lines` of exposure fit: VMAX = max(1125, lines + 2), minus the 1080 active lines.
pub fn vblank_for(lines: u32) -> u32 {
    MIN_VMAX.max(lines.saturating_add(2)) - ACTIVE_LINES
}

/// `gain` when it is one the sensor control takes.
pub fn check_gain(gain: u32) -> Result<u32, CaptureError> {
    if gain > MAX_GAIN {
        return Err(CaptureError::BadGain);
    }
    Ok(gain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::CaptureError;

    #[test]
    fn exposure_is_floored_lines_at_the_real_line_time() {
        assert_eq!(exposure_lines(10_000), Ok(337));
        assert_eq!(exposure_lines(2_000_000), Ok(67_499));
    }

    #[test]
    fn exposure_zero_and_huge_are_refused() {
        assert_eq!(exposure_lines(0), Err(CaptureError::BadExposure));
        assert_eq!(exposure_lines(u64::MAX), Err(CaptureError::BadExposure));
        assert_eq!(exposure_lines(600_000_001), Err(CaptureError::BadExposure));
        assert!(exposure_lines(600_000_000).is_ok());
    }

    #[test]
    fn vblank_makes_room_for_the_exposure() {
        // 337 lines fit in the shortest frame (45 lines of blanking); a 2 s exposure needs VMAX = lines + 2.
        assert_eq!(vblank_for(337), 45);
        assert_eq!(vblank_for(1123), 45);
        assert_eq!(vblank_for(1124), 46);
        assert_eq!(vblank_for(67_499), 67_499 + 2 - 1080);
        assert_eq!(vblank_for(u32::MAX), u32::MAX - 1080);
    }

    #[test]
    fn gain_tops_out_at_240() {
        assert_eq!(check_gain(0), Ok(0));
        assert_eq!(check_gain(240), Ok(240));
        assert_eq!(check_gain(241), Err(CaptureError::BadGain));
    }

    #[test]
    fn every_reason_is_distinct_and_snake_case() {
        let all = [
            CaptureError::BadExposure,
            CaptureError::BadGain,
            CaptureError::BadCount,
            CaptureError::NoNode,
            CaptureError::BadFormat,
            CaptureError::CaptureFailed,
            CaptureError::WriteFailed,
            CaptureError::Exists,
            CaptureError::UnmappedGain,
            CaptureError::BadRequest,
        ];
        let mut reasons: Vec<&str> = all.iter().map(|e| e.reason()).collect();
        reasons.sort();
        reasons.dedup();
        assert_eq!(reasons.len(), all.len());
        assert!(reasons.iter().all(|r| r.chars().all(|c| c.is_ascii_lowercase() || c == '_')));
    }
}

/// The sensor's default black level (`cam_s_off`): a pedestal of 30 x 16 = 480 in the 16-bit frame (median 464 measured).
pub const BLACK_DEFAULT: u32 = 30;
/// The highest gain with a measured black-level correction; above it the black level is not held (the median falls
/// toward zero and the sensor goes into a different regime near 170).
pub const BLACK_OK_MAX_GAIN: u32 = 150;
/// From this gain the sensor runs in high conversion gain with the register this many steps lower: the same signal with about half the
/// read noise (measured on the unit, `docs/validation/night-2026-12-22.md`). It is stock's own switch at its gain 80. The gain this crate
/// takes and reports stays on the one scale, as if there were no switch.
pub const HCG_FROM_GAIN: u32 = 28;

/// (high conversion gain, the `ANALOGUE_GAIN` register) for a gain.
pub fn conversion_for(gain: u32) -> (bool, u32) {
    if gain >= HCG_FROM_GAIN {
        (true, gain - HCG_FROM_GAIN)
    } else {
        (false, gain)
    }
}

/// Measured on the unit (2026-12-23, wheel closed, 100 us, high conversion gain): how many black-level units (16 counts each) the median
/// falls below its low-gain value at each register gain. In low conversion gain, used only below `HCG_FROM_GAIN`, it does not fall.
const BLACK_DROP: &[(u32, u32)] = &[(0, 0), (10, 0), (30, 1), (50, 3), (70, 7), (90, 16), (106, 28), (122, 49)];

/// The `cam_s_off` value that keeps the black pedestal at its gain-0 level at `gain`: the default plus the measured
/// fall, interpolated and rounded up. Above `BLACK_OK_MAX_GAIN` it stays at the value for that gain.
pub fn black_offset_for_gain(gain: u32) -> u32 {
    let (hcg, g) = conversion_for(gain.min(BLACK_OK_MAX_GAIN));
    if !hcg {
        return BLACK_DEFAULT;
    }
    let i = BLACK_DROP.iter().rposition(|(x, _)| *x <= g).unwrap_or(0);
    let (g0, d0) = BLACK_DROP[i];
    let drop = match BLACK_DROP.get(i + 1) {
        Some(&(g1, d1)) if g1 > g0 => {
            // Ceiling of the linear interpolation, in integers.
            d0 + ((d1 - d0) * (g - g0)).div_ceil(g1 - g0)
        }
        _ => d0,
    };
    BLACK_DEFAULT + drop
}

/// The sensor `ANALOGUE_GAIN` for a stock `Gain` (0 to 400, stock's own top), or `unmapped_gain`. Read from the sensor while the stock
/// imager ran (`docs/validation/night-2026-12-22.md`): gain / 3 below 80; from 80 high conversion gain and (gain - 80) / 3. We run in
/// low conversion gain, where the same signal is 28 steps more (`docs/validation/sky-night-2026-12-13.md`).
pub fn sensor_gain_for_stock(stock: u32) -> Result<u32, CaptureError> {
    match stock {
        0..=79 => Ok(stock / 3),
        80..=400 => Ok(28 + (stock - 80) / 3),
        _ => Err(CaptureError::UnmappedGain),
    }
}

#[cfg(test)]
mod black_tests {
    use super::*;

    #[test]
    fn from_gain_28_the_sensor_runs_in_high_conversion_gain() {
        // as stock does from its gain 80 (D85): same signal, about half the read noise, measured on the unit
        assert_eq!(conversion_for(0), (false, 0));
        assert_eq!(conversion_for(27), (false, 27));
        assert_eq!(conversion_for(28), (true, 0));
        assert_eq!(conversion_for(134), (true, 106));
        assert_eq!(conversion_for(MAX_GAIN), (true, 212));
    }

    #[test]
    fn the_black_offset_is_the_default_until_the_fall_starts_then_rises() {
        // the fall is by register gain, so it starts 28 steps later than the gain asked for
        for (gain, offset) in [(0, 30), (27, 30), (28, 30), (38, 30), (58, 31), (78, 33), (80, 34), (98, 37), (118, 46), (134, 58), (150, 79)] {
            assert_eq!(black_offset_for_gain(gain), offset, "gain {gain}");
        }
    }

    #[test]
    fn it_never_falls_as_gain_rises_and_stays_put_above_the_measured_range() {
        let mut last = 0;
        for g in 0..=MAX_GAIN {
            let o = black_offset_for_gain(g);
            assert!(o >= last, "gain {g}");
            assert!(o <= 511, "cam_s_off takes below 512");
            last = o;
        }
        assert_eq!(black_offset_for_gain(240), black_offset_for_gain(BLACK_OK_MAX_GAIN));
    }
}

#[cfg(test)]
mod stock_gain_tests {
    use super::*;

    #[test]
    fn stock_80_maps_and_unmeasured_values_are_refused() {
        // stock's own register values, read on the unit (D33): gain / 3 below 80; from 80 high conversion gain and (gain - 80) / 3.
        // We stay in low conversion gain, where that is 28 steps more (measured on the sky).
        for (stock, sensor) in [(0, 0), (20, 6), (79, 26), (80, 28), (83, 29), (200, 68), (250, 84), (400, 134)] {
            assert_eq!(sensor_gain_for_stock(stock), Ok(sensor), "stock {stock}");
        }
        assert_eq!(sensor_gain_for_stock(401), Err(CaptureError::UnmappedGain), "stock refuses it too");
        assert!((0..=400).all(|g| check_gain(sensor_gain_for_stock(g).unwrap()).is_ok()));
    }
}
