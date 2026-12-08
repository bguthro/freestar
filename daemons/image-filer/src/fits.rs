// SPDX-License-Identifier: GPL-3.0-or-later
//! A reader for the primary HDU of a FITS file: `BITPIX` 8, 16, 32 and -32, 2 or 3 axes (1 or 3 planes). A 2-axis
//! file with a `BAYERPAT` header is a raw colour-filter frame and is demosaiced (bilinear) into 3 planes.
use crate::imaging::{Image, ImageError, MAX_INPUT, MAX_SAMPLES};

const BLOCK: usize = 2880;
const MAX_HEADER_BLOCKS: usize = 100;

fn value_of(card: &[u8]) -> Option<String> {
    if &card[8..10] != b"= " {
        return None;
    }
    let raw = String::from_utf8_lossy(&card[10..]).into_owned();
    let t = raw.trim_start();
    let v = if t.starts_with('\'') { t.to_owned() } else { t.split('/').next().unwrap_or("").to_owned() };
    Some(v.trim().to_owned())
}

/// Colour (0 red, 1 green, 2 blue) at the top-left, top-right, bottom-left and bottom-right of each 2x2 block.
fn bayer_pattern(v: &str) -> Option<[u8; 4]> {
    // A string value is quoted and may be followed by a comment: take what is between the first two quotes.
    let t = match v.strip_prefix('\'') {
        Some(rest) => rest.split('\'').next().unwrap_or(""),
        None => v,
    }
    .trim();
    let mut out = [0u8; 4];
    if t.len() != 4 {
        return None;
    }
    for (o, ch) in out.iter_mut().zip(t.chars()) {
        *o = match ch.to_ascii_uppercase() {
            'R' => 0,
            'G' => 1,
            'B' => 2,
            _ => return None,
        };
    }
    // A real pattern has one red, one blue and two greens.
    let count = |c: u8| out.iter().filter(|&&x| x == c).count();
    (count(0) == 1 && count(1) == 2 && count(2) == 1).then_some(out)
}

/// Bilinear demosaic: a site keeps its own colour; each other colour is the mean of that colour's sites in the 3x3
/// neighbourhood (edges use what exists). Returns three planes, red, green, blue.
fn demosaic(raw: &[f32], w: usize, h: usize, pattern: [u8; 4]) -> Vec<f32> {
    let site = |y: usize, x: usize| pattern[(y % 2) * 2 + x % 2];
    let mut out = vec![0f32; 3 * w * h];
    for y in 0..h {
        for x in 0..w {
            let own = site(y, x);
            for colour in 0..3u8 {
                let v = if colour == own {
                    raw[y * w + x]
                } else {
                    let (mut sum, mut n) = (0f32, 0u32);
                    for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                        for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                            if site(yy, xx) == colour {
                                sum += raw[yy * w + xx];
                                n += 1;
                            }
                        }
                    }
                    if n == 0 { raw[y * w + x] } else { sum / n as f32 }
                };
                out[(colour as usize * h + y) * w + x] = v;
            }
        }
    }
    out
}

/// Read the primary HDU. Values are `raw * BSCALE + BZERO` as `f32`; rows keep file order: the Seestar writes the top
/// row first (checked against ZWO's own JPEG of a real stack, 2024 M 101), unlike the FITS standard. Everything is bounds-checked and the sample count is capped before any
/// allocation (design §5.3).
pub fn read(bytes: &[u8]) -> Result<Image, ImageError> {
    read_from(&mut &bytes[..], bytes.len() as u64)
}

