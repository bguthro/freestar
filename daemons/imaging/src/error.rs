//! The named failures of a stacking run; `reason` is the string `freestar-stack` prints.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StackError {
    /// No input frames, or none that could be stacked.
    NoFrames,
    /// A frame whose size, gain or exposure differs from the first.
    SizeMismatch,
    /// An input that is not a readable 16-bit FITS.
    BadFits,
    /// The output file exists; it is never overwritten.
    Exists,
    /// The output path or file could not be written.
    WriteFailed,
    /// A dark run whose frames show the color pattern of light.
    LightInDark,
    /// A flat with no light on one of its color sites: nothing to divide by.
    FlatTooDark,
}

impl StackError {
    pub fn reason(&self) -> &'static str {
        match self {
            StackError::NoFrames => "no_frames",
            StackError::SizeMismatch => "size_mismatch",
            StackError::BadFits => "bad_fits",
            StackError::Exists => "exists",
            StackError::WriteFailed => "write_failed",
            StackError::LightInDark => "light_in_dark",
            StackError::FlatTooDark => "flat_too_dark",
        }
    }
}

impl std::fmt::Display for StackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason())
    }
}

impl std::error::Error for StackError {}
