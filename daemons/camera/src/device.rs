//! What the capture loop needs from a camera; the real one is `v4l2::Camera`, tests use a fake.

use crate::error::CaptureError;
use crate::frame::{RawFrame, SENSOR_HEIGHT, SENSOR_WIDTH};

pub trait Device {
    /// Sets the sensor controls for `lines` of exposure and `gain`; the vertical blanking that makes room for the exposure goes with it.
    fn set_controls(&mut self, lines: u32, gain: u32) -> Result<(), CaptureError>;
    /// Sets the sensor's black level (`cam_s_off`) so the pedestal holds at this gain. Called before `set_controls`; the default does nothing.
    fn set_black_offset(&mut self, _offset: u32) {}
    /// Queues the buffers and starts streaming.
    fn start(&mut self) -> Result<(), CaptureError>;
    /// Waits for the next frame, at most the exposure plus a margin.
    fn next_frame(&mut self) -> Result<RawFrame, CaptureError>;
    /// Waits for the next frame and puts its samples into `out` (a whole frame), where the caller wants them: the camera service gives it a
    /// place in shared memory. The default goes through `next_frame` and copies; the real camera unpacks straight into `out`.
    fn next_frame_into(&mut self, out: &mut [u16]) -> Result<(), CaptureError> {
        let frame = self.next_frame()?;
        if frame.width != SENSOR_WIDTH || frame.height != SENSOR_HEIGHT || frame.data.len() != out.len() {
            return Err(CaptureError::BadFormat);
        }
        out.copy_from_slice(&frame.data);
        Ok(())
    }
    /// Takes the next frame and throws it away, as cheaply as the device can.
    fn skip_frame(&mut self) -> Result<(), CaptureError> {
        self.next_frame().map(|_| ())
    }
    /// A way to ask whether the wait for a frame should be given up (the client has gone). The default ignores it.
    fn set_abort(&mut self, _abort: Box<dyn Fn() -> bool + Send>) {}
    /// Stops streaming. Called exactly once per capture, also after an error; harmless when not streaming.
    fn stop(&mut self);
}
