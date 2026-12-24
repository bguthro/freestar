//! Calibration of raw mosaics: dark subtraction, a median master, and division by a flat.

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

/// What each pixel of a frame is divided by to take out vignetting and dust: 1.0 where the flat is at its color site's median.
#[derive(Debug, Clone, PartialEq)]
pub struct Flat {
    pub width: usize,
    pub height: usize,
    pub gain: Vec<f32>,
}

/// A pixel whose gain is under this (a dead pixel, a hard shadow) is left as it is: dividing would multiply it fivefold or more.
const MIN_GAIN: f32 = 0.2;

/// The gain map of a master flat: the bias (if any) is subtracted, then each of the four Bayer sites is divided by its own median, so
/// the map carries the flat's shape and not its color. A bias of another size is refused; a site with no light is `FlatTooDark`.
pub fn flat_gain(flat: &Mosaic, bias: Option<&Mosaic>) -> Result<Flat, StackError> {
    let mut lit = flat.clone();
    if let Some(b) = bias {
        subtract(&mut lit, b)?;
    }
    let (w, h) = (lit.width, lit.height);
    let mut gain = vec![0f32; w * h];
    for (sx, sy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let at = |x: usize, y: usize| y * w + x;
        let mut site: Vec<u16> = (sy..h).step_by(2).flat_map(|y| (sx..w).step_by(2).map(move |x| (x, y))).map(|(x, y)| lit.data[at(x, y)]).collect();
        if site.is_empty() {
            continue;
        }
        let mid = site.len() / 2;
        let median = *site.select_nth_unstable(mid).1;
        if median == 0 {
            return Err(StackError::FlatTooDark);
        }
        for y in (sy..h).step_by(2) {
            for x in (sx..w).step_by(2) {
                gain[at(x, y)] = lit.data[at(x, y)] as f32 / median as f32;
            }
        }
    }
    Ok(Flat { width: w, height: h, gain })
}

/// Divides `frame` by the flat's gain, rounded and clamped to 16 bits. Sizes must match.
pub fn divide(frame: &mut Mosaic, flat: &Flat) -> Result<(), StackError> {
    if frame.width != flat.width || frame.height != flat.height {
        return Err(StackError::SizeMismatch);
    }
    for (f, g) in frame.data.iter_mut().zip(&flat.gain) {
        if *g >= MIN_GAIN {
            *f = (*f as f32 / g).round().min(65535.0) as u16;
        }
    }
    Ok(())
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

    /// A 4 x 4 flat whose left half passes half the light, with the green sites twice as bright as red and blue (a tinted panel).
    fn tinted_half_shadow() -> Mosaic {
        let mut v = Vec::new();
        for y in 0..4 {
            for x in 0..4 {
                let green = (x + y) % 2 == 0;
                let level: u16 = if green { 20000 } else { 10000 };
                v.push(if x < 2 { level / 2 } else { level } + 500);
            }
        }
        m(4, 4, &v)
    }

    #[test]
    fn the_gain_map_is_per_color_site_so_a_tinted_flat_keeps_the_colors() {
        let bias = m(4, 4, &[500; 16]);
        let g = flat_gain(&tinted_half_shadow(), Some(&bias)).unwrap();
        // each site's median is its lit value (the upper of the two middle ones), whatever the color
        for (i, v) in g.gain.iter().enumerate() {
            let want = if i % 4 < 2 { 0.5 } else { 1.0 };
            assert!((v - want).abs() < 1e-3, "pixel {i}: {v} against {want}");
        }
    }

    #[test]
    fn dividing_by_the_flat_takes_the_shadow_out_of_a_frame() {
        let bias = m(4, 4, &[500; 16]);
        let g = flat_gain(&tinted_half_shadow(), Some(&bias)).unwrap();
        // an even sky of 3000 seen through the same shadow
        let mut f = m(4, 4, &(0..16).map(|i| if i % 4 < 2 { 1500 } else { 3000 }).collect::<Vec<u16>>());
        divide(&mut f, &g).unwrap();
        assert!(f.data.iter().all(|&v| v == f.data[0]), "{:?}", f.data);
        assert_eq!(f.data[0], 3000, "the lit half sets the level");
    }

    #[test]
    fn without_a_bias_the_pedestal_stays_in_the_map_and_a_bias_of_another_size_is_refused() {
        let with = flat_gain(&tinted_half_shadow(), Some(&m(4, 4, &[500; 16]))).unwrap();
        let without = flat_gain(&tinted_half_shadow(), None).unwrap();
        assert!(without.gain[0] > with.gain[0], "the shadow reads shallower with the pedestal left in");
        assert_eq!(flat_gain(&tinted_half_shadow(), Some(&m(2, 2, &[500; 4]))).err(), Some(StackError::SizeMismatch));
    }

    #[test]
    fn a_flat_with_no_light_is_refused_and_a_dead_pixel_is_left_alone() {
        assert_eq!(flat_gain(&m(2, 2, &[0; 4]), None).err(), Some(StackError::FlatTooDark));
        // one dead pixel in an even flat: its gain is far under the floor, so the frame's pixel is not multiplied up
        let mut flat = vec![20000u16; 16];
        flat[5] = 100;
        let g = flat_gain(&m(4, 4, &flat), None).unwrap();
        let mut f = m(4, 4, &[1000; 16]);
        divide(&mut f, &g).unwrap();
        assert_eq!(f.data, vec![1000; 16]);
        assert_eq!(divide(&mut m(2, 2, &[1; 4]), &g), Err(StackError::SizeMismatch));
    }

    #[test]
    fn a_bright_pixel_divided_by_a_low_gain_stops_at_full_scale() {
        let mut flat = vec![20000u16; 16];
        flat[0] = 8000; // gain 0.4
        let g = flat_gain(&m(4, 4, &flat), None).unwrap();
        let mut f = m(4, 4, &[60000; 16]);
        divide(&mut f, &g).unwrap();
        assert_eq!(f.data[0], 65535);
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
