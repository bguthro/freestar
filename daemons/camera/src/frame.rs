//! A raw sensor frame and its rotation to stock's orientation.

/// The sensor's width and height in pixels (SRGGB12, 1920 by 1080).
pub const SENSOR_WIDTH: u32 = 1920;
pub const SENSOR_HEIGHT: u32 = 1080;

/// One frame as the sensor delivers it: `width * height` values, row by row, 12-bit data shifted left by 4 in 16 bits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFrame {
    pub width: u32,
    pub height: u32,
    pub data: FrameData,
}

/// Samples that live somewhere else (the camera service's shared memory); dropping them gives the place back.
pub trait Words: Send + Sync {
    fn words(&self) -> &[u16];
}

/// A frame's samples: its own, or a view of shared memory that is read in place.
pub enum FrameData {
    Owned(Vec<u16>),
    Shared(Box<dyn Words>),
}

impl std::ops::Deref for FrameData {
    type Target = [u16];
    fn deref(&self) -> &[u16] {
        match self {
            FrameData::Owned(v) => v,
            FrameData::Shared(w) => w.words(),
        }
    }
}

impl From<Vec<u16>> for FrameData {
    fn from(v: Vec<u16>) -> Self {
        FrameData::Owned(v)
    }
}

impl FrameData {
    /// The samples as a `Vec`: the frame's own, or a copy of the shared ones.
    pub fn into_vec(self) -> Vec<u16> {
        match self {
            FrameData::Owned(v) => v,
            FrameData::Shared(w) => w.words().to_vec(),
        }
    }
}

impl Clone for FrameData {
    fn clone(&self) -> Self {
        FrameData::Owned(self.to_vec())
    }
}

impl PartialEq for FrameData {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Eq for FrameData {}

impl std::fmt::Debug for FrameData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FrameData({} samples, {})", self.len(), if matches!(self, FrameData::Owned(_)) { "own" } else { "shared" })
    }
}

/// The frame turned 90 degrees clockwise: pixel (x, y) goes to (height - 1 - y, x). The sensor's RGGB becomes stock's GRBG.
pub fn rotate_cw(frame: &RawFrame) -> RawFrame {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let mut data = vec![0u16; w * h];
    for y in 0..h {
        for x in 0..w {
            // The new frame is `h` wide; pixel (x, y) lands in column h - 1 - y, row x.
            data[x * h + (h - 1 - y)] = frame.data[y * w + x];
        }
    }
    RawFrame { width: frame.height, height: frame.width, data: data.into() }
}

/// Unpacks one row of the driver's compact 12-bit memory mode: two pixels in three bytes, least significant bits first
/// (pixel 0 = byte 0 and the low nibble of byte 1; pixel 1 = the high nibble of byte 1 and byte 2). Each value is shifted left
/// by 4 into 16 bits, as stock saves them. `row` holds at least `width * 3 / 2` bytes.
pub fn unpack_compact12(row: &[u8], width: usize) -> Vec<u16> {
    let mut out = vec![0; width];
    unpack_compact12_into(row, &mut out);
    out
}

extern "C" {
    fn fs_copy_uncached(dst: *mut u8, src: *const u8, n: usize);
}

/// `dst.copy_from_slice(src)` for the driver's uncached buffers (see `colour_neon.c`).
fn copy_uncached(dst: &mut [u8], src: &[u8]) {
    assert_eq!(dst.len(), src.len());
    // SAFETY: both slices are `len` bytes and do not overlap (one is a mapping, the other a Vec).
    unsafe { fs_copy_uncached(dst.as_mut_ptr(), src.as_ptr(), dst.len()) }
}

fn unpack_compact12_into(row: &[u8], out: &mut [u16]) {
    for (pair, b) in out.chunks_mut(2).zip(row.chunks(3)) {
        pair[0] = (b[0] as u16 | ((b[1] as u16 & 0x0f) << 8)) << 4;
        if let Some(second) = pair.get_mut(1) {
            *second = ((b[1] as u16 >> 4) | ((b[2] as u16) << 4)) << 4;
        }
    }
}

