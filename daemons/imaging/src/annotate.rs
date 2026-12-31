// SPDX-License-Identifier: GPL-3.0-or-later
//! Labeling a saved picture (the album's Mark button): the bright stars and catalog objects that fall inside it, from the plate solution in its header (design
//! `2026-12-31-annotate-design.md`).
use freestar_solver::annotate::catalog;
use serde_json::{json, Value};

/// Bright stars with a name (`data/stars.csv`, from HYG, CC BY-SA 4.0; see `data/HYG-LICENSE.md`).
const STARS: &str = include_str!("../../solver/data/stars.csv");

/// Where a picture's pixels are on the sky: a gnomonic projection about the reference pixel `crpix` (FITS, from 1), with the CD matrix in degrees per pixel.
pub struct Wcs {
    pub width: usize,
    pub height: usize,
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub crpix: (f64, f64),
    /// `CD1_1`, `CD1_2`, `CD2_1`, `CD2_2`.
    pub cd: [f64; 4],
}

/// The reply of `get_annotate_result` for a file that starts with `head`, or `None` without a plate solution.
pub fn annotate(head: &[u8]) -> Option<Value> {
    let (cards, _) = crate::mosaic::cards(head)?;
    let number = |key: &str| cards.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.parse::<f64>().ok()).filter(|v| v.is_finite());
    label(&Wcs {
        width: number("NAXIS1")? as usize,
        height: number("NAXIS2")? as usize,
        ra_deg: number("CRVAL1")?,
        dec_deg: number("CRVAL2")?,
        crpix: (number("CRPIX1")?, number("CRPIX2")?),
        cd: [number("CD1_1")?, number("CD1_2")?, number("CD2_1")?, number("CD2_2")?],
    })
}

/// The picture's size and the bright stars and catalog objects whose center is inside it. The CD matrix is used as it is (either parity, any reference
/// pixel); SIP distortion is not.
pub fn label(wcs: &Wcs) -> Option<Value> {
    let (width, height) = (wcs.width as f64, wcs.height as f64);
    let (ra0, dec0) = (wcs.ra_deg.to_radians(), wcs.dec_deg.to_radians());
    let (crpix1, crpix2) = wcs.crpix;
    let [a, b, c, d] = wcs.cd;
    let det = a * d - b * c;
    if det == 0.0 {
        return None;
    }
    let scale_deg = det.abs().sqrt();
    // Where a place on the sky (J2000, degrees) falls in the picture, if it does.
    let (s0, c0) = dec0.sin_cos();
    let inside = |ra_deg: f64, dec_deg: f64| {
        let (sd, cd) = dec_deg.to_radians().sin_cos();
        let (sa, ca) = (ra_deg.to_radians() - ra0).sin_cos();
        let toward = s0 * sd + c0 * cd * ca;
        // far objects project onto the picture from behind
        if toward < 0.5 {
            return None;
        }
        let (xi, eta) = ((cd * sa / toward).to_degrees(), ((c0 * sd - s0 * cd * ca) / toward).to_degrees());
        // FITS pixels count from 1, the reply's from 0
        let (x, y) = (crpix1 + (d * xi - b * eta) / det - 1.0, crpix2 + (a * eta - c * xi) / det - 1.0);
        ((0.0..width).contains(&x) && (0.0..height).contains(&y)).then_some((x, y))
    };
    // bright stars first, as stock lists them
    let stars = STARS.lines().skip(1).filter_map(|line| {
        let mut f = line.split(';');
        let (proper, designation) = (f.next()?, f.next()?);
        let (ra, dec): (f64, f64) = (f.next()?.parse().ok()?, f.next()?.parse().ok()?);
        let (x, y) = inside(ra, dec)?;
        let names: Vec<&str> = [proper, designation].into_iter().filter(|n| !n.is_empty()).collect();
        Some(json!({"type": "star", "name": names[0], "names": names, "pixelx": x, "pixely": y, "ra_dec_j2000": [ra, dec]}))
    });
    let deep_sky = catalog().iter().filter_map(|o| {
        let (x, y) = inside(o.ra_deg, o.dec_deg)?;
        let mut names = vec![spaced(&o.name)];
        names.extend(o.common_names.iter().cloned());
        names.extend(o.messier.map(|m| format!("M {m}")));
        let radius = o.major_arcmin.unwrap_or(0.0) / 120.0 / scale_deg;
        Some(json!({"type": "ngc", "names": names, "pixelx": x, "pixely": y, "radius": radius, "ra_dec_j2000": [o.ra_deg, o.dec_deg]}))
    });
    let annotations: Vec<Value> = stars.chain(deep_sky).collect();
    Some(json!({"image_size": [wcs.width, wcs.height], "annotations": annotations, "wide_cam": false}))
}

