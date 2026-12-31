//! Writing a stacked RGB frame as stock's file shape: 16-bit, three planes, `BZERO` 32768. No site cards and no pointing cards (`RA`,
//! `DEC`, `DATE-OBS`); the plate solution of the reference frame is written as a WCS when there is one.

use crate::debayer::Rgb;
use crate::annotate::Wcs;
use crate::register::Pose;
use crate::error::StackError;
use std::path::Path;

/// What goes in the header besides the geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct Meta {
    pub exposure_s: f64,
    pub gain: u32,
    pub stack_count: u32,
}

/// What a stack says about the sky it holds, when it is known.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sky {
    /// The solved pose of the reference frame (the grid every other frame is warped onto).
    pub pose: Option<Pose>,
    pub object: Option<String>,
    pub filter: Option<String>,
}

/// The FITS bytes of `rgb`.
pub fn to_bytes(rgb: &Rgb, meta: &Meta) -> Vec<u8> {
    to_bytes_with(rgb, meta, &Sky::default())
}

/// The FITS bytes of `rgb` with the filter, object and plate solution in `sky`.
pub fn to_bytes_with(rgb: &Rgb, meta: &Meta, sky: &Sky) -> Vec<u8> {
    let mut cards = vec![
        card_bool("SIMPLE", true, "file does conform to FITS standard"),
        card_int("BITPIX", 16, "number of bits per data pixel"),
        card_int("NAXIS", 3, "number of data axes"),
        card_int("NAXIS1", rgb.width as i64, "length of data axis 1"),
        card_int("NAXIS2", rgb.height as i64, "length of data axis 2"),
        card_int("NAXIS3", 3, "length of data axis 3"),
        card_int("BZERO", 32768, "offset data range to that of unsigned short"),
        card_int("BSCALE", 1, "default scaling factor"),
        card_str("CREATOR", "Freestar stack", "Capture software"),
        card_str("IMAGETYP", "Light", "Type of image"),
        card_int("STACKCNT", meta.stack_count as i64, "Stack frames"),
        card_float("EXPTIME", meta.exposure_s, "Exposure time in seconds"),
        card_float("TOTALEXP", meta.exposure_s * meta.stack_count as f64, "Total Exposure Time in seconds"),
        card_int("GAIN", meta.gain as i64, "Gain Value"),
        card_float("EXPOSURE", meta.exposure_s, "Exposure time in seconds"),
        card_str("INSTRUME", "Seestar S50", "Camera model"),
        card_float("FOCALLEN", 250.0, "Focal length of telescope in mm"),
        card_float("XPIXSZ", 2.9, "pixel size in microns (with binning)"),
        card_float("YPIXSZ", 2.9, "pixel size in microns (with binning)"),
    ];
    if let Some(f) = &sky.filter {
        cards.push(card_str("FILTER", f, "Filter used when taking image"));
    }
    if let Some(o) = &sky.object {
        cards.push(card_str("OBJECT", o, "Name of the object of interest"));
    }
    if let Some(p) = &sky.pose {
        // pixel (x, y), zero-based and top row first (the order the data is written in), is FITS pixel (x + 1, y + 1); the center is the reference pixel.
        let wcs = wcs_of(p, rgb.width, rgb.height);
        cards.extend([
            card_str("CTYPE1", "RA---TAN", "WCS projection type for this axis"),
            card_str("CTYPE2", "DEC--TAN", "WCS projection type for this axis"),
            card_float("CRVAL1", p.ra_deg, "RA of the reference pixel, degrees"),
            card_float("CRVAL2", p.dec_deg, "Dec of the reference pixel, degrees"),
            card_float("CRPIX1", wcs.crpix.0, "reference pixel, axis 1"),
            card_float("CRPIX2", wcs.crpix.1, "reference pixel, axis 2"),
            card_float("CD1_1", wcs.cd[0], "degrees per pixel"),
            card_float("CD1_2", wcs.cd[1], "degrees per pixel"),
            card_float("CD2_1", wcs.cd[2], "degrees per pixel"),
            card_float("CD2_2", wcs.cd[3], "degrees per pixel"),
            card_int("IMAGEW", rgb.width as i64, "image width, pixels"),
            card_int("IMAGEH", rgb.height as i64, "image height, pixels"),
        ]);
        // No distortion is fitted, but stock's annotation (the app's Mark button) refuses a file without these terms (220).
        for p in ["A", "B", "AP", "BP"] {
            cards.push(card_int(&format!("{p}_ORDER"), 2, "distortion polynomial order"));
            for term in ["0_0", "0_1", "0_2", "1_0", "1_1", "2_0"] {
                cards.push(card_float(&format!("{p}_{term}"), 0.0, "no distortion"));
            }
        }
    }
    let mut out = Vec::new();
    for c in &cards {
        out.extend_from_slice(format!("{c:<80}").as_bytes());
    }
    out.extend_from_slice(format!("{:<80}", "END").as_bytes());
    out.resize(out.len().div_ceil(2880) * 2880, b' ');
    for plane in &rgb.planes {
        for &v in plane {
            // A missing pixel (NaN) is 0; the rest are rounded and clamped to the unsigned range.
            let u = if v.is_nan() { 0 } else { v.round().clamp(0.0, 65535.0) as i32 };
            out.extend_from_slice(&((u - 32768) as i16).to_be_bytes());
        }
    }
    out.resize(out.len().div_ceil(2880) * 2880, 0);
    out
}