/// The whole picture from the driver's buffer, `height` rows `stride` bytes apart, compact 12-bit or plain 16-bit.
/// The rows go to two cores in bands: the buffer is uncached DMA memory, and one core takes over 100 ms for a frame.
pub fn unpack_rows(src: &[u8], stride: usize, width: usize, height: usize, compact: bool) -> Vec<u16> {
    let mut out = vec![0u16; width * height];
    unpack_rows_into(src, stride, width, height, compact, &mut out);
    out
}

/// `unpack_rows` into a buffer of the caller's: `out` holds `width * height` samples.
pub fn unpack_rows_into(src: &[u8], stride: usize, width: usize, height: usize, compact: bool, out: &mut [u16]) {
    assert_eq!(out.len(), width * height);
    let row_bytes = if compact { width * 3 / 2 } else { width * 2 };
    // two threads read the driver's buffer as fast as four (measured on the unit) and leave the cores to the colour stage
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).min(2);
    let band = height.div_ceil(cores).max(1);
    std::thread::scope(|scope| {
        for (n, rows) in out.chunks_mut(band * width).enumerate() {
            scope.spawn(move || {
                // each row is copied out in one block first: reading uncached memory byte by byte is far slower
                let mut row = vec![0u8; row_bytes];
                for (i, pixels) in rows.chunks_mut(width).enumerate() {
                    let at = (n * band + i) * stride;
                    copy_uncached(&mut row, &src[at..at + row_bytes]);
                    if compact {
                        unpack_compact12_into(&row, pixels);
                    } else {
                        pixels.iter_mut().zip(row.chunks_exact(2)).for_each(|(p, b)| *p = u16::from_le_bytes([b[0], b[1]]));
                    }
                }
            });
        }
    });
}

/// Samples as they go on the camera socket. The unit and the build host are little-endian, so these are the samples' own bytes (no copy).
pub fn le_bytes(data: &[u16]) -> std::borrow::Cow<'_, [u8]> {
    if cfg!(target_endian = "little") {
        // SAFETY: a u16 slice is twice as many initialised bytes, and u8 has no alignment.
        std::borrow::Cow::Borrowed(unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2) })
    } else {
        std::borrow::Cow::Owned(data.iter().flat_map(|w| w.to_le_bytes()).collect())
    }
}

pub fn from_le_bytes(bytes: &[u8]) -> Vec<u16> {
    bytes.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).collect()
}

