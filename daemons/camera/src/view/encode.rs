//! H.264 encoding of the scenery picture. The trait lets tests run without the library; `X264` is the unit's.

use super::video::AccessUnit;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EncodeError {
    Open,
    BadSize,
    Failed,
}

/// The encoder `first` opens, or when it cannot, the one `second` opens: the stream goes on in software when the hardware encoder is
/// busy or fails, at the same size.
pub fn open_first(first: impl FnOnce() -> Result<Box<dyn Encoder>, EncodeError>, second: impl FnOnce() -> Result<Box<dyn Encoder>, EncodeError>) -> Result<Box<dyn Encoder>, EncodeError> {
    first().or_else(|e| {
        eprintln!("freestar-viewd: the hardware encoder did not open ({e:?}): using x264 at the same size");
        second()
    })
}

/// Encodes one 4:2:0 picture (the three planes back to back) at a time. `key` asks for a picture that decodes on its own.
pub trait Encoder: Send {
    fn encode(&mut self, i420: &[u8], pts_ms: u64, key: bool) -> Result<AccessUnit, EncodeError>;
}

pub fn i420_len(width: u32, height: u32) -> usize {
    width as usize * height as usize * 3 / 2
}

/// The rate the hardware encoder's rate control is told to expect. The stream runs at what the colour stage and the exposure allow
/// (about 9 to 20 a second), not at 30; a rate control told 30 spends a 30th of the bitrate on each picture and starves them.
pub const HARDWARE_FPS: u32 = 15;

