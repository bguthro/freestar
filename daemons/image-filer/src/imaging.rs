// SPDX-License-Identifier: GPL-3.0-or-later
//! Decoded images, the percentile stretch and the JPEG encoder.

use std::sync::{Mutex, MutexGuard};

/// Largest input file read for a conversion.
pub const MAX_INPUT: usize = 128 * 1024 * 1024;
/// Largest image: `width * height * planes` samples (the biggest real frame is about 25 Mi samples).
pub const MAX_SAMPLES: u64 = 32 * 1024 * 1024;

/// ZWO's thumbnails are 148 x 264 for a 1080 x 1920 frame (191 of 192 on a real card).
pub const THUMB_LONG_EDGE: u32 = 264;
pub const QUALITY_FULL: u8 = 85;
pub const QUALITY_THUMB: u8 = 80;

/// A third version; can still be better.
///
/// The spec does not define a stretch (files-and-album R4a: "converted whole"), so this is ours: an automatic midtone stretch
/// fitted to ZWO's own JPEGs. One curve serves the three color planes, measured from each plane's own sky (its median): black is
/// `black_sigmas * sigma` under the sky, where sigma is the green plane's (the median minus the 15.87th percentile: one standard
/// deviation of the sky, read from the lower half so stars do not inflate it); white is the largest of the planes'
/// `white_percentile` above its sky; the curve is a midtone transfer function chosen so the sky lands at `median_target` of full
/// scale. Each plane's sky comes out equally bright, and light the same height above the sky comes out the same in every plane,
/// so a white star stays white.
///
/// Measured on six of ZWO's stacks and their JPEGs (2026-12-24, `docs/validation/jpg-stretch.md`): fitted plane by plane, ZWO's
/// curve has the same black offset in all three (2.7 to 3.1 of green's sigma), the same half-grey point, and the sky at 37 to 41
/// of 255. The second version gave each plane its own curve from its own sigma and its own brightest pixels (black 4 sigma, sky
/// at 10%, fitted by grid search on 14 other stacks to a mean error of about 6 of 255): the red plane of a stack is the noisiest,
/// so it was stretched least and stars and nebulae came out green, and the whole picture was darker than ZWO's. Raw Bayer frames
/// are demosaiced in `fits` (bilinear); the per-plane sky balances them.
pub struct Stretch {
    pub black_sigmas: f64,
    pub white_percentile: f64,
    pub median_target: f64,
}

pub const STRETCH: Stretch = Stretch { black_sigmas: 2.9, white_percentile: 0.99999, median_target: 0.15 };

#[derive(Debug, PartialEq)]
pub enum ImageError {
    /// A format or option this daemon does not convert.
    Unsupported,
    /// The file is not what its header says.
    Malformed,
    /// Over the input or sample cap.
    TooLarge,
}

/// Pixels as `f32`, plane-major (`planes` is 1 or 3), rows top first.
#[derive(Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub planes: u8,
    pub data: Vec<f32>,
}

/// The one conversion at a time lock: the unit has 1750 MB of RAM shared with the stock imager.
pub fn convert_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

const BINS: usize = 65536;

/// The `p`th quantile (0 to 1) of the finite values, from two histogram passes (never a sorted copy). The first
/// pass bins the whole range and finds the bin holding the target rank; the second bins just that bin's range, so one
/// hot pixel in a float frame cannot flatten the result.
pub fn percentile(values: &[f32], p: f64) -> Option<f32> {
    let finite = || values.iter().copied().filter(|v| v.is_finite());
    let (mut min, mut max, mut n) = (f32::MAX, f32::MIN, 0u64);
    for v in finite() {
        min = min.min(v);
        max = max.max(v);
        n += 1;
    }
    if n == 0 {
        return None;
    }
    if min == max {
        return Some(min);
    }
    let rank = ((n - 1) as f64 * p.clamp(0.0, 1.0)) as u64;
    let (min64, span) = (min as f64, max as f64 - min as f64);
    let scale = BINS as f64 / span;
    let bin = |v: f32| (((v as f64 - min64) * scale) as usize).min(BINS - 1);
    let mut hist = vec![0u32; BINS];
    for v in finite() {
        hist[bin(v)] += 1;
    }
    let (mut cum, mut target_bin) = (0u64, BINS - 1);
    for (i, &c) in hist.iter().enumerate() {
        if cum + c as u64 > rank {
            target_bin = i;
            break;
        }
        cum += c as u64;
    }
    let lo = min64 + target_bin as f64 / scale;
    let hi = min64 + (target_bin + 1) as f64 / scale;
    let scale2 = BINS as f64 / (hi - lo);
    let mut h2 = vec![0u32; BINS];
    for v in finite().filter(|&v| bin(v) == target_bin) {
        h2[(((v as f64 - lo) * scale2) as usize).min(BINS - 1)] += 1;
    }
    let want = rank - cum;
    let mut c2 = 0u64;
    for (i, &c) in h2.iter().enumerate() {
        if c2 + c as u64 > want {
            return Some((lo + (i as f64 + 0.5) / scale2) as f32);
        }
        c2 += c as u64;
    }
    Some(hi as f32)
}

