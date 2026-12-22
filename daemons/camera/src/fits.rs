//! Stock-format FITS output: 16-bit, 1080 wide by 1920 tall, no position or site cards.

use crate::error::CaptureError;
use crate::frame::{rotate_cw, RawFrame, SENSOR_HEIGHT, SENSOR_WIDTH};
use std::path::Path;

/// What goes in the header besides the geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct Meta {
    pub exposure_s: f64,
    pub gain: u32,
    /// `Bias`, `Dark` or `Light`.
    pub imagetyp: String,
    /// `IRCUT` or `LP`, when the frame is a light taken with a known wheel position.
    pub filter: Option<String>,
    /// The target's name, when there is one.
    pub object: Option<String>,
}

/// The FITS bytes of a sensor frame (1920 by 1080), rotated clockwise to 1080 by 1920.
pub fn to_bytes(frame: &RawFrame, meta: &Meta) -> Result<Vec<u8>, CaptureError> {
    if frame.width != SENSOR_WIDTH
        || frame.height != SENSOR_HEIGHT
        || frame.data.len() != (SENSOR_WIDTH * SENSOR_HEIGHT) as usize
    {
        return Err(CaptureError::BadFormat);
    }
    let rotated = rotate_cw(frame);
    let cards = [
        card_bool("SIMPLE", true, "file does conform to FITS standard"),
        card_int("BITPIX", 16, "number of bits per data pixel"),
        card_int("NAXIS", 2, "number of data axes"),
        card_int("NAXIS1", rotated.width as i64, "length of data axis 1"),
        card_int("NAXIS2", rotated.height as i64, "length of data axis 2"),
        card_int("BZERO", 32768, "offset data range to that of unsigned"),
        card_int("BSCALE", 1, "default scaling factor"),
        card_str("CREATOR", "Freestar capture", "Capture software"),
        card_float("FOCALLEN", 250.0, "Focal length of telescope in mm"),
        card_int("XBINNING", 1, "Camera X Bin"),
        card_int("YBINNING", 1, "Camera Y Bin"),
        card_float("XPIXSZ", 2.9, "pixel size in microns (with binning)"),
        card_float("YPIXSZ", 2.9, "pixel size in microns (with binning)"),
        card_str("IMAGETYP", &meta.imagetyp, "Type of image"),
        card_float("EXPOSURE", meta.exposure_s, "Exposure time in seconds"),
        card_float("EXPTIME", meta.exposure_s, "Exposure time in seconds"),
        card_str("BAYERPAT", "GRBG", "Bayer pattern"),
        card_int("GAIN", meta.gain as i64, "Gain Value"),
        card_str("INSTRUME", "Seestar S50", "Camera model"),
    ]
    .into_iter()
    .chain(meta.filter.as_deref().map(|f| card_str("FILTER", f, "Filter used when taking image")))
    .chain(meta.object.as_deref().map(|o| card_str("OBJECT", o, "Name of the object of interest")))
    .collect::<Vec<_>>();
    let mut out = Vec::new();
    for c in &cards {
        out.extend_from_slice(format!("{c:<80}").as_bytes());
    }
    out.extend_from_slice(format!("{:<80}", "END").as_bytes());
    out.resize(out.len().div_ceil(2880) * 2880, b' ');
    for &v in rotated.data.iter() {
        // BZERO 32768: the stored signed value is the pixel value minus 32768.
        out.extend_from_slice(&((v as i32 - 32768) as i16).to_be_bytes());
    }
    out.resize(out.len().div_ceil(2880) * 2880, 0);
    Ok(out)
}

fn card_bool(key: &str, v: bool, comment: &str) -> String {
    format!("{key:<8}= {:>20} / {comment}", if v { "T" } else { "F" })
}

fn card_int(key: &str, v: i64, comment: &str) -> String {
    format!("{key:<8}= {v:>20} / {comment}")
}

fn card_float(key: &str, v: f64, comment: &str) -> String {
    let mut text = format!("{v}");
    if !text.contains('.') && !text.contains('e') {
        text.push('.');
    }
    format!("{key:<8}= {text:>20} / {comment}")
}

