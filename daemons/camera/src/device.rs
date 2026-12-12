//! What the capture loop needs from a camera; the real one is `v4l2::Camera`, tests use a fake.

use crate::error::CaptureError;
use crate::frame::RawFrame;

pub trait Device {
    /// Sets the sensor controls for `lines` of exposure and `gain`; the vertical blanking that makes room for the exposure goes with it.
    fn set_controls(&mut self, lines: u32, gain: u32) -> Result<(), CaptureError>;
    /// Queues the buffers and starts streaming.
    fn start(&mut self) -> Result<(), CaptureError>;
    /// Waits for the next frame, at most the exposure plus a margin.
    fn next_frame(&mut self) -> Result<RawFrame, CaptureError>;
    /// Stops streaming. Called exactly once per capture, also after an error; harmless when not streaming.
    fn stop(&mut self);
}