/// The mean of the pixel values.
pub fn mean(frame: &RawFrame) -> f64 {
    if frame.data.is_empty() {
        return 0.0;
    }
    frame.data.iter().map(|&v| v as f64).sum::<f64>() / frame.data.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_unpacked_in_bands_match_row_by_row_and_skip_the_padding() {
        let (width, height, stride) = (4usize, 7usize, 8usize);
        let src: Vec<u8> = (0..stride * (height - 1) + width * 3 / 2).map(|i| (i * 7 + 1) as u8).collect();
        let want: Vec<u16> = (0..height).flat_map(|y| unpack_compact12(&src[y * stride..], width)).collect();
        assert_eq!(unpack_rows(&src, stride, width, height, true), want);
        let plain: Vec<u16> = (0..height).flat_map(|y| from_le_bytes(&src[y * 8..y * 8 + 2])).collect();
        assert_eq!(unpack_rows(&src, stride, 1, height, false), plain);
    }

    #[test]
    fn samples_go_to_little_endian_bytes_and_back() {
        let data = [0x1234u16, 0xfff0, 1];
        let bytes = le_bytes(&data);
        assert_eq!(*bytes, [0x34, 0x12, 0xf0, 0xff, 1, 0]);
        assert_eq!(from_le_bytes(&bytes), data);
    }

#[test]
    fn the_uncached_copy_copies_every_length_and_alignment_exactly() {
        let src: Vec<u8> = (0..2000u32).map(|i| (i * 31 % 251) as u8).collect();
        for offset in [0usize, 1, 3, 4, 8] {
            for len in [0usize, 1, 7, 127, 128, 129, 255, 256, 1000, 1500] {
                let mut dst = vec![0xAAu8; len + 16];
                copy_uncached(&mut dst[8..8 + len], &src[offset..offset + len]);
                assert_eq!(&dst[8..8 + len], &src[offset..offset + len], "offset {offset}, length {len}");
                assert!(dst[..8].iter().chain(&dst[8 + len..]).all(|&b| b == 0xAA), "wrote outside, offset {offset}, length {len}");
            }
        }
    }

    /// On the unit only (`cargo test --release -- --ignored unpack_time`): what unpacking a frame costs when the source is ordinary memory.
    #[test]
    #[ignore]
    fn unpack_time() {
        let (w, h) = (SENSOR_WIDTH as usize, SENSOR_HEIGHT as usize);
        let stride = w * 3 / 2 + 16;
        let src: Vec<u8> = (0..stride * h).map(|i| (i * 7) as u8).collect();
        unpack_rows(&src, stride, w, h, true);
        let t = std::time::Instant::now();
        for _ in 0..20 {
            unpack_rows(&src, stride, w, h, true);
        }
        println!("unpack {:.1} ms", t.elapsed().as_secs_f64() * 50.0);
    }

    struct Held(Vec<u16>, std::sync::Arc<std::sync::atomic::AtomicBool>);
    impl Words for Held {
        fn words(&self) -> &[u16] {
            &self.0
        }
    }
    impl Drop for Held {
        fn drop(&mut self) {
            self.1.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn frame_data_reads_the_same_owned_or_shared_and_a_shared_one_is_given_back_when_dropped() {
        let given_back = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let shared = FrameData::Shared(Box::new(Held(vec![5, 6, 7], given_back.clone())));
        let owned = FrameData::from(vec![5, 6, 7]);
        assert_eq!(shared, owned);
        assert_eq!((shared[1], shared.len(), shared.iter().sum::<u16>()), (6, 3, 18));
        // a clone is its own copy: dropping the original gives the place back and the clone still reads
        let copy = shared.clone();
        assert!(!given_back.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(shared.into_vec(), [5, 6, 7]);
        assert!(given_back.load(std::sync::atomic::Ordering::SeqCst), "into_vec copies and lets the shared place go");
        assert_eq!(copy, owned);
        assert!(matches!(copy, FrameData::Owned(_)));
    }

        fn tile() -> RawFrame {
        // An RGGB tile: R G / G B, as 1, 2, 3, 4.
        RawFrame { width: 2, height: 2, data: vec![1, 2, 3, 4].into() }
    }

    #[test]
    fn rotating_clockwise_turns_rggb_into_grbg() {
        let r = rotate_cw(&tile());
        assert_eq!((r.width, r.height), (2, 2));
        // G R / B G: the green that was at (0,1) is now top left.
        assert_eq!(*r.data, [3, 1, 4, 2]);
    }

    #[test]
    fn rotating_swaps_width_and_height_and_moves_the_corner() {
        let f = RawFrame { width: 4, height: 2, data: (0..8).collect::<Vec<u16>>().into() };
        let r = rotate_cw(&f);
        assert_eq!((r.width, r.height), (2, 4));
        // Pixel (0, 0) goes to (height - 1 - 0, 0) = (1, 0); pixel (3, 1) goes to (0, 3).
        assert_eq!(r.data[1], 0);
        assert_eq!(r.data[3 * 2], 7);
    }

    #[test]
    fn four_rotations_are_the_identity() {
        let f = RawFrame { width: 4, height: 2, data: (0..8).collect::<Vec<u16>>().into() };
        let r = rotate_cw(&rotate_cw(&rotate_cw(&rotate_cw(&f))));
        assert_eq!(r, f);
    }

    #[test]
    fn compact_12_bit_unpacks_two_pixels_from_three_bytes_shifted_by_4() {
        // 0x12 0x34 0x56: pixel 0 = 0x412, pixel 1 = 0x563.
        assert_eq!(unpack_compact12(&[0x12, 0x34, 0x56], 2), vec![0x4120, 0x5630]);
        // The 12-bit maximum and zero.
        assert_eq!(unpack_compact12(&[0xff, 0xff, 0xff, 0, 0, 0], 4), vec![0xfff0, 0xfff0, 0, 0]);
        // A row longer than the data (the driver pads rows) is only read up to `width` pixels.
        assert_eq!(unpack_compact12(&[0x1e, 0, 0, 0xaa, 0xaa, 0xaa], 2), vec![0x01e0, 0]);
    }

    #[test]
    fn mean_of_values() {
        assert_eq!(mean(&tile()), 2.5);
        assert_eq!(mean(&RawFrame { width: 0, height: 0, data: Vec::<u16>::new().into() }), 0.0);
    }
}
