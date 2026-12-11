// SPDX-License-Identifier: GPL-3.0-or-later
//! The luminance plane: each 2 × 2 Bayer cell summed into one pixel, so the pattern order does not matter.

use crate::fits::Frame;
use ndarray::Array2;

/// Bins a Bayer frame to `(height / 2, width / 2)`, each value the sum of one 2 × 2 cell. An odd last row or column
/// is dropped.
pub fn bin_bayer(frame: &Frame) -> Array2<f32> {
    let (h, w) = (frame.height / 2, frame.width / 2);
    let px = |x: usize, y: usize| f32::from(frame.pixels[y * frame.width + x]);
    // Four u16 values sum below 2^24, so the f32 sum is exact.
    Array2::from_shape_fn((h, w), |(y, x)| {
        let (x0, y0) = (2 * x, 2 * y);
        px(x0, y0) + px(x0 + 1, y0) + px(x0, y0 + 1) + px(x0 + 1, y0 + 1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fits::Header;

    fn frame(width: usize, height: usize, pixels: Vec<u16>) -> Frame {
        Frame { width, height, pixels, header: Header::default() }
    }

    #[test]
    fn bin_sums_cells() {
        let plane = bin_bayer(&frame(4, 4, (1..=16).collect()));
        let expected =
            ndarray::arr2(&[[1. + 2. + 5. + 6., 3. + 4. + 7. + 8.], [9. + 10. + 13. + 14., 11. + 12. + 15. + 16.]]);
        assert_eq!(plane, expected);
    }

    #[test]
    fn bin_drops_odd_edge() {
        let plane = bin_bayer(&frame(5, 3, vec![1; 15]));
        assert_eq!(plane.dim(), (1, 2));
        assert!(plane.iter().all(|&v| v == 4.0));
    }
}
