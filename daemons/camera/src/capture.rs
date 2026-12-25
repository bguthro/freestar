//! The capture loop: validate, set the controls, stream, drop the first frame, keep `count`, always stop.

use crate::device::Device;
use crate::error::CaptureError;
use crate::frame::{RawFrame, SENSOR_HEIGHT, SENSOR_WIDTH};
use crate::sensor::{black_offset_for_gain, check_gain, exposure_lines};
use std::time::Duration;

/// The most frames one call takes.
pub const MAX_COUNT: u32 = 64;

/// How often the controls are written before giving up, and how long between tries: for a moment after another stream has stopped
/// the sensor refuses the write (EIO on the unit), and a start that gave up at once failed about one time in four.
pub(crate) const CONTROL_TRIES: u32 = 5;
const CONTROL_RETRY: Duration = Duration::from_millis(200);

/// `set_controls` on a stopped stream, tried again while the sensor refuses it.
pub(crate) fn set_controls_retrying<D: Device + ?Sized>(dev: &mut D, lines: u32, gain: u32) -> Result<(), CaptureError> {
    for _ in 1..CONTROL_TRIES {
        if dev.set_controls(lines, gain).is_ok() {
            return Ok(());
        }
        std::thread::sleep(CONTROL_RETRY);
    }
    dev.set_controls(lines, gain)
}

/// Takes `count` frames at `exposure_us` and `gain`. Nothing touches the device until the arguments are valid.
pub fn capture(
    dev: &mut dyn Device,
    exposure_us: u64,
    gain: u32,
    count: u32,
) -> Result<Vec<RawFrame>, CaptureError> {
    if count == 0 || count > MAX_COUNT {
        return Err(CaptureError::BadCount);
    }
    let lines = exposure_lines(exposure_us)?;
    let gain = check_gain(gain)?;
    let result = stream(dev, lines, gain, count);
    dev.stop();
    result
}

fn stream(dev: &mut dyn Device, lines: u32, gain: u32, count: u32) -> Result<Vec<RawFrame>, CaptureError> {
    dev.set_black_offset(black_offset_for_gain(gain));
    set_controls_retrying(dev, lines, gain)?;
    dev.start()?;
    // The first buffer may hold the exposure from before the controls took effect.
    dev.next_frame()?;
    let mut frames = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let frame = dev.next_frame()?;
        if frame.width != SENSOR_WIDTH
            || frame.height != SENSOR_HEIGHT
            || frame.data.len() != (SENSOR_WIDTH * SENSOR_HEIGHT) as usize
        {
            return Err(CaptureError::BadFormat);
        }
        frames.push(frame);
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        controls: Vec<(u32, u32)>,
        blacks: Vec<u32>,
        starts: u32,
        stops: u32,
        served: u32,
        fail_at: Option<u32>,
        refusals: usize,
        size: Option<(u32, u32)>,
    }

    impl Device for Fake {
        fn set_black_offset(&mut self, offset: u32) {
            self.blacks.push(offset);
        }
        fn set_controls(&mut self, lines: u32, gain: u32) -> Result<(), CaptureError> {
            self.controls.push((lines, gain));
            if self.controls.len() <= self.refusals {
                return Err(CaptureError::CaptureFailed);
            }
            Ok(())
        }
        fn start(&mut self) -> Result<(), CaptureError> {
            self.starts += 1;
            Ok(())
        }
        fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
            self.served += 1;
            if self.fail_at == Some(self.served) {
                return Err(CaptureError::CaptureFailed);
            }
            let (w, h) = self.size.unwrap_or((SENSOR_WIDTH, SENSOR_HEIGHT));
            // Every frame's pixels carry its own number, so the test can see which were kept.
            Ok(RawFrame { width: w, height: h, data: vec![self.served as u16; (w * h) as usize].into() })
        }
        fn stop(&mut self) {
            self.stops += 1;
        }
    }

    #[test]
    fn returns_count_frames_and_drops_the_first() {
        let mut dev = Fake::default();
        let frames = capture(&mut dev, 10_000, 0, 3).unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].data[0], 2, "the first frame the device produced is dropped");
        assert_eq!(frames[2].data[0], 4);
        assert_eq!((dev.starts, dev.stops), (1, 1));
    }

    #[test]
    fn sets_the_lines_and_gain_for_the_exposure() {
        let mut dev = Fake::default();
        capture(&mut dev, 10_000, 80, 1).unwrap();
        assert_eq!(dev.controls, vec![(337, 80)]);
    }

    #[test]
    fn the_black_offset_for_the_gain_is_set_once_before_the_controls() {
        let mut dev = Fake::default();
        capture(&mut dev, 10_000, 100, 2).unwrap();
        assert_eq!(dev.blacks, vec![38]);
    }

    #[test]
    fn bad_arguments_never_touch_the_device() {
        for (exp, gain, count, want) in [
            (10_000, 0, 0, CaptureError::BadCount),
            (10_000, 0, 65, CaptureError::BadCount),
            (0, 0, 1, CaptureError::BadExposure),
            (10_000, 241, 1, CaptureError::BadGain),
        ] {
            let mut dev = Fake::default();
            assert_eq!(capture(&mut dev, exp, gain, count).unwrap_err(), want);
            assert_eq!((dev.controls.len(), dev.starts, dev.stops), (0, 0, 0));
        }
    }

    #[test]
    fn a_failure_half_way_still_stops_once() {
        let mut dev = Fake { fail_at: Some(3), ..Default::default() };
        assert_eq!(capture(&mut dev, 10_000, 0, 4).unwrap_err(), CaptureError::CaptureFailed);
        assert_eq!((dev.starts, dev.stops), (1, 1));
    }

    #[test]
    fn a_frame_of_the_wrong_size_is_refused_and_stops() {
        let mut dev = Fake { size: Some((640, 480)), ..Default::default() };
        assert_eq!(capture(&mut dev, 10_000, 0, 1).unwrap_err(), CaptureError::BadFormat);
        assert_eq!(dev.stops, 1);
    }

    /// The sensor refuses the control write for a moment after another stream has stopped.
    #[test]
    fn a_capture_writes_the_controls_again_when_the_sensor_refuses_them() {
        let mut dev = Fake { refusals: 2, ..Default::default() };
        capture(&mut dev, 10_000, 0, 1).unwrap();
        assert_eq!(dev.controls.len(), 3);
    }

    #[test]
    fn a_start_failure_still_stops() {
        struct NoStart(u32);
        impl Device for NoStart {
            fn set_controls(&mut self, _: u32, _: u32) -> Result<(), CaptureError> {
                Ok(())
            }
            fn start(&mut self) -> Result<(), CaptureError> {
                Err(CaptureError::CaptureFailed)
            }
            fn next_frame(&mut self) -> Result<RawFrame, CaptureError> {
                unreachable!()
            }
            fn stop(&mut self) {
                self.0 += 1;
            }
        }
        let mut dev = NoStart(0);
        assert_eq!(capture(&mut dev, 10_000, 0, 1).unwrap_err(), CaptureError::CaptureFailed);
        assert_eq!(dev.0, 1);
    }
}
