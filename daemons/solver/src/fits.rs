// SPDX-License-Identifier: GPL-3.0-or-later
//! FITS reading: a 16-bit, two-axis primary image and the few header keys the solver uses.
//!
//! Only the keys in [`Header`] are kept. Every other card, `SITELAT` and `SITELONG` included, is skipped without its
//! value being stored, so no debug print or error message can carry the site.

use std::path::Path;

/// One frame: `pixels[y * width + x]`, physical values (after `BZERO`).
#[derive(Clone)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u16>,
    pub header: Header,
}

/// A frame prints its size and header, never its pixels (a log line must not carry an image).
impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("pixels", &format_args!("<{} values>", self.pixels.len()))
            .field("header", &self.header)
            .finish()
    }
}

/// The header keys the solver uses. Nothing else from the header is kept.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Header {
    /// `BAYERPAT`, e.g. `GRBG`.
    pub bayer: Option<String>,
    /// `RA`, degrees.
    pub ra_deg: Option<f64>,
    /// `DEC`, degrees.
    pub dec_deg: Option<f64>,
    /// `FOCALLEN`, millimeters.
    pub focal_mm: Option<f64>,
    /// `XPIXSZ`, micrometres.
    pub pixel_um: Option<f64>,
    /// `EXPTIME`, seconds.
    pub exptime_s: Option<f64>,
    /// `GAIN`, the sensor gain setting (stock writes 0 to 240).
    pub gain: Option<u32>,
    /// `DATE-OBS`, when the frame was taken.
    pub date_obs: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FitsError {
    Io(String),
    NotFits,
    Unsupported(String),
    Truncated,
}

impl std::fmt::Display for FitsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FitsError::Io(e) => write!(f, "read failed: {e}"),
            FitsError::NotFits => write!(f, "not a FITS file"),
            FitsError::Unsupported(what) => write!(f, "unsupported FITS: {what}"),
            FitsError::Truncated => write!(f, "truncated FITS file"),
        }
    }
}

impl std::error::Error for FitsError {}

const BLOCK: usize = 2880;
/// The most 2880-byte blocks scanned for `END`; a real header is one or two. A file without `END` in this much is
/// not read on into its data.
const MAX_HEADER_BLOCKS: usize = 100;
const CARD: usize = 80;

/// Reads a frame: `BITPIX` 16, `NAXIS` 2, `BSCALE` 1, `BZERO` 0 or 32768. With `BZERO` 0 a negative stored value
/// reads as 0.
pub fn read_frame(path: &Path) -> Result<Frame, FitsError> {
    let bytes = std::fs::read(path).map_err(|e| FitsError::Io(e.to_string()))?;
    parse(&bytes)
}

/// The structural keys, read but not kept in [`Header`].
#[derive(Default)]
struct Layout {
    bitpix: Option<i64>,
    naxis: Option<i64>,
    naxis1: Option<i64>,
    naxis2: Option<i64>,
    bzero: Option<f64>,
    bscale: Option<f64>,
}

