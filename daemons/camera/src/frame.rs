//! A raw sensor frame and its rotation to stock's orientation.

/// The sensor's width and height in pixels (SRGGB12, 1920 by 1080).
pub const SENSOR_WIDTH: u32 = 1920;
pub const SENSOR_HEIGHT: u32 = 1080;

/// One frame as the sensor delivers it: `width * height` values, row by row, 12-bit data shifted left by 4 in 16 bits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u16>,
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
    RawFrame { width: frame.height, height: frame.width, data }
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

    fn tile() -> RawFrame {
        // An RGGB tile: R G / G B, as 1, 2, 3, 4.
        RawFrame { width: 2, height: 2, data: vec![1, 2, 3, 4] }
    }

    #[test]
    fn rotating_clockwise_turns_rggb_into_grbg() {
        let r = rotate_cw(&tile());
        assert_eq!((r.width, r.height), (2, 2));
        // G R / B G: the green that was at (0,1) is now top left.
        assert_eq!(r.data, vec![3, 1, 4, 2]);
    }

    #[test]
    fn rotating_swaps_width_and_height_and_moves_the_corner() {
        let f = RawFrame { width: 4, height: 2, data: (0..8).collect() };
        let r = rotate_cw(&f);
        assert_eq!((r.width, r.height), (2, 4));
        // Pixel (0, 0) goes to (height - 1 - 0, 0) = (1, 0); pixel (3, 1) goes to (0, 3).
        assert_eq!(r.data[1], 0);
        assert_eq!(r.data[3 * 2], 7);
    }

    #[test]
    fn four_rotations_are_the_identity() {
        let f = RawFrame { width: 4, height: 2, data: (0..8).collect() };
        let r = rotate_cw(&rotate_cw(&rotate_cw(&rotate_cw(&f))));
        assert_eq!(r, f);
    }

    #[test]
    fn mean_of_values() {
        assert_eq!(mean(&tile()), 2.5);
        assert_eq!(mean(&RawFrame { width: 0, height: 0, data: vec![] }), 0.0);
    }
}
