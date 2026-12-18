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
    /// Working planes of `develop_unscaled`, kept between pictures so that they are not allocated again.
    pub(crate) scratch: Vec<u8>,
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
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        for part in luma.chunks_mut(luma.len().div_ceil(cores).max(1)) {
            scope.spawn(move || stretch_part(part, mean));
        }
    });
}

fn stretch_part(luma: &mut [u8], mean: u8) {
    let table = stretch_table(mean);
    luma.iter_mut().for_each(|y| *y = table[usize::from(*y)]);
}

/// What `stretch` turns each brightness into.
fn stretch_table(mean: u8) -> [u8; 256] {
    std::array::from_fn(|y| (f32::from(mean) + (y as f32 - f32::from(mean)) * CONTRAST).round().clamp(0.0, 255.0) as u8)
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

/// One picture pixel's luma from the four taps of its window: levels taken off, weighted, through the curve.
#[inline(always)]
fn luma_of(v: [u16; 4], w: &[u32; 4], floor: &[u32; 4], curve: &[u8; 1024]) -> u8 {
    let sum = u32::from(v[0]).saturating_sub(floor[0]) * w[0]
        + u32::from(v[1]).saturating_sub(floor[1]) * w[1]
        + u32::from(v[2]).saturating_sub(floor[2]) * w[2]
        + u32::from(v[3]).saturating_sub(floor[3]) * w[3];
    curve[((sum >> 16) as usize).min(1023)]
}

/// The side of the square tiles the turn is done in.
const TILE: usize = 16;
/// The same for the colour planes, which have half the width.
const CHROMA_TILE: usize = 8;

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
    // A picture at the sensor's own scale (every size but the 720 x 1280 fallback) is developed in the sensor's order and turned after.
    if across == width && down == height && left % 2 == 0 && top % 2 == 0 && sw % 2 == 0 && sh % 2 == 0 && width % 2 == 0 && height % 2 == 0 {
        let tables = Tables { levels, weights: &weights, floors: &floors, gain, chroma_of, curve };
        develop_unscaled(raw, (sw, sh), &tables, (left, top), (row_of, col_of), out);
        return;
    }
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
                                    let v = [top[x], top[x + 1], bottom[x], bottom[x + 1]];
                                    luma[i * width + col] = luma_of(v, &weights[phase], &floors[phase], curve);
                                }
                            }
                        }
                    }
                    let mut sums = [0u64; 3];
                    // the same tiles as the luma: a tile's cells are read along a sensor row and written down a picture column
                    let (half, chroma_rows) = (width / 2, u.len() / (width / 2));
                    for first_row in (0..chroma_rows).step_by(CHROMA_TILE) {
                        for first_col in (0..half).step_by(CHROMA_TILE) {
                            for col in first_col..(first_col + CHROMA_TILE).min(half) {
                                let line = (row_of[2 * col] & !1) * sw;
                                for i in first_row..(first_row + CHROMA_TILE).min(chroma_rows) {
                                    // colour comes from a whole, aligned cell of the mosaic
                                    let at = line + (col_of[n * band + 2 * i] & !1);
                                    let above = |p: u16, k: usize| u32::from(p).saturating_sub(levels[k]);
                                    let red = above(raw[at], 0);
                                    let green = (above(raw[at + 1], 1) + above(raw[at + sw], 1)) / 2;
                                    let blue = above(raw[at + sw + 1], 2);
                                    let linear = [red, green, blue];
                                    sums.iter_mut().zip(linear).for_each(|(s, c)| *s += u64::from(c));
                                    let [r, g, b] = std::array::from_fn(|k| i32::from(curve[((linear[k] * gain[k]) >> 16).min(1023) as usize]));
                                    let [cu, cv] = chroma_of.map(|c| (((c[0] * r + c[1] * g + c[2] * b + 128) >> 8) + 128).clamp(0, 255) as u8);
                                    (u[i * half + col], v[i * half + col]) = (cu, cv);
                                }
                            }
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

/// The colour stage's inner loops, in C (`colour_neon.c`): NEON eight pixels at a time, with plain C for the last few.
mod kernel {
    extern "C" {
        fn fs_luma_row(a: *const u16, b: *const u16, columns: usize, w: *const u32, f: *const u32, curve: *const u8, out: *mut u8) -> u32;
        #[allow(clippy::too_many_arguments)]
        fn fs_chroma_row(a: *const u16, b: *const u16, cells: usize, level: *const u32, gain: *const u32, chroma: *const i32, curve: *const u8, u: *mut u8, v: *mut u8, sums: *mut u64);
        #[allow(clippy::too_many_arguments)]
        fn fs_turn(src: *const u8, src_stride: usize, row_of: *const u32, cols: usize, rows: usize, dst: *mut u8, dst_stride: usize, stretch: i32, mean: u8);
    }

    /// Luma of `columns` pictures pixels from sensor rows `a` and `b` (output j reads columns j and j + 1 of both); `w` and `f` are
    /// the weight and floor of a's even and odd columns, then b's. Returns the sum of what it wrote.
    pub fn luma_row(a: &[u16], b: &[u16], w: &[u32; 4], f: &[u32; 4], curve: &[u8; 1024], out: &mut [u8]) -> u32 {
        let columns = out.len();
        assert!(a.len() > columns && b.len() > columns && w.iter().chain(f).all(|&x| x < 65536));
        // SAFETY: the rows hold columns + 1 values and out holds columns; the tables are read within their sizes.
        unsafe { fs_luma_row(a.as_ptr(), b.as_ptr(), columns, w.as_ptr(), f.as_ptr(), curve.as_ptr(), out.as_mut_ptr()) }
    }

    /// The colour of `u.len()` cells of the mosaic, from rows `a` (red, green) and `b` (green, blue); the three colours' linear values
    /// are added to `sums`.
    #[allow(clippy::too_many_arguments)]
    pub fn chroma_row(a: &[u16], b: &[u16], level: &[u32; 3], gain: &[u32; 3], chroma: &[[i32; 3]; 2], curve: &[u8; 1024], u: &mut [u8], v: &mut [u8], sums: &mut [u64; 3]) {
        let cells = u.len();
        assert!(v.len() == cells && a.len() >= 2 * cells && b.len() >= 2 * cells && level.iter().chain(gain).all(|&x| x < 65536));
        // SAFETY: the rows hold 2 cells values each, u and v hold cells, and chroma is six integers.
        unsafe { fs_chroma_row(a.as_ptr(), b.as_ptr(), cells, level.as_ptr(), gain.as_ptr(), chroma.as_ptr().cast(), curve.as_ptr(), u.as_mut_ptr(), v.as_mut_ptr(), sums.as_mut_ptr()) }
    }

    /// Turns a plane: `dst[i * dst_stride + c] = src[row_of[c] * src_stride + i]` for `rows` rows and `row_of.len()` columns, with
    /// the contrast stretch about the mean on the way when one is given.
    pub fn turn(src: &[u8], src_stride: usize, row_of: &[u32], rows: usize, dst: &mut [u8], dst_stride: usize, stretch_about: Option<u8>) {
        let cols = row_of.len();
        assert!(cols <= dst_stride && dst.len() >= rows * dst_stride && rows <= src_stride);
        assert!(row_of.iter().all(|&r| r as usize * src_stride + rows <= src.len()));
        // SAFETY: every read is inside src and every write inside dst, as checked above.
        unsafe { fs_turn(src.as_ptr(), src_stride, row_of.as_ptr(), cols, rows, dst.as_mut_ptr(), dst_stride, i32::from(stretch_about.is_some()), stretch_about.unwrap_or(0)) }
    }
}

/// How much work a thread takes from the queue at a time: rows of the sensor, rows of colour cells, rows of the picture (even). Small
/// enough that eight or more chunks wait for the last core to finish, large enough that the setup of each is nothing.
const LUMA_CHUNK: usize = 32;
const CELL_CHUNK: usize = 16;
const TURN_ROWS: usize = 64;

/// What `develop_unscaled` needs besides the frame.
struct Tables<'a> {
    levels: [u32; 3],
    weights: &'a [[u32; 4]; 4],
    floors: &'a [[u32; 4]; 4],
    gain: [u32; 3],
    chroma_of: [[i32; 3]; 2],
    curve: &'a [u8; 1024],
}

/// `develop_window` for a picture that is the window itself, pixel for pixel. The frame is developed in its own order, where every
/// read and write is in sequence (luma and colour planes of the sensor's shape), and then the planes are turned into the picture
/// in tiles, with the contrast table applied on the way. Same pixels as the general path, in a third of the time.
fn develop_unscaled(raw: &[u16], (sw, sh): (usize, usize), t: &Tables, (left, top): (usize, usize), (row_of, _col_of): (&[usize], &[usize]), out: &mut Picture) {
    let (width, height) = (out.width as usize, out.height as usize);
    // the sensor's rows and columns that picture pixels read a window at (the last row and column have no window below and beside)
    let (y_hi, x_hi) = ((left + width - 1).min(sh - 2), (top + height - 1).min(sw - 2));
    let (rows, columns) = (y_hi - left + 1, x_hi - top + 1);
    let (cell_rows, cell_columns) = (width / 2, height / 2);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());

    let mut scratch = std::mem::take(&mut out.scratch);
    scratch.resize(width * height + 2 * cell_rows * cell_columns, 0);
    let (landscape, cells) = scratch.split_at_mut(width * height);
    let (cell_u, cell_v) = cells.split_at_mut(cell_rows * cell_columns);

    // luma: each sensor row is weighed once and shared by the two windows it is in
    // the threads take small chunks of rows from one queue, so a core that something else is using simply does fewer
    let work = std::sync::Mutex::new(landscape.chunks_mut(LUMA_CHUNK * height).enumerate());
    let total = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..cores)
            .map(|_| {
                let work = &work;
                scope.spawn(move || {
                    let mut total = 0u64;
                    loop {
                    let Some((n, part)) = work.lock().unwrap().next() else { return total };
                    let first = left + n * LUMA_CHUNK;
                    let last = (first + LUMA_CHUNK).min(left + rows);
                    for (y, row) in (first..last).zip(part.chunks_mut(height)) {
                        // a sensor row's weights and floors, by the parity of its columns
                        let (e, o) = ((y & 1) << 1, ((y & 1) << 1) | 1);
                        let (e1, o1) = (((y + 1) & 1) << 1, (((y + 1) & 1) << 1) | 1);
                        let w = [t.weights[e][0], t.weights[o][0], t.weights[e1][0], t.weights[o1][0]];
                        let f = [t.floors[e][0], t.floors[o][0], t.floors[e1][0], t.floors[o1][0]];
                        total += u64::from(kernel::luma_row(&raw[y * sw + top..(y + 1) * sw], &raw[(y + 1) * sw + top..(y + 2) * sw], &w, &f, t.curve, &mut row[..columns]));
                        // the last picture row has no window beside it either, and shows the one before
                        if columns < height {
                            row[columns] = row[columns - 1];
                        }
                    }
                    }
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).sum::<u64>()
    });
    // the exposure's brightness: the mean over the whole developed picture (the first version sampled every 7th pixel)
    out.mean_luma = (total / (rows * columns).max(1) as u64) as u8;

    // colour: one sample per aligned cell of the mosaic, and the channel means the white balance reads
    let work = std::sync::Mutex::new(cell_u.chunks_mut(CELL_CHUNK * cell_columns).zip(cell_v.chunks_mut(CELL_CHUNK * cell_columns)).enumerate());
    let sums = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..cores)
            .map(|_| {
                let work = &work;
                scope.spawn(move || {
                    let mut sums = [0u64; 3];
                    while let Some((n, (u, v))) = { let next = work.lock().unwrap().next(); next } {
                    for (k, (u, v)) in u.chunks_mut(cell_columns).zip(v.chunks_mut(cell_columns)).enumerate() {
                        let line = (left + 2 * (n * CELL_CHUNK + k)) * sw + top;
                        kernel::chroma_row(&raw[line..line + sw - top], &raw[line + sw..line + 2 * sw - top], &t.levels, &t.gain, &t.chroma_of, t.curve, u, v, &mut sums);
                    }
                    }
                    sums
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).fold([0u64; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]])
    });
    out.channels = sums.map(|s| s as f32 / (width * height / 4).max(1) as f32);

    // turn the planes into the picture
    let (luma, chroma) = out.i420.split_at_mut(width * height);
    let (u_plane, v_plane) = chroma.split_at_mut(width * height / 4);
    let band = TURN_ROWS;
    // the landscape row behind each picture column, and the cell row behind each colour column
    let luma_rows: Vec<u32> = row_of[..width].iter().map(|&r| (r - left) as u32).collect();
    let cell_rows_of: Vec<u32> = (0..width / 2).map(|c| (cell_rows - 1 - c) as u32).collect();
    let work = std::sync::Mutex::new(luma.chunks_mut(band * width).zip(u_plane.chunks_mut(band * width / 4)).zip(v_plane.chunks_mut(band * width / 4)).enumerate());
    let mean = out.mean_luma;
    std::thread::scope(|scope| {
        for _ in 0..cores {
            let (landscape, cell_u, cell_v, work, luma_rows, cell_rows_of) = (&*landscape, &*cell_u, &*cell_v, &work, &luma_rows, &cell_rows_of);
            scope.spawn(move || {
                while let Some((n, ((luma, u), v))) = { let next = work.lock().unwrap().next(); next } {
                    let rows = luma.len() / width;
                    kernel::turn(&landscape[n * band..], height, luma_rows, rows, luma, width, Some(mean));
                    kernel::turn(&cell_u[n * band / 2..], cell_columns, cell_rows_of, rows / 2, u, width / 2, None);
                    kernel::turn(&cell_v[n * band / 2..], cell_columns, cell_rows_of, rows / 2, v, width / 2, None);
                }
            });
        }
    });
    out.scratch = scratch;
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
        let data = (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| BLACK + f(x, y)).collect::<Vec<u16>>().into();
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


    // The first version of `develop_window`, kept so that every faster version is held to its exact pixels.
    fn reference_develop_window(frame: &RawFrame, levels: [u16; 3], white_balance: (f32, f32), window: (u32, u32), size: (u32, u32), out: &mut Picture) {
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

    #[test]
    fn the_stretch_in_the_kernel_is_the_stretch_table_for_every_brightness_and_mean() {
        for mean in 0..=255u8 {
            let table = stretch_table(mean);
            // 8 columns of 256 rows (the vector path), then 11 columns of 250 rows (its tails)
            for (cols, rows) in [(8usize, 256usize), (11, 250)] {
                let src: Vec<u8> = (0..cols).flat_map(|_| (0..rows).map(|i| i as u8)).collect();
                let row_of: Vec<u32> = (0..cols as u32).collect();
                let mut dst = vec![0u8; rows * cols];
                kernel::turn(&src, rows, &row_of, rows, &mut dst, cols, Some(mean));
                for i in 0..rows {
                    for c in 0..cols {
                        assert_eq!(dst[i * cols + c], table[i], "mean {mean}, brightness {i}, {cols} x {rows}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_turn_kernel_moves_every_value_to_its_place_with_any_row_order_and_size() {
        for (cols, rows) in [(16usize, 24usize), (13, 21), (8, 8), (3, 5)] {
            let (stride, n) = (rows + 5, cols + 2);
            let src: Vec<u8> = (0..n * stride).map(|i| (i * 7 % 251) as u8).collect();
            // not in order, and one row used twice, as the edge of a frame is
            let row_of: Vec<u32> = (0..cols as u32).map(|c| ((c * 5 + 1) % n as u32).min(n as u32 - 2)).collect();
            let mut dst = vec![0u8; rows * cols];
            kernel::turn(&src, stride, &row_of, rows, &mut dst, cols, None);
            for i in 0..rows {
                for c in 0..cols {
                    assert_eq!(dst[i * cols + c], src[row_of[c] as usize * stride + i], "{cols} x {rows} at {i}, {c}");
                }
            }
        }
    }

    /// A mosaic with texture, edges and every channel moving, so that a wrong tap or phase shows.
    fn busy(width: u32, height: u32) -> RawFrame {
        raw(width, height, |x, y| (((x * 37) ^ (y * 91)) % 2900 + (x / 5 + y / 3) % 400) as u16)
    }

    #[test]
    fn the_developed_picture_equals_the_first_version_at_every_size_and_window_the_unit_uses() {
        let frame = busy(1920, 1080);
        // full size and the two zooms (identity crops), then the 720 x 1280 scaled stream
        for (window, size) in [((1080, 1920), (1080, 1920)), ((536, 960), (536, 960)), ((264, 480), (264, 480)), ((1080, 1920), (720, 1280)), ((134, 70), (134, 70)), ((18, 26), (18, 26)), ((135, 71), (135, 71))] {
            for wb in [(1.8, 1.6), (1.0, 1.0), (3.0, 2.2)] {
                let (mut new, mut old) = (Picture::default(), Picture::default());
                develop_window(&frame, [BLACK, BLACK + 6, BLACK + 11], wb, window, size, &mut new);
                reference_develop_window(&frame, [BLACK, BLACK + 6, BLACK + 11], wb, window, size, &mut old);
                if size.0 % 2 == 1 || size.1 % 2 == 1 {
                    // 4:2:0 has no whole chroma planes at an odd size: the picture must still come out (the general path, not the fast one,
                    // whose planes assume even sizes), with the luma right
                    let luma = (size.0 * size.1) as usize;
                    assert!(new.i420[..luma] == old.i420[..luma], "{window:?} -> {size:?} wb {wb:?}: luma differs");
                    continue;
                }
                assert!(new.i420 == old.i420, "{window:?} -> {size:?} wb {wb:?}: pixels differ");
                assert_eq!(new.channels, old.channels, "{window:?} -> {size:?}");
                // the unscaled path takes the mean over every pixel, the first version over every 7th
                assert!(new.mean_luma.abs_diff(old.mean_luma) <= 2, "{window:?} -> {size:?}: mean {} against {}", new.mean_luma, old.mean_luma);
            }
        }
    }

    /// On the unit only (`cargo test --release -- --ignored colour_stage_time`): the milliseconds a picture costs at each size.
    #[test]
    #[ignore]
    fn colour_stage_time() {
        let frame = raw(1920, 1080, |x, y| ((x * 7 + y * 3) % 3000) as u16);
        let mut out = Picture::default();
        for size in [(1080u32, 1920u32), (720, 1280)] {
            let t = std::time::Instant::now();
            for _ in 0..5 {
                haze(&frame, BLACK);
            }
            let haze_ms = t.elapsed().as_secs_f64() * 200.0;
            develop(&frame, [BLACK; 3], (1.8, 1.6), size, &mut out); // warm up
            let t = std::time::Instant::now();
            for _ in 0..20 {
                develop(&frame, [BLACK; 3], (1.8, 1.6), size, &mut out);
            }
            let develop_ms = t.elapsed().as_secs_f64() * 50.0;
            println!("{}x{}: haze {haze_ms:.1} ms, develop {develop_ms:.1} ms ({:.1} a second together)", size.0, size.1, 1000.0 / (haze_ms + develop_ms));
        }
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
