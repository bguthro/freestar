//! Dark calibration of raw mosaics: subtraction and a median master.

use crate::error::StackError;

/// A raw mosaic: `data[y * width + x]`, physical values.
#[derive(Debug, Clone, PartialEq)]
pub struct Mosaic {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u16>,
}

/// Subtracts `dark` from `frame`, clamping at 0. Sizes must match.
pub fn subtract(frame: &mut Mosaic, dark: &Mosaic) -> Result<(), StackError> {
    if frame.width != dark.width || frame.height != dark.height {
        return Err(StackError::SizeMismatch);
    }
    for (f, d) in frame.data.iter_mut().zip(&dark.data) {
        *f = f.saturating_sub(*d);
    }
    Ok(())
}

/// The per-pixel median of `frames` (the mean of the two middle values for an even count).
pub fn master(frames: &[Mosaic]) -> Result<Mosaic, StackError> {
    let first = frames.first().ok_or(StackError::NoFrames)?;
    if frames.iter().any(|f| f.width != first.width || f.height != first.height) {
        return Err(StackError::SizeMismatch);
    }
    let n = frames.len();
    let mut data = Vec::with_capacity(first.data.len());
    let mut col = vec![0u16; n];
    for i in 0..first.data.len() {
        for (c, f) in col.iter_mut().zip(frames) {
            *c = f.data[i];
        }
        col.sort_unstable();
        data.push(if n % 2 == 1 { col[n / 2] } else { ((col[n / 2 - 1] as u32 + col[n / 2] as u32) / 2) as u16 });
    }
    Ok(Mosaic { width: first.width, height: first.height, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(w: usize, h: usize, v: &[u16]) -> Mosaic {
        Mosaic { width: w, height: h, data: v.to_vec() }
    }

    #[test]
    fn subtracting_an_equal_dark_gives_zero_and_never_wraps() {
        let mut f = m(2, 2, &[10, 20, 30, 40]);
        subtract(&mut f, &m(2, 2, &[10, 20, 30, 40])).unwrap();
        assert_eq!(f.data, vec![0; 4]);
        let mut g = m(2, 2, &[5, 5, 5, 5]);
        subtract(&mut g, &m(2, 2, &[9, 0, 5, 6])).unwrap();
        assert_eq!(g.data, vec![0, 5, 0, 0], "clamped at zero");
    }

    #[test]
    fn a_dark_of_another_size_is_refused_and_the_frame_untouched() {
        let mut f = m(2, 2, &[1, 2, 3, 4]);
        assert_eq!(subtract(&mut f, &m(1, 4, &[1, 1, 1, 1])), Err(StackError::SizeMismatch));
        assert_eq!(f.data, vec![1, 2, 3, 4]);
    }

    #[test]
    fn the_median_master_ignores_one_outlier_frame() {
        let frames = [m(2, 1, &[100, 200]), m(2, 1, &[102, 65000]), m(2, 1, &[101, 201])];
        assert_eq!(master(&frames).unwrap().data, vec![101, 201]);
    }

    #[test]
    fn an_even_count_averages_the_middle_pair_and_no_frames_is_an_error() {
        assert_eq!(master(&[m(1, 1, &[10]), m(1, 1, &[21])]).unwrap().data, vec![15]);
        assert_eq!(master(&[]), Err(StackError::NoFrames));
        assert_eq!(master(&[m(1, 1, &[1]), m(2, 1, &[1, 1])]), Err(StackError::SizeMismatch));
    }
}
