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
/// Measured on the unit (2026-12-12, wheel closed, 10 ms, `cam_s_off` 200): how many black-level units (16 counts each)
/// the median falls below its gain-0 value at each gain. The fall does not depend on the black level set.
const BLACK_DROP: &[(u32, u32)] =
    &[(0, 0), (30, 0), (35, 1), (50, 2), (60, 3), (70, 5), (80, 7), (90, 11), (100, 16), (110, 23), (120, 33), (130, 47), (140, 67), (150, 95)];

/// The `cam_s_off` value that keeps the black pedestal at its gain-0 level at `gain`: the default plus the measured
/// fall, interpolated and rounded up. Above `BLACK_OK_MAX_GAIN` it stays at the value for that gain.
pub fn black_offset_for_gain(gain: u32) -> u32 {
    let g = gain.min(BLACK_OK_MAX_GAIN);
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

/// Stock `Gain` values with a measured sensor gain: (stock, sensor). Measured on the sky on 2026-12-12 (10 s frames of one field, wheel open): the
/// background median and noise, and the bright-pixel tail, of stock's saved sub-frames at stock gains 0 to 200 against `freestar-camerad` frames at
/// sensor gains 2 to 68 (`docs/validation/sky-night-2026-12-13.md`). Stock's `Gain` is in 0.1 dB steps and the sensor's in 0.3 dB, and stock 80 is
/// sensor 28: sensor = 28 + (stock - 80) / 3, rounded; stock 0 sits at the sensor's flat low end. Other values are refused until measured.
pub const STOCK_GAIN_TABLE: &[(u32, u32)] = &[(0, 1), (20, 8), (40, 15), (60, 21), (80, 28), (100, 35), (120, 41), (160, 55), (200, 68)];

/// The sensor `ANALOGUE_GAIN` for a stock `Gain`, or `unmapped_gain`.
pub fn sensor_gain_for_stock(stock: u32) -> Result<u32, CaptureError> {
    STOCK_GAIN_TABLE.iter().find(|(s, _)| *s == stock).map(|(_, g)| *g).ok_or(CaptureError::UnmappedGain)
}

#[cfg(test)]
mod black_tests {
    use super::*;

    #[test]
    fn the_black_offset_is_the_default_until_the_fall_starts_then_rises() {
        assert_eq!(black_offset_for_gain(0), 30);
        assert_eq!(black_offset_for_gain(30), 30);
        assert_eq!(black_offset_for_gain(40), 32, "1.33 units between 35 (1) and 50 (2), rounded up");
        assert_eq!(black_offset_for_gain(80), 37);
        assert_eq!(black_offset_for_gain(100), 46);
        assert_eq!(black_offset_for_gain(150), 125);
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
        assert_eq!(sensor_gain_for_stock(80), Ok(28));
        assert_eq!(sensor_gain_for_stock(0), Ok(1));
        assert_eq!(sensor_gain_for_stock(200), Ok(68));
        assert_eq!(sensor_gain_for_stock(90), Err(CaptureError::UnmappedGain));
        assert_eq!(sensor_gain_for_stock(400), Err(CaptureError::UnmappedGain));
        assert!(STOCK_GAIN_TABLE.iter().all(|(_, g)| check_gain(*g).is_ok()));
    }
}
