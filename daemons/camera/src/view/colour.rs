//! Raw Bayer frame to the stream's picture: portrait 4:2:0 in one pass, full range.

use crate::frame::RawFrame;

/// One developed picture and what exposure and white balance read from it.
#[derive(Default)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// The Y, U and V planes back to back.
    pub i420: Vec<u8>,
    pub mean_luma: u8,
    /// Mean linear red, green and blue above their levels, before white balance.
    pub channels: [f32; 3],
}

/// The display curve: linear light (1024 steps) to 8 bits, sRGB.
fn curve() -> &'static [u8; 1024] {
    static CURVE: std::sync::OnceLock<[u8; 1024]> = std::sync::OnceLock::new();
    CURVE.get_or_init(|| {
        std::array::from_fn(|i| {
            let x = i as f32 / 1023.0;
            let y = if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
            (y * 255.0).round() as u8
        })
    })
}

/// The colour saturation, fitted on the unit to stock's picture of the same scene.
const SATURATION: f32 = 1.4;

/// How much brightness is spread about the picture's mean, fitted by eye on the unit to stock's more contrasty picture (stock's
/// luma spread is about 1.2 times ours on the same scene).
const CONTRAST: f32 = 1.2;

/// Spreads the brightness of `luma` about `mean` by `CONTRAST`; the mean stays where it is, so exposure does not notice.
fn stretch(luma: &mut [u8], mean: u8) {
    let table: [u8; 256] = std::array::from_fn(|y| (f32::from(mean) + (y as f32 - f32::from(mean)) * CONTRAST).round().clamp(0.0, 255.0) as u8);
    luma.iter_mut().for_each(|y| *y = table[usize::from(*y)]);
}

/// The level to subtract from each colour: the black pedestal plus the veil of scattered light, taken as most of what the
/// darkest half percent of that colour holds. Never more than 0.6 of the colour's mean, so a plain surface stays a picture.
pub fn haze(frame: &RawFrame, black: u16) -> [u16; 3] {
    let (width, height) = (frame.width as usize, frame.height as usize);
    // one mosaic cell in every 8x8 of them
    let mut seen: [Vec<u16>; 3] = Default::default();
    for y in (0..height - 1).step_by(16) {
        for x in (0..width - 1).step_by(16) {
            let at = y * width + x;
            seen[0].push(frame.data[at]);
            seen[1].push(frame.data[at + 1]);
            seen[1].push(frame.data[at + width]);
            seen[2].push(frame.data[at + width + 1]);
        }
    }
    seen.map(|mut values| {
        values.sort_unstable();
        let above = |v: u16| u32::from(v.saturating_sub(black));
        let dark = above(values[values.len() / 200]);
        let mean = values.iter().map(|&v| u64::from(above(v))).sum::<u64>() / values.len() as u64;
        black + (dark * 88 / 100).min(mean as u32 * 60 / 100) as u16
    })
}

/// The side of the square tiles the turn is done in.
const TILE: usize = 16;

/// Turns the sensor's frame (landscape, RGGB) 90 degrees clockwise and develops it: output (x, y) is the sensor's
/// (y, height - 1 - x), scaled to `size` (the whole frame, picked without filtering). Luma has full resolution (every 2x2 window of the mosaic holds one red, two greens and a blue);
/// colour has one sample per 2x2 block. The work is spread over the cores.
pub fn develop(frame: &RawFrame, levels: [u16; 3], white_balance: (f32, f32), size: (u32, u32), out: &mut Picture) {
    develop_window(frame, levels, white_balance, (frame.height, frame.width), size, out);
}

