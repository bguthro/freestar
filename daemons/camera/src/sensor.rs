//! Exposure and gain arithmetic for the IMX462 sensor controls.

use crate::error::CaptureError;

/// The sensor's real line time (HMAX 4400 at 148.5 MHz), microseconds. The board file's 29.0 makes stock's exposures 1.2 to 3.3% short.
pub const LINE_TIME_US: f64 = 29.63;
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

/// Stock `Gain` values with a measured sensor gain: (stock, sensor). Only 80 is measured so far: closed-wheel dark noise and
/// matched-star flux put it at sensor gain 2 to 10 and 1 to 2, so 2 (the low end of the dark estimate and the flux estimate's
/// neighbour). Other values are refused until measured (`docs/research/deferred.md`).
pub const STOCK_GAIN_TABLE: &[(u32, u32)] = &[(80, 2)];

/// The sensor `ANALOGUE_GAIN` for a stock `Gain`, or `unmapped_gain`.
pub fn sensor_gain_for_stock(stock: u32) -> Result<u32, CaptureError> {
    STOCK_GAIN_TABLE.iter().find(|(s, _)| *s == stock).map(|(_, g)| *g).ok_or(CaptureError::UnmappedGain)
}

#[cfg(test)]
mod stock_gain_tests {
    use super::*;

    #[test]
    fn stock_80_maps_and_unmeasured_values_are_refused() {
        assert_eq!(sensor_gain_for_stock(80), Ok(2));
        assert_eq!(sensor_gain_for_stock(0), Err(CaptureError::UnmappedGain));
        assert_eq!(sensor_gain_for_stock(400), Err(CaptureError::UnmappedGain));
        assert!(STOCK_GAIN_TABLE.iter().all(|(_, g)| check_gain(*g).is_ok()));
    }
}
