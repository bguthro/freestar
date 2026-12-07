// SPDX-License-Identifier: GPL-3.0-or-later
//! The first frame of an uncompressed 8-bit AVI (`smb` R16: raw video is `-RAW.avi`, 8 bits per pixel).
use crate::imaging::{Image, ImageError, MAX_SAMPLES};

#[derive(Default)]
struct State<'a> {
    in_video: bool,
    format: Option<(i64, i64, u16, [u8; 4])>,
    frame: Option<&'a [u8]>,
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Walk the RIFF chunks of `buf`, descending into the `hdrl`, `strl` and `movi` lists. A chunk whose size runs
/// past its parent is `Malformed`.
fn walk<'a>(buf: &'a [u8], st: &mut State<'a>, depth: u32) -> Result<(), ImageError> {
    let mut pos = 0usize;
    while pos + 8 <= buf.len() {
        let id = &buf[pos..pos + 4];
        let size = le32(buf, pos + 4) as usize;
        let start = pos + 8;
        let end = start.checked_add(size).filter(|&e| e <= buf.len()).ok_or(ImageError::Malformed)?;
        let body = &buf[start..end];
        match id {
            b"LIST" if body.len() >= 4 && depth < 4 && matches!(&body[..4], b"hdrl" | b"strl" | b"movi") => {
                walk(&body[4..], st, depth + 1)?;
            }
            b"strh" if body.len() >= 4 => st.in_video = &body[..4] == b"vids",
            b"strf" if st.in_video && st.format.is_none() && body.len() >= 20 => {
                let comp = [body[16], body[17], body[18], body[19]];
                st.format = Some((
                    i32::from_le_bytes([body[4], body[5], body[6], body[7]]) as i64,
                    i32::from_le_bytes([body[8], body[9], body[10], body[11]]) as i64,
                    u16::from_le_bytes([body[14], body[15]]),
                    comp,
                ));
            }
            [b'0', b'0', b'd', b'b'] | [b'0', b'0', b'd', b'c'] if st.frame.is_none() => st.frame = Some(body),
            _ => {}
        }
        if st.format.is_some() && st.frame.is_some() {
            return Ok(());
        }
        pos = end + (size & 1);
    }
    Ok(())
}

/// The first video frame as gray samples, top row first. Only uncompressed 8-bit frames (rows padded to 4 bytes,
/// the palette ignored) are converted; anything else is `Unsupported`.
pub fn first_frame(bytes: &[u8]) -> Result<Image, ImageError> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"AVI " {
        return Err(ImageError::Malformed);
    }
    let mut st = State::default();
    walk(&bytes[12..], &mut st, 0)?;
    let (width, height, bits, comp) = st.format.ok_or(ImageError::Malformed)?;
    let frame = st.frame.ok_or(ImageError::Malformed)?;
    if comp != [0, 0, 0, 0] || bits != 8 {
        return Err(ImageError::Unsupported);
    }
    let (w, h) = (width, height.abs());
    if w <= 0 || h == 0 {
        return Err(ImageError::Malformed);
    }
    if (w as u64).checked_mul(h as u64).is_none_or(|n| n > MAX_SAMPLES) {
        return Err(ImageError::TooLarge);
    }
    let (w, h) = (w as usize, h as usize);
    let stride = (w + 3) & !3;
    if frame.len() < stride * h {
        return Err(ImageError::Malformed);
    }
    let bottom_up = height > 0;
    let mut data = Vec::with_capacity(w * h);
    for row in 0..h {
        let src = if bottom_up { h - 1 - row } else { row };
        data.extend(frame[src * stride..src * stride + w].iter().map(|&b| b as f32));
    }
    Ok(Image { width: w as u32, height: h as u32, planes: 1, data })
}

#[cfg(test)]
#[path = "avi_tests.rs"]
mod tests;