fn parse(bytes: &[u8]) -> Result<Frame, FitsError> {
    if !bytes.starts_with(b"SIMPLE  =") || value_text(bytes.get(10..CARD).unwrap_or(&[])) != "T" {
        return Err(FitsError::NotFits);
    }
    let mut header = Header::default();
    let mut layout = Layout::default();
    let mut end = None;
    for (i, card) in bytes[..bytes.len().min(MAX_HEADER_BLOCKS * BLOCK)].chunks(CARD).enumerate() {
        if card.len() < CARD {
            break;
        }
        let key = std::str::from_utf8(&card[..8]).unwrap_or("").trim_end();
        if key == "END" {
            end = Some(i);
            break;
        }
        if &card[8..10] != b"= " {
            continue; // COMMENT, HISTORY, blank: no value
        }
        // Only the kept keys' values are ever looked at; every other card (SITELAT, SITELONG, ...) is skipped here.
        let value = || value_text(&card[10..]);
        match key {
            "BITPIX" => layout.bitpix = int(value()),
            "NAXIS" => layout.naxis = int(value()),
            "NAXIS1" => layout.naxis1 = int(value()),
            "NAXIS2" => layout.naxis2 = int(value()),
            "BZERO" => layout.bzero = real(value()),
            "BSCALE" => layout.bscale = real(value()),
            "BAYERPAT" => header.bayer = string(value()),
            "RA" => header.ra_deg = real(value()),
            "DEC" => header.dec_deg = real(value()),
            "FOCALLEN" => header.focal_mm = real(value()),
            "XPIXSZ" => header.pixel_um = real(value()),
            "EXPTIME" => header.exptime_s = real(value()),
            "DATE-OBS" => header.date_obs = string(value()),
            "GAIN" => header.gain = int(value()).and_then(|g| u32::try_from(g).ok()),
            _ => {}
        }
    }
    let end = end.ok_or(FitsError::Truncated)?;
    let data_start = ((end + 1) * CARD).div_ceil(BLOCK) * BLOCK;

    match layout.bitpix {
        Some(16) => {}
        Some(b) => return Err(FitsError::Unsupported(format!("BITPIX {b}"))),
        None => return Err(FitsError::Unsupported("no BITPIX".into())),
    }
    match layout.naxis {
        Some(2) => {}
        Some(n) => return Err(FitsError::Unsupported(format!("NAXIS {n}"))),
        None => return Err(FitsError::Unsupported("no NAXIS".into())),
    }
    if let Some(s) = layout.bscale {
        if s != 1.0 {
            return Err(FitsError::Unsupported(format!("BSCALE {s}")));
        }
    }
    let bzero = layout.bzero.unwrap_or(0.0);
    let offset: i32 = if bzero == 32768.0 {
        32768
    } else if bzero == 0.0 {
        0
    } else {
        return Err(FitsError::Unsupported(format!("BZERO {bzero}")));
    };
    let dim = |v: Option<i64>, name: &str| match v {
        Some(n) if n > 0 => usize::try_from(n).map_err(|_| FitsError::Unsupported(format!("{name} {n}"))),
        Some(n) => Err(FitsError::Unsupported(format!("{name} {n}"))),
        None => Err(FitsError::Unsupported(format!("no {name}"))),
    };
    let width = dim(layout.naxis1, "NAXIS1")?;
    let height = dim(layout.naxis2, "NAXIS2")?;
    let count = width
        .checked_mul(height)
        .filter(|n| n.checked_mul(2).is_some())
        .ok_or_else(|| FitsError::Unsupported("image too large".into()))?;

    let data = bytes
        .get(data_start..)
        .and_then(|d| d.get(..count * 2))
        .ok_or(FitsError::Truncated)?;
    let pixels = data
        .chunks_exact(2)
        .map(|b| (i32::from(i16::from_be_bytes([b[0], b[1]])) + offset).clamp(0, 65535) as u16)
        .collect();
    Ok(Frame { width, height, pixels, header })
}

/// The value field of a card (after `= `), without its comment. A string value keeps its quotes.
fn value_text(field: &[u8]) -> String {
    let s = String::from_utf8_lossy(field);
    let t = s.trim_start();
    if let Some(rest) = t.strip_prefix('\'') {
        // A string: runs to the closing quote ('' is an escaped quote).
        let mut out = String::from("'");
        let mut chars = rest.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    out.push('\'');
                    continue;
                }
                out.push('\'');
                break;
            }
            out.push(c);
        }
        out
    } else {
        t.split('/').next().unwrap_or("").trim().to_string()
    }
}

fn string(v: String) -> Option<String> {
    let inner = v.strip_prefix('\'')?.strip_suffix('\'')?;
    let s = inner.trim_end();
    (!s.is_empty()).then(|| s.to_string())
}