/// Twin of `card_str` in `imaging/src/fits.rs`: a card is 80 printable ASCII characters, so other characters become `_`, an apostrophe is
/// doubled, and the value, then the comment, is cut to fit (a longer or accented target name used to push `END` off its boundary).
fn card_str(key: &str, v: &str, comment: &str) -> String {
    let mut quoted = String::new();
    for c in v.chars() {
        let c = if (' '..='~').contains(&c) { c } else { '_' };
        let piece = if c == '\'' { "''".to_string() } else { c.to_string() };
        if quoted.len() + piece.len() > 68 {
            break;
        }
        quoted.push_str(&piece);
    }
    let head = format!("{key:<8}= {:<20}", format!("'{quoted:<8}'"));
    let room = 80usize.saturating_sub(head.len() + 3);
    if room == 0 {
        return head;
    }
    format!("{head} / {}", &comment[..comment.len().min(room)])
}

/// Writes `bytes` to a new file; an existing path is `exists` and stays untouched. A write that fails leaves no file behind: a partial
/// file under the final name would read as "already saved" on the retry (review R11).
pub fn write_new(path: &Path, bytes: &[u8]) -> Result<(), CaptureError> {
    write_new_with(path, bytes, <std::fs::File as std::io::Write>::write_all)
}

fn write_new_with(path: &Path, bytes: &[u8], write: impl FnOnce(&mut std::fs::File, &[u8]) -> std::io::Result<()>) -> Result<(), CaptureError> {
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            CaptureError::Exists
        } else {
            CaptureError::WriteFailed
        }
    })?;
    write(&mut f, bytes).map_err(|_| {
        drop(f);
        let _ = std::fs::remove_file(path);
        CaptureError::WriteFailed
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sensor_frame(value: impl Fn(u32, u32) -> u16) -> RawFrame {
        let mut data = Vec::new();
        for y in 0..SENSOR_HEIGHT {
            for x in 0..SENSOR_WIDTH {
                data.push(value(x, y));
            }
        }
        RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: data.into() }
    }

    fn meta() -> Meta {
        Meta { exposure_s: 0.5, gain: 80, imagetyp: "Dark".into(), filter: None, object: None }
    }

    fn header(bytes: &[u8]) -> Vec<String> {
        bytes
            .chunks(80)
            .map(|c| String::from_utf8_lossy(c).trim_end().to_string())
            .take_while(|c| c != "END")
            .collect()
    }

    fn card<'a>(cards: &'a [String], key: &str) -> Option<&'a str> {
        cards.iter().find(|c| c.starts_with(&format!("{key:<8}="))).map(|c| c[10..].split('/').next().unwrap().trim())
    }

    #[test]
    fn header_has_stock_geometry_and_cards() {
        let bytes = to_bytes(&sensor_frame(|_, _| 480), &meta()).unwrap();
        let h = header(&bytes);
        assert_eq!(card(&h, "NAXIS1"), Some("1080"));
        assert_eq!(card(&h, "NAXIS2"), Some("1920"));
        assert_eq!(card(&h, "BITPIX"), Some("16"));
        assert_eq!(card(&h, "BZERO"), Some("32768"));
        assert_eq!(card(&h, "BAYERPAT"), Some("'GRBG    '"));
        assert_eq!(card(&h, "GAIN"), Some("80"));
        assert_eq!(card(&h, "IMAGETYP"), Some("'Dark    '"));
        assert_eq!(card(&h, "EXPTIME").map(|v| v.parse::<f64>().unwrap()), Some(0.5));
        assert_eq!(card(&h, "XPIXSZ").map(|v| v.parse::<f64>().unwrap()), Some(2.9));
        assert_eq!(card(&h, "FOCALLEN").map(|v| v.parse::<f64>().unwrap()), Some(250.0));
    }

    #[test]
    fn a_light_with_a_filter_and_a_target_names_them_and_the_camera_as_stocks_do() {
        let m = Meta { filter: Some("LP".into()), object: Some("M42".into()), ..meta() };
        let h = header(&to_bytes(&sensor_frame(|_, _| 1), &m).unwrap());
        assert_eq!(card(&h, "FILTER"), Some("'LP      '"));
        assert_eq!(card(&h, "OBJECT"), Some("'M42     '"));
        assert_eq!(card(&h, "INSTRUME"), Some("'Seestar S50'"));
        let plain = header(&to_bytes(&sensor_frame(|_, _| 1), &meta()).unwrap());
        assert!(card(&plain, "FILTER").is_none() && card(&plain, "OBJECT").is_none(), "unnamed frames name nothing");
    }

    #[test]
    fn any_target_name_leaves_every_card_80_printable_characters_and_the_end_card_in_place() {
        // review R03: the card was not cut, ASCII-only or quote-doubled, so a long or accented name moved END off its 80-byte boundary
        // and the whole sub-frame could not be read back
        for name in ["Barnard's Galaxy", "\u{160}korpion", "Heart (IC 1805)", &"N".repeat(64), &"\u{e9}".repeat(30)] {
            let m = Meta { object: Some(name.to_string()), ..meta() };
            let bytes = to_bytes(&sensor_frame(|_, _| 1), &m).unwrap();
            let end = bytes.chunks(80).take(36).position(|c| c.starts_with(b"END")).unwrap_or_else(|| panic!("no END card for {name:?}"));
            assert!(bytes[..80 * (end + 1)].iter().all(|b| (0x20..=0x7e).contains(b)), "a non-ASCII byte in the header for {name:?}");
            assert_eq!(bytes.len() % 2880, 0);
            let h = header(&bytes);
            assert!(h.iter().all(|c| c.len() <= 80));
            assert!(card(&h, "OBJECT").is_some(), "{name:?}");
        }
        let h = header(&to_bytes(&sensor_frame(|_, _| 1), &Meta { object: Some("Barnard's Galaxy".into()), ..meta() }).unwrap());
        assert_eq!(card(&h, "OBJECT"), Some("'Barnard''s Galaxy'"));
    }

    #[test]
    fn length_is_whole_blocks_and_data_is_signed_big_endian_offset() {
        let bytes = to_bytes(&sensor_frame(|_, _| 480), &meta()).unwrap();
        assert_eq!(bytes.len() % 2880, 0);
        let start = header_len(&bytes);
        let v = i16::from_be_bytes([bytes[start], bytes[start + 1]]);
        assert_eq!(v as i32, 480 - 32768);
    }

    #[test]
    fn no_position_or_site_cards() {
        let bytes = to_bytes(&sensor_frame(|_, _| 1), &meta()).unwrap();
        let h = header(&bytes);
        for key in ["SITELAT", "SITELONG", "RA", "DEC", "DATE-OBS", "TELESCOP", "OBJECT"] {
            assert!(card(&h, key).is_none(), "{key} present");
        }
    }

    #[test]
    fn rotation_puts_the_sensor_corner_where_stock_has_it() {
        // Sensor pixel (0, 0) goes to (1079, 0): the last value of the first output row.
        let bytes = to_bytes(&sensor_frame(|x, y| if x == 0 && y == 0 { 4000 } else { 100 }), &meta()).unwrap();
        let start = header_len(&bytes);
        let at = start + 1079 * 2;
        assert_eq!(i16::from_be_bytes([bytes[at], bytes[at + 1]]) as i32, 4000 - 32768);
        assert_eq!(i16::from_be_bytes([bytes[start], bytes[start + 1]]) as i32, 100 - 32768);
    }

    fn header_len(bytes: &[u8]) -> usize {
        let end = bytes.chunks(80).position(|c| c.starts_with(b"END")).unwrap();
        ((end + 1) * 80).div_ceil(2880) * 2880
    }

    #[test]
    fn a_frame_of_another_size_is_refused() {
        let f = RawFrame { width: 640, height: 480, data: vec![0; 640 * 480].into() };
        assert_eq!(to_bytes(&f, &meta()), Err(CaptureError::BadFormat));
        let short = RawFrame { width: SENSOR_WIDTH, height: SENSOR_HEIGHT, data: vec![0; 10].into() };
        assert_eq!(to_bytes(&short, &meta()), Err(CaptureError::BadFormat));
    }

    #[test]
    fn write_new_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("freestar-camera-fits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.fit");
        write_new(&p, b"first").unwrap();
        assert_eq!(write_new(&p, b"second"), Err(CaptureError::Exists));
        assert_eq!(std::fs::read(&p).unwrap(), b"first");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_write_that_fails_leaves_no_file_so_the_retry_is_a_whole_one() {
        // review R11: the half-written file stayed under its final name, and the retry read it as already saved
        let dir = std::env::temp_dir().join(format!("fs-wn-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.fit");
        let half = |f: &mut std::fs::File, b: &[u8]| -> std::io::Result<()> {
            std::io::Write::write_all(f, &b[..b.len() / 2])?;
            Err(std::io::ErrorKind::StorageFull.into())
        };
        assert_eq!(write_new_with(&p, b"0123456789", half), Err(CaptureError::WriteFailed));
        assert!(!p.exists(), "a partial file was left under the final name");
        write_new(&p, b"0123456789").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"0123456789");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
