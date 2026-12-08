// SPDX-License-Identifier: GPL-3.0-or-later
//! A reader for the primary HDU of a FITS file: `BITPIX` 8, 16, 32 and -32, 2 or 3 axes (1 or 3 planes).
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

/// Read the primary HDU. Values are `raw * BSCALE + BZERO` as `f32`; rows keep file order: the Seestar writes the top
/// row first (checked against ZWO's own JPEG of a real stack, 2024 M 101), unlike the FITS standard. Everything is bounds-checked and the sample count is capped before any
/// allocation (design §5.3).
pub fn read(bytes: &[u8]) -> Result<Image, ImageError> {
    if bytes.len() > MAX_INPUT {
        return Err(ImageError::TooLarge);
    }
    let mut cards: Vec<(String, String)> = Vec::new();
    let mut pos = 0usize;
    let mut first = true;
    let mut ended = false;
    while !ended {
        if pos + BLOCK > bytes.len() || pos >= MAX_HEADER_BLOCKS * BLOCK {
            return Err(ImageError::Malformed);
        }
        for c in 0..BLOCK / 80 {
            let card = &bytes[pos + c * 80..pos + (c + 1) * 80];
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
    let samples = w
        .checked_mul(h)
        .and_then(|n| n.checked_mul(planes))
        .filter(|&n| n <= MAX_SAMPLES)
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
    let data = &bytes[pos..];
    if data.len() < need {
        return Err(ImageError::Malformed);
    }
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
    Ok(Image { width: w as u32, height: h as u32, planes: planes as u8, data: out })
}

#[cfg(test)]
#[path = "fits_tests.rs"]
mod tests;
