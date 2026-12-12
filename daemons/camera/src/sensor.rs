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
        ];
        let mut reasons: Vec<&str> = all.iter().map(|e| e.reason()).collect();
        reasons.sort();
        reasons.dedup();
        assert_eq!(reasons.len(), all.len());
        assert!(reasons.iter().all(|r| r.chars().all(|c| c.is_ascii_lowercase() || c == '_')));
    }
}
