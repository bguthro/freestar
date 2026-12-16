//! H.264 encoding of the scenery picture. The trait lets tests run without the library; `X264` is the unit's.

use super::video::AccessUnit;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EncodeError {
    Open,
    BadSize,
    Failed,
}

/// Encodes one 4:2:0 picture (the three planes back to back) at a time. `key` asks for a picture that decodes on its own.
pub trait Encoder: Send {
    fn encode(&mut self, i420: &[u8], pts_ms: u64, key: bool) -> Result<AccessUnit, EncodeError>;
}

pub fn i420_len(width: u32, height: u32) -> usize {
    width as usize * height as usize * 3 / 2
}

pub fn check_size(width: u32, height: u32, i420: &[u8]) -> Result<(), EncodeError> {
    if i420.len() == i420_len(width, height) {
        Ok(())
    } else {
        Err(EncodeError::BadSize)
    }
}

#[cfg(target_os = "linux")]
pub use linux::X264;

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::ffi::{c_int, c_void};

    extern "C" {
        fn fs_x264_open(width: c_int, height: c_int, fps: c_int, kbps: c_int) -> *mut c_void;
        fn fs_x264_encode(h: *mut c_void, i420: *const u8, pts_ms: i64, key: c_int, out: *mut *const u8, is_key: *mut c_int) -> c_int;
        fn fs_x264_close(h: *mut c_void);
    }

    /// libx264 through `x264_shim.c`: ultrafast, zero latency, a key picture every second.
    pub struct X264 {
        handle: *mut c_void,
        width: u32,
        height: u32,
    }

    // SAFETY: the handle is used by one thread at a time (`encode` takes `&mut self`).
    unsafe impl Send for X264 {}

    impl X264 {
        pub fn new(width: u32, height: u32, fps: u32, kbps: u32) -> Result<X264, EncodeError> {
            // SAFETY: plain values in; a null result is the failure.
            let handle = unsafe { fs_x264_open(width as c_int, height as c_int, fps as c_int, kbps as c_int) };
            if handle.is_null() {
                return Err(EncodeError::Open);
            }
            Ok(X264 { handle, width, height })
        }
    }

    impl Encoder for X264 {
        fn encode(&mut self, i420: &[u8], pts_ms: u64, key: bool) -> Result<AccessUnit, EncodeError> {
            check_size(self.width, self.height, i420)?;
            let (mut out, mut is_key) = (std::ptr::null(), 0);
            // SAFETY: the buffer holds a whole picture (checked above); the output stays valid until the next call.
            let n = unsafe { fs_x264_encode(self.handle, i420.as_ptr(), pts_ms as i64, c_int::from(key), &mut out, &mut is_key) };
            if n <= 0 {
                return Err(EncodeError::Failed);
            }
            // SAFETY: x264 gives the NAL units of one picture back to back, `n` bytes from `out`.
            let data = unsafe { std::slice::from_raw_parts(out, n as usize) }.to_vec();
            Ok(AccessUnit { data, key: is_key != 0, pts_ms })
        }
    }

    impl Drop for X264 {
        fn drop(&mut self) {
            // SAFETY: opened in `new`, closed once.
            unsafe { fs_x264_close(self.handle) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_sized_input_is_an_error() {
        assert_eq!(i420_len(1080, 1920), 3_110_400);
        assert_eq!(check_size(4, 2, &[0; 12]), Ok(()));
        assert_eq!(check_size(4, 2, &[0; 11]), Err(EncodeError::BadSize));
    }
}