fn card_bool(key: &str, v: bool, comment: &str) -> String {
    format!("{key:<8}= {:>20} / {comment}", if v { "T" } else { "F" })
}

/// The plate solution of a `width` by `height` picture at `pose`, in `register::pixel_to_sky`'s convention: xi = -s (u cos r - v sin r),
/// eta = -s (u sin r + v cos r), v pointing down, the center the reference pixel.
pub fn wcs_of(pose: &Pose, width: usize, height: usize) -> Wcs {
    let (s, r) = (pose.scale_arcsec_per_px / 3600.0, pose.roll_deg.to_radians());
    Wcs {
        width,
        height,
        ra_deg: pose.ra_deg,
        dec_deg: pose.dec_deg,
        crpix: ((width as f64 + 1.0) / 2.0, (height as f64 + 1.0) / 2.0),
        cd: [-s * r.cos(), s * r.sin(), -s * r.sin(), -s * r.cos()],
    }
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

fn card_str(key: &str, v: &str, comment: &str) -> String {
    // a FITS card is 80 printable ASCII characters: other characters in the value become `_`, an apostrophe is doubled, and the value (then
    // the comment) is cut to fit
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
pub fn write_new(path: &Path, bytes: &[u8]) -> Result<(), StackError> {
    write_new_with(path, bytes, <std::fs::File as std::io::Write>::write_all)
}

fn write_new_with(path: &Path, bytes: &[u8], write: impl FnOnce(&mut std::fs::File, &[u8]) -> std::io::Result<()>) -> Result<(), StackError> {
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            StackError::Exists
        } else {
            StackError::WriteFailed
        }
    })?;
    write(&mut f, bytes).map_err(|_| {
        drop(f);
        let _ = std::fs::remove_file(path);
        StackError::WriteFailed
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::register::Pose;

    fn rgb() -> Rgb {
        let mut r = Rgb { width: 4, height: 3, planes: [vec![0.0; 12], vec![0.0; 12], vec![0.0; 12]] };
        r.planes[0][0] = 40000.0;
        r.planes[1][5] = 1234.4;
        r.planes[2][11] = 70000.0; // above the range
        r.planes[2][0] = f32::NAN; // a missing pixel
        r
    }

    fn meta() -> Meta {
        Meta { exposure_s: 10.0, gain: 80, stack_count: 7 }
    }

    fn header(bytes: &[u8]) -> Vec<String> {
        bytes.chunks(80).map(|c| String::from_utf8_lossy(c).trim_end().to_string()).take_while(|c| c != "END").collect()
    }

    fn card<'a>(cards: &'a [String], key: &str) -> Option<&'a str> {
        cards.iter().find(|c| c.starts_with(&format!("{key:<8}="))).map(|c| c[10..].split('/').next().unwrap().trim())
    }

    fn data_start(bytes: &[u8]) -> usize {
        let end = bytes.chunks(80).position(|c| c.starts_with(b"END")).unwrap();
        ((end + 1) * 80).div_ceil(2880) * 2880
    }

    #[test]
    fn header_is_stocks_stack_shape() {
        let h = header(&to_bytes(&rgb(), &meta()));
        assert_eq!(card(&h, "NAXIS"), Some("3"));
        assert_eq!(card(&h, "NAXIS1"), Some("4"));
        assert_eq!(card(&h, "NAXIS2"), Some("3"));
        assert_eq!(card(&h, "NAXIS3"), Some("3"));
        assert_eq!(card(&h, "BITPIX"), Some("16"));
        assert_eq!(card(&h, "BZERO"), Some("32768"));
        assert_eq!(card(&h, "STACKCNT"), Some("7"));
        assert_eq!(card(&h, "GAIN"), Some("80"));
        assert_eq!(card(&h, "TOTALEXP").map(|v| v.parse::<f64>().unwrap()), Some(70.0));
        assert_eq!(card(&h, "EXPTIME").map(|v| v.parse::<f64>().unwrap()), Some(10.0));
        assert_eq!(card(&h, "IMAGETYP"), Some("'Light   '"));
        assert!(card(&h, "BAYERPAT").is_none(), "a stacked RGB frame has no Bayer pattern");
    }

    fn sky() -> Sky {
        Sky { pose: Some(Pose { ra_deg: 83.8, dec_deg: -5.4, roll_deg: 31.0, scale_arcsec_per_px: 2.4 }), object: Some("M42".into()), filter: Some("LP".into()) }
    }

    fn num(h: &[String], key: &str) -> f64 {
        card(h, key).unwrap_or_else(|| panic!("{key} missing")).parse().unwrap()
    }

    #[test]
    fn a_stack_with_a_pose_carries_the_plate_solution_that_places_every_pixel_where_registration_does() {
        let bytes = to_bytes_with(&rgb(), &meta(), &sky());
        let h = header(&bytes);
        assert_eq!((card(&h, "CTYPE1"), card(&h, "CTYPE2")), (Some("'RA---TAN'"), Some("'DEC--TAN'")));
        let pose = sky().pose.unwrap();
        // the data is written top row first, so the FITS pixel of the frame's zero-based pixel (x, y) is (x + 1, y + 1)
        for (x, y) in [(0.0, 0.0), (3.0, 0.0), (1.5, 1.0), (3.0, 2.0)] {
            let (dx, dy) = (x + 1.0 - num(&h, "CRPIX1"), y + 1.0 - num(&h, "CRPIX2"));
            let xi = (num(&h, "CD1_1") * dx + num(&h, "CD1_2") * dy).to_radians();
            let eta = (num(&h, "CD2_1") * dx + num(&h, "CD2_2") * dy).to_radians();
            let (ra0, dec0) = (num(&h, "CRVAL1").to_radians(), num(&h, "CRVAL2").to_radians());
            let rho = xi.hypot(eta);
            let c = rho.atan();
            let (ra, dec) = if rho == 0.0 {
                (ra0, dec0) // the center pixel
            } else {
                ((ra0 + (xi * c.sin()).atan2(rho * dec0.cos() * c.cos() - eta * dec0.sin() * c.sin())), (c.cos() * dec0.sin() + eta * c.sin() * dec0.cos() / rho).asin())
            };
            let (want_ra, want_dec) = crate::register::pixel_to_sky(&pose, 4, 3, x, y);
            assert!((ra - want_ra).abs() < 1e-9 && (dec - want_dec).abs() < 1e-9, "pixel ({x}, {y}): {ra} {dec} against {want_ra} {want_dec}");
        }
        assert_eq!((num(&h, "IMAGEW"), num(&h, "IMAGEH")), (4.0, 3.0));
    }

    #[test]
    fn a_plate_solution_carries_the_zero_distortion_terms_stock_needs_to_label_the_picture() {
        let h = header(&to_bytes_with(&rgb(), &meta(), &sky()));
        for p in ["A", "B", "AP", "BP"] {
            assert_eq!(num(&h, &format!("{p}_ORDER")), 2.0);
            for term in ["0_0", "0_1", "0_2", "1_0", "1_1", "2_0"] {
                assert_eq!(num(&h, &format!("{p}_{term}")), 0.0, "{p}_{term}");
            }
        }
        assert!(card(&header(&to_bytes(&rgb(), &meta())), "A_ORDER").is_none(), "no pose, no distortion terms");
    }

    #[test]
    fn an_object_name_with_an_apostrophe_or_beyond_ascii_still_makes_a_valid_80_column_card() {
        let sky = Sky { object: Some("Barnard's Galaxy \u{2013} a very long name of sixty-odd characters for the card".into()), ..sky() };
        let bytes = to_bytes_with(&rgb(), &meta(), &sky);
        assert!(bytes[..data_start(&bytes)].chunks(80).all(|c| c.len() == 80 && c.iter().all(|b| (0x20..0x7f).contains(b))), "every card is 80 printable ASCII bytes");
        let h = header(&bytes);
        let object = h.iter().find(|c| c.starts_with("OBJECT  =")).unwrap();
        assert!(object.starts_with("OBJECT  = 'Barnard''s Galaxy _ a very"), "{object}");
        assert!(card(&h, "FILTER").is_some() && card(&h, "CTYPE1").is_some(), "the cards after it are still in place");
    }

    #[test]
    fn a_stack_names_its_filter_object_and_instrument_as_stocks_does_and_still_has_no_site_or_position_cards() {
        let h = header(&to_bytes_with(&rgb(), &meta(), &sky()));
        assert_eq!(card(&h, "FILTER"), Some("'LP      '"));
        assert_eq!(card(&h, "OBJECT"), Some("'M42     '"));
        assert_eq!(card(&h, "INSTRUME"), Some("'Seestar S50'"));
        assert_eq!(num(&h, "EXPOSURE"), 10.0);
        assert_eq!((num(&h, "FOCALLEN"), num(&h, "XPIXSZ"), num(&h, "YPIXSZ")), (250.0, 2.9, 2.9));
        for key in ["SITELAT", "SITELONG", "RA", "DEC", "DATE-OBS", "TELESCOP"] {
            assert!(card(&h, key).is_none(), "{key} present");
        }
    }

    #[test]
    fn a_stack_with_no_pose_has_no_plate_solution() {
        let h = header(&to_bytes(&rgb(), &meta()));
        for key in ["CTYPE1", "CRVAL1", "CD1_1", "OBJECT", "FILTER"] {
            assert!(card(&h, key).is_none(), "{key} present");
        }
    }

    #[test]
    fn no_position_or_site_cards() {
        let h = header(&to_bytes(&rgb(), &meta()));
        for key in ["SITELAT", "SITELONG", "RA", "DEC", "DATE-OBS", "TELESCOP"] {
            assert!(card(&h, key).is_none(), "{key} present");
        }
    }

    #[test]
    fn pixels_are_planes_in_order_rounded_clamped_and_missing_is_zero() {
        let bytes = to_bytes(&rgb(), &meta());
        assert_eq!(bytes.len() % 2880, 0);
        let s = data_start(&bytes);
        let at = |plane: usize, i: usize| {
            let o = s + (plane * 12 + i) * 2;
            i16::from_be_bytes([bytes[o], bytes[o + 1]]) as i32 + 32768
        };
        assert_eq!(at(0, 0), 40000);
        assert_eq!(at(1, 5), 1234);
        assert_eq!(at(2, 11), 65535, "clamped");
        assert_eq!(at(2, 0), 0, "missing");
        assert_eq!(at(1, 0), 0);
    }

    #[test]
    fn write_new_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("freestar-imaging-fits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.fit");
        write_new(&p, b"first").unwrap();
        assert_eq!(write_new(&p, b"second"), Err(StackError::Exists));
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
        assert_eq!(write_new_with(&p, b"0123456789", half), Err(StackError::WriteFailed));
        assert!(!p.exists(), "a partial file was left under the final name");
        write_new(&p, b"0123456789").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"0123456789");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