/// `NGC0224` as `NGC 224`.
fn spaced(name: &str) -> String {
    let at = name.find(|c: char| c.is_ascii_digit()).unwrap_or(name.len());
    let (letters, rest) = name.split_at(at);
    format!("{letters} {}", rest.trim_start_matches('0'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: f64 = 2.39 / 3600.0;

    /// A 1080 x 1920 header centered on M81, north up; `east` is the sign of CD1_1.
    fn header(east: f64) -> Vec<u8> {
        let mut h = String::new();
        for (k, v) in [
            ("NAXIS1", "1080".to_string()),
            ("NAXIS2", "1920".to_string()),
            ("CTYPE1", "'RA---TAN'".to_string()),
            ("CRVAL1", "148.8882".to_string()),
            ("CRVAL2", "69.0653".to_string()),
            ("CRPIX1", "540.5".to_string()),
            ("CRPIX2", "960.5".to_string()),
            ("CD1_1", (east * S).to_string()),
            ("CD1_2", "0.0".to_string()),
            ("CD2_1", "0.0".to_string()),
            ("CD2_2", (-S).to_string()),
        ] {
            h += &format!("{:<80}", format!("{k:<8}= {v}"));
        }
        h += &format!("{:<80}", "END");
        let mut out = h.into_bytes();
        out.resize(2880, b' ');
        out
    }

    fn named<'a>(r: &'a Value, name: &str) -> Option<&'a Value> {
        r["annotations"].as_array().unwrap().iter().find(|a| a["names"][0] == name)
    }

    fn at(a: &Value) -> (f64, f64) {
        (a["pixelx"].as_f64().unwrap(), a["pixely"].as_f64().unwrap())
    }

    #[test]
    fn m81_and_m82_are_labeled_where_they_are_with_stocks_members() {
        let r = annotate(&header(-1.0)).unwrap();
        assert_eq!(r["image_size"], json!([1080, 1920]));
        assert_eq!(r["wide_cam"], json!(false));
        let m81 = named(&r, "NGC 3031").expect("M81");
        assert_eq!(m81["type"], "ngc");
        assert_eq!(m81["names"], json!(["NGC 3031", "Bode's Galaxy", "M 81"]));
        let (x, y) = at(m81);
        assert!((x - 539.5).abs() < 3.0 && (y - 959.5).abs() < 3.0, "{x} {y}");
        // half of 21.63 arcminutes at 2.39 arcseconds per pixel
        assert!((m81["radius"].as_f64().unwrap() - 271.5).abs() < 1.0);
        assert!((m81["ra_dec_j2000"][0].as_f64().unwrap() - 148.888).abs() < 0.01);
        // M82 is 37 arcminutes north: near the top, which is where north is in this picture
        let (_, y82) = at(named(&r, "NGC 3034").expect("M82"));
        assert!((0.0..100.0).contains(&y82), "{y82}");
        assert!(named(&r, "NGC 224").is_none(), "M31 is not in this field");
    }

    #[test]
    fn a_mirrored_solution_puts_an_object_on_the_mirrored_side() {
        let (a, b) = (annotate(&header(-1.0)).unwrap(), annotate(&header(1.0)).unwrap());
        let (xa, ya) = at(named(&a, "NGC 3034").unwrap());
        let (xb, yb) = at(named(&b, "NGC 3034").unwrap());
        assert!((xa + xb - 1079.0).abs() < 0.01 && (ya - yb).abs() < 0.01, "{xa} {xb}");
    }

    #[test]
    fn a_header_without_a_plate_solution_gives_nothing() {
        let mut h = header(-1.0);
        let i = h.windows(5).position(|w| w == b"CD1_1").unwrap();
        h[i] = b'X';
        assert_eq!(annotate(&h), None);
        assert_eq!(annotate(b"not a fits file"), None);
    }

    #[test]
    fn named_stars_in_the_field_come_first_with_stocks_members() {
        // Hatysa (iota Orionis) at the center
        let h = String::from_utf8(header(-1.0)).unwrap().replace("148.8882", "83.8583 ").replace("69.0653", "-5.9099");
        let r = annotate(h.as_bytes()).unwrap();
        let first = &r["annotations"][0];
        assert_eq!((&first["type"], &first["name"]), (&json!("star"), &json!("Hatysa")));
        assert_eq!(first["names"], json!(["Hatysa", "ι Ori / 44 Ori"]));
        assert!(first.get("radius").is_none());
        let (x, y) = at(first);
        assert!((x - 539.5).abs() < 3.0 && (y - 959.5).abs() < 3.0, "{x} {y}");
        assert!(named(&r, "NGC 1980").is_some(), "deep-sky objects are still listed");
    }

    #[test]
    fn a_star_with_no_proper_name_is_named_by_its_designation() {
        let h = String::from_utf8(header(-1.0)).unwrap().replace("148.8882", "83.8465 ").replace("69.0653", "-4.8384");
        let r = annotate(h.as_bytes()).unwrap();
        let star = named(&r, "42 Ori").expect("42 Ori");
        assert_eq!((&star["name"], &star["names"]), (&json!("42 Ori"), &json!(["42 Ori"])));
    }

    #[test]
    fn a_catalog_name_reads_as_stock_writes_it() {
        assert_eq!(spaced("NGC0224"), "NGC 224");
        assert_eq!(spaced("IC0080 NED01"), "IC 80 NED01");
        assert_eq!(spaced("Mel022"), "Mel 22");
    }
}