/// `develop`, showing only the centre `window` of the turned frame.
pub fn develop_window(frame: &RawFrame, levels: [u16; 3], white_balance: (f32, f32), window: (u32, u32), size: (u32, u32), out: &mut Picture) {
    let (sw, sh) = (frame.width as usize, frame.height as usize);
    let (width, height) = (size.0 as usize, size.1 as usize);
    // the sensor row behind each picture column, and the sensor column behind each picture row
    let (across, down) = ((window.0 as usize).min(sh), (window.1 as usize).min(sw));
    let (left, top) = ((sh - across) / 2, (sw - down) / 2);
    let row_of: Vec<usize> = (0..width).map(|col| (sh - 1 - left - col * across / width).min(sh - 2)).collect();
    let col_of: Vec<usize> = (0..height).map(|row| (top + row * down / height).min(sw - 2)).collect();
    let (row_of, col_of) = (&row_of, &col_of);
    out.width = width as u32;
    out.height = height as u32;
    out.i420.resize(width * height * 3 / 2, 0);
    let raw = &frame.data[..sw * sh];
    let levels = levels.map(u32::from);
    // linear values above the levels, scaled so that white is 1023 (the curve's end) in 16.16 fixed point; with the gains held
    // to 3 a window's sum stays well inside 32 bits
    let scale = 1023.0 * 65536.0 / (65_520 - levels[1]) as f32;
    let (wr, wb) = (white_balance.0.min(3.0), white_balance.1.min(3.0));
    let gain = [(wr * scale) as u32, scale as u32, (wb * scale) as u32];
    // luma weights of a window's four pixels, for each parity of its top left corner (bit 0: x, bit 1: y)
    let (r, g, b) = ((0.299 * wr * scale) as u32, (0.2935 * scale) as u32, (0.114 * wb * scale) as u32);
    let weights = [[r, g, g, b], [g, r, b, g], [g, b, r, g], [b, g, g, r]];
    let [lr, lg, lb] = levels;
    let floors = [[lr, lg, lg, lb], [lg, lr, lb, lg], [lg, lb, lr, lg], [lb, lg, lg, lr]];
    // full-range BT.601 chroma, in 1/256, with the saturation in it
    let chroma_of = [[-43.0, -85.0, 128.0], [128.0, -107.0, -21.0]].map(|row: [f32; 3]| row.map(|c| (c * SATURATION).round() as i32));
    let curve = curve();
    let (luma, chroma) = out.i420.split_at_mut(width * height);
    let (u_plane, v_plane) = chroma.split_at_mut(width * height / 4);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let band = (height / 2).div_ceil(cores).max(1) * 2;
    let sums = std::thread::scope(|scope| {
        let bands = luma.chunks_mut(band * width).zip(u_plane.chunks_mut(band * width / 4)).zip(v_plane.chunks_mut(band * width / 4));
        let handles: Vec<_> = bands
            .enumerate()
            .map(|(n, ((luma, u), v))| {
                scope.spawn(move || {
                    // A picture row is a sensor column. The work goes in square tiles so that the sensor's rows are read
                    // in order and both sides stay in the cache.
                    let rows = luma.len() / width;
                    for first_row in (0..rows).step_by(TILE) {
                        for first_col in (0..width).step_by(TILE) {
                            for col in first_col..(first_col + TILE).min(width) {
                                let y = row_of[col];
                                let line = &raw[y * sw..(y + 2) * sw];
                                let (top, bottom) = line.split_at(sw);
                                for i in first_row..(first_row + TILE).min(rows) {
                                    let x = col_of[n * band + i];
                                    let phase = (x & 1) | ((y & 1) << 1);
                                    let (w, floor) = (&weights[phase], &floors[phase]);
                                    let v = [top[x], top[x + 1], bottom[x], bottom[x + 1]];
                                    let sum: u32 = (0..4).map(|k| u32::from(v[k]).saturating_sub(floor[k]) * w[k]).sum();
                                    luma[i * width + col] = curve[((sum >> 16) as usize).min(1023)];
                                }
                            }
                        }
                    }
                    let mut sums = [0u64; 3];
                    for (i, (u, v)) in u.chunks_mut(width / 2).zip(v.chunks_mut(width / 2)).enumerate() {
                        // colour comes from a whole, aligned cell of the mosaic
                        let x = col_of[n * band + 2 * i] & !1;
                        for (col, (u, v)) in u.iter_mut().zip(v).enumerate() {
                            let at = (row_of[2 * col] & !1) * sw + x;
                            let above = |p: u16, k: usize| u32::from(p).saturating_sub(levels[k]);
                            let red = above(raw[at], 0);
                            let green = (above(raw[at + 1], 1) + above(raw[at + sw], 1)) / 2;
                            let blue = above(raw[at + sw + 1], 2);
                            let linear = [red, green, blue];
                            sums.iter_mut().zip(linear).for_each(|(s, c)| *s += u64::from(c));
                            let [r, g, b] = std::array::from_fn(|k| i32::from(curve[((linear[k] * gain[k]) >> 16).min(1023) as usize]));
                            let [cu, cv] = chroma_of.map(|c| (((c[0] * r + c[1] * g + c[2] * b + 128) >> 8) + 128).clamp(0, 255) as u8);
                            (*u, *v) = (cu, cv);
                        }
                    }
                    sums
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).fold([0u64; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]])
    });
    let blocks = (width * height / 4).max(1) as f32;
    out.channels = sums.map(|s| s as f32 / blocks);
    // every 7th pixel is plenty for the exposure
    let (mut total, mut count) = (0u64, 0u64);
    out.i420[..width * height].iter().step_by(7).for_each(|&p| (total, count) = (total + u64::from(p), count + 1));
    out.mean_luma = (total / count.max(1)) as u8;
    stretch(&mut out.i420[..width * height], out.mean_luma);
}

/// The next white balance (red and blue gains) from the last one and a picture's channel means: grey-world, a tenth of
/// the way each picture, within 1 and 3 so that a scene of one colour cannot run away with it.
pub fn balance(last: (f32, f32), channels: [f32; 3]) -> (f32, f32) {
    let [r, g, b] = channels;
    if r < 1.0 || g < 1.0 || b < 1.0 {
        return last;
    }
    let step = |old: f32, want: f32| old + (want.clamp(1.0, 3.0) - old) * 0.1;
    (step(last.0, g / r), step(last.1, g / b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: u16 = 480;

    /// A sensor frame (landscape, RGGB) with `f(x, y)` above black.
    fn raw(width: u32, height: u32, f: impl Fn(u32, u32) -> u16) -> RawFrame {
        let data = (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| BLACK + f(x, y)).collect();
        RawFrame { width, height, data }
    }

    fn planes(p: &Picture) -> (&[u8], &[u8], &[u8]) {
        let n = (p.width * p.height) as usize;
        (&p.i420[..n], &p.i420[n..n + n / 4], &p.i420[n + n / 4..])
    }

    /// Develops at the frame's own size, turned.
    fn full(frame: &RawFrame, black: u16, wb: (f32, f32), out: &mut Picture) {
        develop(frame, [black; 3], wb, (frame.height, frame.width), out);
    }

    #[test]
    fn the_haze_level_is_the_darkest_of_each_colour_and_never_most_of_the_picture() {
        // red, green and blue over black: a floor of 6000, 8000 and 4000 under a scene twice as bright
        let hazy = raw(640, 480, |x, y| {
            let floor = match (x % 2, y % 2) { (0, 0) => 6_000, (1, 1) => 4_000, _ => 8_000 };
            if (x / 64 + y / 64).is_multiple_of(2) { floor } else { floor * 3 }
        });
        let [r, g, b] = haze(&hazy, BLACK);
        for (got, floor) in [(r, 6_000u16), (g, 8_000), (b, 4_000)] {
            assert_eq!(got, BLACK + floor / 100 * 88);
        }
        // a plain wall has no darker part: most of it stays
        assert_eq!(haze(&raw(64, 64, |_, _| 20_000), BLACK), [BLACK + 12_000; 3]);
        assert_eq!(haze(&raw(64, 64, |_, _| 0), BLACK), [BLACK; 3]);
    }

    #[test]
    fn a_window_shows_the_centre_only() {
        let mut p = Picture::default();
        // bright in the middle cell of a 16x16 sensor, and in a corner that the window leaves out
        let frame = raw(16, 16, |x, y| if ((8..10).contains(&x) && (8..10).contains(&y)) || (x < 2 && y < 2) { 60_000 } else { 0 });
        develop_window(&frame, [BLACK; 3], (1.0, 1.0), (8, 8), (8, 8), &mut p);
        let y = planes(&p).0;
        assert!(y[4 * 8 + 3] > 100 || y[4 * 8 + 4] > 100 || y[3 * 8 + 3] > 100, "{y:?}");
        assert!(y[7] == 0 && y.iter().filter(|&&v| v > 100).count() <= 9, "{y:?}");
    }

    #[test]
    fn a_flat_coloured_frame_develops_flat_at_every_size_the_stream_uses() {
        // the sensor's size: red, green and blue differ, the scene does not
        let frame = raw(1920, 1080, |x, y| match (x % 2, y % 2) { (0, 0) => 20_000, (1, 1) => 14_000, _ => 30_000 });
        for (window, size) in [((1080, 1920), (720, 1280)), ((1080, 1920), (1080, 1920)), ((536, 960), (536, 960)), ((264, 480), (264, 480))] {
            let mut p = Picture::default();
            develop_window(&frame, [BLACK; 3], (1.5, 1.8), window, size, &mut p);
            let (y, u, v) = planes(&p);
            for (name, plane, width) in [("luma", y, size.0), ("u", u, size.0 / 2), ("v", v, size.0 / 2)] {
                let odd = plane.iter().position(|&a| a.abs_diff(plane[0]) > 2);
                assert_eq!(odd.map(|i| (i % width as usize, i / width as usize, plane[i], plane[0])), None, "{name} at {size:?}");
            }
        }
    }

    #[test]
    fn each_colour_has_its_own_floor() {
        let mut p = Picture::default();
        let frame = raw(16, 8, |x, y| match (x % 2, y % 2) { (0, 0) => 3_000, (1, 1) => 9_000, _ => 6_000 });
        develop(&frame, [BLACK + 3_000, BLACK + 6_000, BLACK + 9_000], (1.0, 1.0), (8, 16), &mut p);
        let (y, u, v) = planes(&p);
        assert!(y.iter().all(|&a| a == 0) && u.iter().chain(v).all(|&c| c == 128), "{} {} {}", y[0], u[0], v[0]);
    }

    #[test]
    fn a_smaller_picture_shows_the_whole_frame() {
        let mut p = Picture::default();
        // the sensor's last corner cell is bright: it must still be there, bottom left, at two thirds of the size
        develop(&raw(48, 48, |x, y| if x >= 42 && y >= 42 { 60_000 } else { 0 }), [BLACK; 3], (1.0, 1.0), (32, 32), &mut p);
        assert_eq!((p.width, p.height, p.i420.len()), (32, 32, 32 * 32 * 3 / 2));
        let y = planes(&p).0;
        assert!(y[31 * 32] > 100 && y[0] == 0 && y[31 * 32 + 31] == 0, "{:?}", &y[31 * 32..]);
        assert!(planes(&p).1.iter().all(|&u| u.abs_diff(128) < 60));
    }

    #[test]
    fn the_picture_is_portrait_turned_clockwise() {
        let mut p = Picture::default();
        full(&raw(16, 8, |x, y| if x < 4 && y < 4 { 40_000 } else { 0 }), BLACK, (1.0, 1.0), &mut p);
        assert_eq!((p.width, p.height, p.i420.len()), (8, 16, 8 * 16 * 3 / 2));
        let y = planes(&p).0;
        // the sensor's top left corner is the picture's top right
        assert!(y[7] > 150 && y[0] == 0 && y[15 * 8 + 7] == 0, "{:?}", &y[..16]);
    }

    #[test]
    fn every_part_of_a_large_frame_lands_in_its_turned_place() {
        let mut p = Picture::default();
        for (sx, sy) in [(0, 0), (30, 14), (32, 16), (66, 62), (130, 94), (158, 126)] {
            // one bright 2x2 cell of the mosaic
            full(&raw(160, 128, |x, y| if x / 2 == sx / 2 && y / 2 == sy / 2 { 60_000 } else { 0 }), BLACK, (1.0, 1.0), &mut p);
            let y = planes(&p).0;
            let (col, row) = (128 - 1 - sy as usize, sx as usize);
            assert!(y[row * 128 + col] > 100, "cell at {sx},{sy}");
            let lit = y.iter().filter(|&&v| v > 100).count();
            assert!((1..=12).contains(&lit), "only its neighbourhood: {lit} at {sx},{sy}");
        }
    }

    #[test]
    fn a_flat_grey_mosaic_is_flat_grey() {
        let mut p = Picture::default();
        full(&raw(16, 8, |_, _| 20_000), BLACK, (1.0, 1.0), &mut p);
        let (y, u, v) = planes(&p);
        assert!(y.iter().all(|&a| a == y[0]) && y[0] > 100 && y[0] < 200, "gamma lifts the middle: {}", y[0]);
        assert!(u.iter().chain(v).all(|&c| c.abs_diff(128) <= 1), "no colour: {} {}", u[0], v[0]);
        assert_eq!(p.mean_luma, y[0]);
        assert!(p.channels.iter().all(|&c| (c - 20_000.0).abs() < 1.0), "{:?}", p.channels);
    }

    #[test]
    fn contrast_spreads_the_brightness_about_the_mean_and_leaves_the_mean_alone() {
        let mut luma = [60u8, 100, 100, 140];
        stretch(&mut luma, 100);
        assert_eq!(luma, [52, 100, 100, 148]);
        let mut near_black = [0u8, 10, 200];
        stretch(&mut near_black, 100);
        assert_eq!(near_black, [0, 0, 220]);
    }

    #[test]
    fn black_is_zero_and_white_is_full() {
        let mut p = Picture::default();
        full(&raw(16, 8, |_, _| 0), BLACK, (2.0, 2.0), &mut p);
        assert!(planes(&p).0.iter().all(|&a| a == 0));
        full(&raw(16, 8, |_, _| 65_520 - BLACK), BLACK, (1.0, 1.0), &mut p);
        assert!(planes(&p).0.iter().all(|&a| a == 255), "{}", p.i420[0]);
    }

    #[test]
    fn a_red_only_mosaic_is_red() {
        let mut p = Picture::default();
        full(&raw(16, 8, |x, y| if x % 2 == 0 && y % 2 == 0 { 40_000 } else { 0 }), BLACK, (1.0, 1.0), &mut p);
        let (_, u, v) = planes(&p);
        assert!(v.iter().all(|&c| c > 170) && u.iter().all(|&c| c < 128), "{} {}", u[0], v[0]);
    }

    #[test]
    fn white_balance_follows_the_grey_world_slowly_and_within_limits() {
        let mut wb = (1.0, 1.0);
        for _ in 0..100 {
            wb = balance(wb, [1000.0, 2000.0, 1250.0]);
        }
        assert!((wb.0 - 2.0).abs() < 0.01 && (wb.1 - 1.6).abs() < 0.01, "{wb:?}");
        assert!(balance((1.0, 1.0), [1000.0, 2000.0, 1250.0]).0 < 1.3, "one picture moves it a little");
        for _ in 0..100 {
            wb = balance(wb, [1.0, 50_000.0, 50_000.0]);
        }
        assert!(wb.0 <= 3.0 && wb.1 >= 1.0, "{wb:?}");
        assert_eq!(balance((2.0, 1.5), [0.0, 0.0, 0.0]), (2.0, 1.5), "a black picture says nothing");
    }
}