fn real(v: String) -> Option<f64> {
    v.replace(['D', 'd'], "E").parse::<f64>().ok().filter(|x| x.is_finite())
}

fn int(v: String) -> Option<i64> {
    v.parse().ok()
}

/// Test helpers: synthetic FITS bytes.
#[cfg(test)]
pub(crate) mod test_util {
    /// A FITS file: the cards padded to 2880-byte blocks, then big-endian i16 data, padded.
    pub(crate) fn fits_bytes(cards: &[&str], data: &[i16]) -> Vec<u8> {
        let mut out = Vec::new();
        for card in cards.iter().chain(std::iter::once(&"END")) {
            assert!(card.len() <= 80);
            out.extend_from_slice(format!("{card:<80}").as_bytes());
        }
        while out.len() % 2880 != 0 {
            out.push(b' ');
        }
        for v in data {
            out.extend_from_slice(&v.to_be_bytes());
        }
        while out.len() % 2880 != 0 {
            out.push(0);
        }
        out
    }

    pub(crate) fn card(key: &str, value: &str) -> String {
        format!("{key:<8}= {value:>20}")
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::{card, fits_bytes};
    use super::*;

    fn base_cards(bitpix: &str, w: usize, h: usize) -> Vec<String> {
        vec![
            card("SIMPLE", "T"),
            card("BITPIX", bitpix),
            card("NAXIS", "2"),
            card("NAXIS1", &w.to_string()),
            card("NAXIS2", &h.to_string()),
        ]
    }

    fn write_tmp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("freestar-solver-fits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn read(name: &str, cards: &[String], data: &[i16]) -> Result<Frame, FitsError> {
        let refs: Vec<&str> = cards.iter().map(String::as_str).collect();
        read_frame(&write_tmp(name, &fits_bytes(&refs, data)))
    }

    #[test]
    fn reads_size_and_keys() {
        let mut cards = base_cards("16", 4, 2);
        cards.extend([
            card("BZERO", "32768"),
            "BAYERPAT= 'GRBG'               / Bayer pattern".to_string(),
            card("RA", "271.1"),
            card("DEC", "-23.0"),
            card("FOCALLEN", "250.0"),
            card("XPIXSZ", "2.9"),
            card("EXPTIME", "10."),
            card("GAIN", "80"),
        ]);
        let frame = read("keys.fit", &cards, &[0; 8]).unwrap();
        assert_eq!(frame.width, 4);
        assert_eq!(frame.height, 2);
        assert_eq!(frame.pixels.len(), 8);
        assert_eq!(frame.header.bayer.as_deref(), Some("GRBG"));
        assert_eq!(frame.header.ra_deg, Some(271.1));
        assert_eq!(frame.header.dec_deg, Some(-23.0));
        assert_eq!(frame.header.focal_mm, Some(250.0));
        assert_eq!(frame.header.pixel_um, Some(2.9));
        assert_eq!(frame.header.exptime_s, Some(10.0));
        assert_eq!(frame.header.gain, Some(80));
    }

    #[test]
    fn applies_bzero() {
        let mut cards = base_cards("16", 2, 1);
        cards.push(card("BZERO", "32768"));
        let frame = read("bzero.fit", &cards, &[-32768, 0]).unwrap();
        assert_eq!(frame.pixels[0], 0);
        assert_eq!(frame.pixels[1], 32768);
    }

    #[test]
    fn with_bzero_0_a_negative_stored_value_reads_as_0() {
        let mut cards = base_cards("16", 3, 1);
        cards.push(card("BZERO", "0"));
        let frame = read("bzero0.fit", &cards, &[-5, 0, 7]).unwrap();
        assert_eq!(frame.pixels, vec![0, 0, 7]);
    }

    #[test]
    fn header_never_holds_site_keys() {
        let mut cards = base_cards("16", 2, 1);
        cards.extend([card("BZERO", "32768"), card("SITELAT", "12.3456"), card("SITELONG", "65.4321")]);
        let frame = read("site.fit", &cards, &[0, 0]).unwrap();
        let dump = format!("{:?}", frame.header);
        assert!(!dump.contains("12.3456"), "{dump}");
        assert!(!dump.contains("65.4321"), "{dump}");
        let all = format!("{frame:?}");
        assert!(!all.contains("12.3456") && !all.contains("65.4321"));
    }

    #[test]
    fn truncated_data_is_an_error() {
        let mut cards = base_cards("16", 4, 2);
        cards.push(card("BZERO", "32768"));
        let refs: Vec<&str> = cards.iter().map(String::as_str).collect();
        let mut bytes = fits_bytes(&refs, &[]);
        bytes.truncate(2880); // header only
        bytes.extend_from_slice(&[0u8; 10]); // 5 of 8 pixels
        assert_eq!(read_frame(&write_tmp("trunc.fit", &bytes)).unwrap_err(), FitsError::Truncated);
    }

    #[test]
    fn truncated_header_is_an_error() {
        let bytes = format!("{:<80}", "SIMPLE  =                    T").into_bytes();
        assert_eq!(read_frame(&write_tmp("trunchdr.fit", &bytes)).unwrap_err(), FitsError::Truncated);
    }

    #[test]
    fn simple_false_is_not_fits() {
        let mut cards = base_cards("16", 4, 2);
        cards[0] = card("SIMPLE", "F");
        assert_eq!(read("simple_f.fit", &cards, &[0; 8]).unwrap_err(), FitsError::NotFits);
    }

    #[test]
    fn a_header_without_end_is_truncated_even_if_the_data_holds_an_end_card() {
        // a header with no END, whose "data" happens to hold an END card on an 80-byte boundary
        let cards = base_cards("16", 4, 2);
        let mut bytes = Vec::new();
        for c in &cards {
            bytes.extend_from_slice(format!("{c:<80}").as_bytes());
        }
        bytes.resize(MAX_HEADER_BLOCKS * BLOCK, b' ');
        bytes.extend_from_slice(format!("{:<80}", "END").as_bytes());
        bytes.resize(bytes.len() + BLOCK, 0);
        assert_eq!(read_frame(&write_tmp("noend.fit", &bytes)).unwrap_err(), FitsError::Truncated);
    }

    #[test]
    fn a_frame_prints_without_its_pixels() {
        let f = read("debug.fit", &base_cards("16", 4, 2), &[7; 8]).unwrap();
        let text = format!("{f:?}");
        assert!(text.contains("width: 4") && text.contains("height: 2"), "{text}");
        assert!(!text.contains("pixels: ["), "{text}");
    }

    #[test]
    fn bitpix_8_is_unsupported() {
        let cards = base_cards("8", 2, 1);
        assert!(matches!(read("bitpix8.fit", &cards, &[0]), Err(FitsError::Unsupported(_))));
    }

    #[test]
    fn naxis_3_is_unsupported() {
        let mut cards = base_cards("16", 2, 1);
        cards[2] = card("NAXIS", "3");
        assert!(matches!(read("naxis3.fit", &cards, &[0, 0]), Err(FitsError::Unsupported(_))));
    }

    #[test]
    fn bscale_other_than_one_is_unsupported() {
        let mut cards = base_cards("16", 2, 1);
        cards.push(card("BSCALE", "2.0"));
        assert!(matches!(read("bscale.fit", &cards, &[0, 0]), Err(FitsError::Unsupported(_))));
    }

    #[test]
    fn not_fits() {
        let bytes = vec![b'x'; 2880];
        assert_eq!(read_frame(&write_tmp("notfits.fit", &bytes)).unwrap_err(), FitsError::NotFits);
    }

    #[test]
    fn missing_file_is_io() {
        let path = std::env::temp_dir().join("freestar-solver-no-such-file.fit");
        assert!(matches!(read_frame(&path), Err(FitsError::Io(_))));
    }
}