/// Map every sample to 0..=255 with [`STRETCH`] (plane-major, same layout as `img.data`). Non-finite samples
/// become 0; an image with no finite sample is `Malformed`; a flat image is all 0.
pub fn stretch(img: &Image) -> Result<Vec<u8>, ImageError> {
    let plane_len = img.width as usize * img.height as usize;
    let planes: Vec<&[f32]> = img.data.chunks(plane_len.max(1)).collect();
    // each plane's sky, its spread and how far its brightest pixels stand above the sky, one thread a plane (a stack's three
    // take most of the conversion)
    let sky_of = |plane: &[f32]| {
        let med = percentile(plane, 0.5).ok_or(ImageError::Malformed)? as f64;
        let low = percentile(plane, 0.1587).ok_or(ImageError::Malformed)? as f64;
        let white = percentile(plane, STRETCH.white_percentile).ok_or(ImageError::Malformed)? as f64;
        Ok((med, (med - low).max(0.0), white - med))
    };
    let skies: Vec<(f64, f64, f64)> = std::thread::scope(|scope| {
        let threads: Vec<_> = planes.iter().map(|plane| scope.spawn(move || sky_of(plane))).collect();
        threads.into_iter().map(|t| t.join().unwrap_or(Err(ImageError::Malformed))).collect::<Result<_, _>>()
    })?;
    // one curve for every plane: black from the green plane's spread (the reference; a single plane is its own), white from the
    // plane whose brightest pixels stand highest
    let sigma = if skies.len() == 3 { skies[1].1 } else { skies.first().map_or(0.0, |s| s.1) };
    let under = STRETCH.black_sigmas * sigma;
    let span = under + skies.iter().map(|s| s.2).fold(f64::MIN, f64::max);
    let mut out = vec![0u8; img.data.len()];
    if span.is_nan() || span <= 0.0 {
        return Ok(out);
    }
    // Midtone m with mtf(t_sky, m) = target, where mtf(t, m) = (m - 1) t / ((2m - 1) t - m).
    let t_sky = (under / span).clamp(1e-6, 1.0 - 1e-6);
    let y = STRETCH.median_target;
    let m = t_sky * (y - 1.0) / (2.0 * t_sky * y - t_sky - y);
    std::thread::scope(|scope| {
        for ((plane, mapped), (med, _, _)) in planes.iter().zip(out.chunks_mut(plane_len.max(1))).zip(&skies) {
            let black = med - under;
            scope.spawn(move || {
                for (o, &x) in mapped.iter_mut().zip(*plane) {
                    if x.is_finite() {
                        let t = ((x as f64 - black) / span).clamp(0.0, 1.0);
                        let v = (m - 1.0) * t / ((2.0 * m - 1.0) * t - m);
                        *o = (255.0 * v).round().clamp(0.0, 255.0) as u8;
                    }
                }
            });
        }
    });
    Ok(out)
}

/// Shrink one plane with a box filter.
fn shrink(plane: &[u8], w: usize, h: usize, ow: usize, oh: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(ow * oh);
    for oy in 0..oh {
        let (y0, y1) = (oy * h / oh, ((oy + 1) * h / oh).max(oy * h / oh + 1));
        for ox in 0..ow {
            let (x0, x1) = (ox * w / ow, ((ox + 1) * w / ow).max(ox * w / ow + 1));
            let mut sum = 0u32;
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += plane[y * w + x] as u32;
                }
            }
            out.push((sum / ((y1 - y0) * (x1 - x0)) as u32) as u8);
        }
    }
    out
}

/// Encode `img` as a baseline JPEG, scaled down so its long edge is at most `long_edge` when given.
pub fn to_jpeg(img: &Image, long_edge: Option<u32>, quality: u8) -> Result<Vec<u8>, ImageError> {
    to_jpegs(img, &[(long_edge, quality)]).map(|mut v| v.swap_remove(0))
}

/// One JPEG for each `(long_edge, quality)`, all from one stretch of `img`, which is most of the work (a picture and its thumbnail).
pub fn to_jpegs(img: &Image, sizes: &[(Option<u32>, u8)]) -> Result<Vec<Vec<u8>>, ImageError> {
    let (w, h, planes) = (img.width as usize, img.height as usize, img.planes as usize);
    if w == 0 || h == 0 || w > 65535 || h > 65535 || !(planes == 1 || planes == 3) || img.data.len() != w * h * planes {
        return Err(ImageError::Malformed);
    }
    let st = stretch(img)?;
    sizes.iter().map(|&(long_edge, quality)| encode(&st, w, h, planes, long_edge, quality)).collect()
}

/// The stretched planes `st` of a `w` by `h` image as one JPEG.
fn encode(st: &[u8], w: usize, h: usize, planes: usize, long_edge: Option<u32>, quality: u8) -> Result<Vec<u8>, ImageError> {
    let (ow, oh) = match long_edge {
        Some(n) if (w.max(h) as u32) > n => {
            // integer division, as the stock does (1080 * 264 / 1920 is 148, not 149)
            let long = w.max(h);
            ((w * n as usize / long).max(1), (h * n as usize / long).max(1))
        }
        _ => (w, h),
    };
    let planes_out: Vec<Vec<u8>> = (0..planes)
        .map(|p| {
            let plane = &st[p * w * h..(p + 1) * w * h];
            if (ow, oh) == (w, h) {
                plane.to_vec()
            } else {
                shrink(plane, w, h, ow, oh)
            }
        })
        .collect();
    let (pixels, color) = if planes == 1 {
        (planes_out.into_iter().next().unwrap_or_default(), jpeg_encoder::ColorType::Luma)
    } else {
        let mut v = Vec::with_capacity(ow * oh * 3);
        for ((r, g), b) in planes_out[0].iter().zip(&planes_out[1]).zip(&planes_out[2]) {
            v.extend([*r, *g, *b]);
        }
        (v, jpeg_encoder::ColorType::Rgb)
    };
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, quality)
        .encode(&pixels, ow as u16, oh as u16, color)
        .map_err(|_| ImageError::Unsupported)?;
    Ok(out)
}

#[cfg(test)]
#[path = "imaging_tests.rs"]
mod tests;