/// The hardware encoder's bitrate (kbit/s) for a picture size: 0.3 bits a pixel at `HARDWARE_FPS` (full size about 9.3 Mbit/s), and at
/// least 2.5 Mbit/s so that the small zoomed pictures keep fast detail such as moving pine needles.
pub fn hardware_kbps(width: u32, height: u32) -> u32 {
    (width * height * 9 / 2000).max(2500)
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

#[cfg(all(target_os = "linux", feature = "mpp"))]
pub use hardware::MppEncoder;

/// Rockchip MPP through `mpp_shim.c`: the unit's hardware H.264 encoder, High profile, SPS and PPS before every key picture.
#[cfg(all(target_os = "linux", feature = "mpp"))]
mod hardware {
    use super::*;
    use std::ffi::{c_int, c_void};

    extern "C" {
        fn fs_mpp_open(width: c_int, height: c_int, fps: c_int, kbps: c_int) -> *mut c_void;
        fn fs_mpp_encode(h: *mut c_void, i420: *const u8, pts_ms: i64, key: c_int, out: *mut *const u8, is_key: *mut c_int) -> c_int;
        fn fs_mpp_close(h: *mut c_void);
    }

    pub struct MppEncoder {
        handle: *mut c_void,
        width: u32,
        height: u32,
    }

    // SAFETY: the handle is used by one thread at a time (`encode` takes `&mut self`).
    unsafe impl Send for MppEncoder {}

    impl MppEncoder {
        pub fn new(width: u32, height: u32, fps: u32, kbps: u32) -> Result<MppEncoder, EncodeError> {
            // SAFETY: plain values in; a null result is the failure (no device, no buffers, a refused setting).
            let handle = unsafe { fs_mpp_open(width as c_int, height as c_int, fps as c_int, kbps as c_int) };
            if handle.is_null() {
                return Err(EncodeError::Open);
            }
            Ok(MppEncoder { handle, width, height })
        }
    }

    impl Encoder for MppEncoder {
        fn encode(&mut self, i420: &[u8], pts_ms: u64, key: bool) -> Result<AccessUnit, EncodeError> {
            check_size(self.width, self.height, i420)?;
            let (mut out, mut is_key) = (std::ptr::null(), 0);
            // SAFETY: the buffer holds a whole picture (checked above); the output stays valid until the next call.
            let n = unsafe { fs_mpp_encode(self.handle, i420.as_ptr(), pts_ms as i64, c_int::from(key), &mut out, &mut is_key) };
            if n <= 0 {
                return Err(EncodeError::Failed);
            }
            // SAFETY: the shim holds the access unit's `n` bytes at `out`.
            let data = unsafe { std::slice::from_raw_parts(out, n as usize) }.to_vec();
            Ok(AccessUnit { data, key: is_key != 0, pts_ms })
        }
    }

    impl Drop for MppEncoder {
        fn drop(&mut self) {
            // SAFETY: opened in `new`, closed once.
            unsafe { fs_mpp_close(self.handle) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An encoder that only says which it is: `BadSize` for "hardware", `Failed` for "software".
    struct Named(&'static str);
    impl Encoder for Named {
        fn encode(&mut self, _: &[u8], _: u64, _: bool) -> Result<AccessUnit, EncodeError> {
            Err(if self.0 == "hardware" { EncodeError::BadSize } else { EncodeError::Failed })
        }
    }
    fn named(name: &'static str) -> Result<Box<dyn Encoder>, EncodeError> {
        Ok(Box::new(Named(name)))
    }
    fn which(mut e: Box<dyn Encoder>) -> &'static str {
        if matches!(e.encode(&[], 0, false), Err(EncodeError::BadSize)) {
            "hardware"
        } else {
            "software"
        }
    }

    #[test]
    fn the_first_encoder_that_opens_is_used_and_the_second_is_not_tried_when_the_first_works() {
        let mut tried_second = false;
        let e = open_first(|| named("hardware"), || {
            tried_second = true;
            named("software")
        })
        .unwrap();
        assert_eq!(which(e), "hardware");
        assert!(!tried_second);
        // the first fails: the second is used at once, not an error
        let e = open_first(|| Err(EncodeError::Open), || named("software")).unwrap();
        assert_eq!(which(e), "software");
        // both fail: the error is the second one's
        assert!(matches!(open_first(|| Err(EncodeError::Open), || Err(EncodeError::BadSize)).err(), Some(EncodeError::BadSize)));
    }

    #[test]
    fn wrong_sized_input_is_an_error() {
        assert_eq!(i420_len(1080, 1920), 3_110_400);
        assert_eq!(check_size(4, 2, &[0; 12]), Ok(()));
        assert_eq!(check_size(4, 2, &[0; 11]), Err(EncodeError::BadSize));
    }

    #[test]
    fn the_hardware_bitrate_is_a_third_of_a_bit_a_pixel_with_a_floor_for_the_zoomed_pictures() {
        assert_eq!(hardware_kbps(1080, 1920), 9331);
        assert_eq!((hardware_kbps(536, 960), hardware_kbps(264, 480)), (2500, 2500));
        assert_eq!(HARDWARE_FPS, 15);
    }

    #[test]
    fn a_wrong_sized_picture_is_refused_by_every_encoder_through_one_check() {
        for (w, h) in [(1080, 1920), (536, 960), (264, 480)] {
            assert_eq!(check_size(w, h, &vec![0; i420_len(w, h)]), Ok(()), "{w}x{h}");
            assert_eq!(check_size(w, h, &vec![0; i420_len(w, h) - 1]), Err(EncodeError::BadSize), "{w}x{h} short");
            assert_eq!(check_size(w, h, &vec![0; i420_len(w, h) + 1]), Err(EncodeError::BadSize), "{w}x{h} long");
        }
    }

    /// On the unit only (`cargo test --features mpp -- --ignored`): the real encoder, with a picture that changes every time.
    #[cfg(all(target_os = "linux", feature = "mpp"))]
    #[test]
    #[ignore]
    fn the_hardware_encoder_starts_on_a_key_picture_with_sps_and_pps_and_obeys_a_key_request() {
        fn nal_types(data: &[u8]) -> Vec<u8> {
            (0..data.len().saturating_sub(3)).filter(|&i| data[i..i + 3] == [0, 0, 1]).map(|i| data[i + 3] & 0x1f).collect()
        }
        let (w, h) = (1080, 1920);
        let mut enc = MppEncoder::new(w, h, 30, 6000).expect("the encoder opens");
        let mut keys = Vec::new();
        for n in 0..30u32 {
            let mut pic = vec![0u8; i420_len(w, h)];
            for (i, b) in pic.iter_mut().enumerate() {
                *b = ((i as u32 / 7 + n * 13) & 0xff) as u8;
            }
            let au = enc.encode(&pic, u64::from(n) * 33, n == 15).expect("a picture encodes");
            assert!(!au.data.is_empty());
            assert_eq!(au.pts_ms, u64::from(n) * 33);
            let types = nal_types(&au.data);
            if au.key {
                assert!(types.starts_with(&[7, 8]), "key picture {n} starts with SPS and PPS: {types:?}");
                assert!(types.contains(&5), "key picture {n} holds an IDR slice: {types:?}");
                keys.push(n);
            } else {
                assert!(!types.contains(&7) && !types.contains(&5), "picture {n} is a plain slice: {types:?}");
            }
        }
        assert_eq!(keys.first(), Some(&0), "the first picture is a key picture");
        assert!(keys.contains(&15), "the requested key picture came: {keys:?}");
        assert!(matches!(enc.encode(&[0; 10], 0, false), Err(EncodeError::BadSize)));
    }

    #[cfg(all(target_os = "linux", feature = "mpp"))]
    #[test]
    fn the_hardware_encoder_can_move_to_the_encoding_thread() {
        fn send<T: Send>() {}
        send::<MppEncoder>();
    }
}