/// Like [`read`], from a stream whose total length is `len` (the file size): only the header blocks and the data the
/// header describes are read, so a big file's trailing bytes (and a header that promises more than the file holds)
/// cost nothing. Fails `Malformed` when the stream ends early and `TooLarge` before reading anything when `len`
/// is over [`MAX_INPUT`].
pub fn read_from<R: std::io::Read>(input: &mut R, len: u64) -> Result<Image, ImageError> {
    if len > MAX_INPUT as u64 {
        return Err(ImageError::TooLarge);
    }
    let mut cards: Vec<(String, String)> = Vec::new();
    let mut pos = 0usize;
    let mut first = true;
    let mut ended = false;
    let mut block = vec![0u8; BLOCK];
    while !ended {
        if pos + BLOCK > len as usize || pos >= MAX_HEADER_BLOCKS * BLOCK {
            return Err(ImageError::Malformed);
        }
        input.read_exact(&mut block).map_err(|_| ImageError::Malformed)?;
        let bytes = &block[..];
        for c in 0..BLOCK / 80 {
            let card = &bytes[c * 80..(c + 1) * 80];
            let key = String::from_utf8_lossy(&card[..8]).trim().to_owned();
            if first {
                if key != "SIMPLE" {
                    return Err(ImageError::Malformed);
                }
                first = false;
            }
            if key == "END" {
                ended = true;
                break;
            }
            if let Some(v) = value_of(card) {
                cards.push((key, v));
            }
        }
        pos += BLOCK;
    }
    let get = |k: &str| cards.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    let int = |k: &str| get(k).and_then(|v| v.parse::<i64>().ok());
    let bitpix = int("BITPIX").ok_or(ImageError::Malformed)?;
    if !matches!(bitpix, 8 | 16 | 32 | -32) {
        return Err(ImageError::Unsupported);
    }
    let naxis = int("NAXIS").ok_or(ImageError::Malformed)?;
    if !(naxis == 2 || naxis == 3) {
        return Err(ImageError::Unsupported);
    }
    let dim = |k: &str| get(k).and_then(|v| v.parse::<u64>().ok()).ok_or(ImageError::Malformed);
    let (w, h) = (dim("NAXIS1")?, dim("NAXIS2")?);
    let planes: u64 = if naxis == 3 {
        match dim("NAXIS3")? {
            1 => 1,
            3 => 3,
            _ => return Err(ImageError::Unsupported),
        }
    } else {
        1
    };
    if w == 0 || h == 0 {
        return Err(ImageError::Malformed);
    }
    let pattern = if naxis == 2 { get("BAYERPAT").and_then(bayer_pattern) } else { None };
    let samples = w
        .checked_mul(h)
        .and_then(|n| n.checked_mul(planes))
        .filter(|&n| n <= MAX_SAMPLES && (pattern.is_none() || n * 3 <= MAX_SAMPLES))
        .ok_or(ImageError::TooLarge)?;
    let float = |k: &str, default: f64| match get(k) {
        None => Ok(default),
        Some(v) => v.replace(['D', 'd'], "E").parse::<f64>().ok().filter(|f| f.is_finite()).ok_or(ImageError::Malformed),
    };
    let (bscale, bzero) = (float("BSCALE", 1.0)?, float("BZERO", 0.0)?);
    if bscale == 0.0 {
        return Err(ImageError::Malformed);
    }
    let per = (bitpix.unsigned_abs() / 8) as usize;
    let need = samples as usize * per;
    if (need as u64) > len - pos as u64 {
        return Err(ImageError::Malformed);
    }
    let mut data = vec![0u8; need];
    input.read_exact(&mut data).map_err(|_| ImageError::Malformed)?;
    let (w, h, planes) = (w as usize, h as usize, planes as usize);
    let mut out = vec![0f32; samples as usize];
    for p in 0..planes {
        for r in 0..h {
            for c in 0..w {
                let i = ((p * h + r) * w + c) * per;
                let raw: f64 = match bitpix {
                    8 => data[i] as f64,
                    16 => i16::from_be_bytes([data[i], data[i + 1]]) as f64,
                    32 => i32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as f64,
                    _ => f32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as f64,
                };
                out[(p * h + r) * w + c] = (raw * bscale + bzero) as f32;
            }
        }
    }
    if let Some(p) = pattern {
        return Ok(Image { width: w as u32, height: h as u32, planes: 3, data: demosaic(&out, w, h, p) });
    }
    Ok(Image { width: w as u32, height: h as u32, planes: planes as u8, data: out })
}

#[cfg(test)]
#[path = "fits_tests.rs"]
mod tests;
