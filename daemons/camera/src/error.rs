//! The named failures of a capture; `reason` is the string `freestar-capture` prints.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureError {
    /// Exposure of 0, or longer than 600 s.
    BadExposure,
    /// Gain above 240.
    BadGain,
    /// A frame count outside 1 to 64.
    BadCount,
    /// A device node that does not exist or cannot be opened.
    NoNode,
    /// A frame or format that is not SRGGB12 at 1920 by 1080.
    BadFormat,
    /// A V4L2 call or the stream failed.
    CaptureFailed,
    /// The output could not be written.
    WriteFailed,
    /// The output file already exists; it is never overwritten.
    Exists,
    /// A stock gain with no measured sensor gain yet.
    UnmappedGain,
    /// A request line that is not valid JSON or has no known command.
    BadRequest,
}

impl CaptureError {
    pub fn reason(&self) -> &'static str {
        match self {
            CaptureError::BadExposure => "bad_exposure",
            CaptureError::BadGain => "bad_gain",
            CaptureError::BadCount => "bad_count",
            CaptureError::NoNode => "no_node",
            CaptureError::BadFormat => "bad_format",
            CaptureError::CaptureFailed => "capture_failed",
            CaptureError::WriteFailed => "write_failed",
            CaptureError::Exists => "exists",
            CaptureError::UnmappedGain => "unmapped_gain",
            CaptureError::BadRequest => "bad_request",
        }
    }
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason())
    }
}

impl std::error::Error for CaptureError {}
