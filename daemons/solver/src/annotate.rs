// SPDX-License-Identifier: GPL-3.0-or-later
//! Naming the catalog objects in a solved field, from OpenNGC (`data/openngc.csv`, CC BY-SA 4.0; see
//! `data/OPENNGC-LICENSE.md`).

use std::sync::OnceLock;

use serde::Serialize;

use crate::extract::to_original;
use crate::tiles::angular_sep_deg;

/// OpenNGC's `NGC.csv`, embedded.
pub const OPENNGC_CSV: &str = include_str!("../data/openngc.csv");

/// One catalog object.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Object {
    /// OpenNGC's name, such as `NGC6514` or `IC0434`.
    pub name: String,
    /// OpenNGC's type code, such as `G`, `OCl`, `Neb` or `Dup`.
    pub kind: String,
    pub ra_deg: f64,
    pub dec_deg: f64,
    /// Major axis, arcminutes.
    pub major_arcmin: Option<f64>,
    /// Messier number.
    pub messier: Option<u32>,
    pub common_names: Vec<String>,
}

/// An object placed in the frame, in original pixels (x right, y down, pixel centers at integers).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Placed {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub x: f64,
    pub y: f64,
}

/// Parses OpenNGC's `NGC.csv` (`;`-separated, with a header naming `Name`, `Type`, `RA` as `HH:MM:SS.ss` and `Dec`
/// as `±DD:MM:SS.s`). Rows without usable coordinates are skipped, and so are `Dup` rows (an object's second name); so is everything if the header lacks a column.
pub fn load_catalog(csv: &str) -> Vec<Object> {
    let mut lines = csv.lines();
    let Some(header) = lines.next() else { return Vec::new() };
    let col = |want: &str| header.split(';').position(|h| h.trim() == want);
    let (Some(name), Some(kind), Some(ra), Some(dec)) = (col("Name"), col("Type"), col("RA"), col("Dec")) else {
        return Vec::new();
    };
    let (major, messier, common) = (col("MajAx"), col("M"), col("Common names"));
    lines
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(';').collect();
            let field = |i: usize| fields.get(i).map(|f| f.trim()).unwrap_or("");
            Some(Object {
                name: field(name).to_string(),
                kind: field(kind).to_string(),
                ra_deg: parse_ra(field(ra))?,
                dec_deg: parse_dec(field(dec))?,
                major_arcmin: major.and_then(|i| field(i).parse().ok()),
                messier: messier.and_then(|i| field(i).parse().ok()),
                common_names: common.map(|i| field(i).split(',').filter(|n| !n.is_empty()).map(str::to_string).collect()).unwrap_or_default(),
            })
        })
        .filter(|o| !o.name.is_empty() && o.kind != "Dup")
        .collect()
}

/// The embedded catalog, parsed once.
pub fn catalog() -> &'static [Object] {
    static CATALOG: OnceLock<Vec<Object>> = OnceLock::new();
    CATALOG.get_or_init(|| load_catalog(OPENNGC_CSV))
}

/// The objects within `radius_deg` of `(ra_deg, dec_deg)`.
pub fn near(objects: &[Object], ra_deg: f64, dec_deg: f64, radius_deg: f64) -> Vec<&Object> {
    objects.iter().filter(|o| angular_sep_deg(ra_deg, dec_deg, o.ra_deg, o.dec_deg) <= radius_deg).collect()
}

/// Right ascension `HH:MM:SS.ss` in degrees.
pub fn parse_ra(s: &str) -> Option<f64> {
    let (sign, h) = sexagesimal(s)?;
    (sign > 0.0 && h < 24.0).then_some(h * 15.0)
}

/// Declination `±DD:MM:SS.s` in degrees.
pub fn parse_dec(s: &str) -> Option<f64> {
    let (sign, d) = sexagesimal(s)?;
    (d <= 90.0).then_some(sign * d)
}

/// `[±]A:B:C` as its sign and the unsigned value `A + B/60 + C/3600`; minutes and seconds below 60.
fn sexagesimal(s: &str) -> Option<(f64, f64)> {
    let s = s.trim();
    let (sign, rest) = match s.as_bytes().first()? {
        b'-' => (-1.0, &s[1..]),
        b'+' => (1.0, &s[1..]),
        _ => (1.0, s),
    };
    let mut parts = rest.split(':');
    let mut next = || -> Option<f64> {
        let p = parts.next()?;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return None;
        }
        p.parse().ok()
    };
    let (a, b, c) = (next()?, next()?, next()?);
    if parts.next().is_some() || b >= 60.0 || c >= 60.0 {
        return None;
    }
    Some((sign, a + b / 60.0 + c / 3600.0))
}

/// The objects tetra3 placed inside the frame. `target_y`/`target_x` are tetra3's results for `objects`, in order,
/// in binned edge-convention pixels (`None` outside the binned plane); they are converted to original pixels and kept
/// only when inside `0 .. width` × `0 .. height`.
pub fn place(
    objects: &[&Object],
    target_y: &[Option<f64>],
    target_x: &[Option<f64>],
    width: usize,
    height: usize,
) -> Vec<Placed> {
    objects
        .iter()
        .zip(target_y.iter().zip(target_x))
        .filter_map(|(o, (&y, &x))| {
            let (x, y) = (to_original(x?), to_original(y?));
            let inside = (0.0..width as f64).contains(&x) && (0.0..height as f64).contains(&y);
            inside.then(|| Placed {
                name: o.name.clone(),
                kind: o.kind.clone(),
                ra_deg: o.ra_deg,
                dec_deg: o.dec_deg,
                x,
                y,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(name: &str, ra: f64, dec: f64) -> Object {
        Object { name: name.into(), kind: "G".into(), ra_deg: ra, dec_deg: dec, ..Default::default() }
    }

    #[test]
    fn parses_sexagesimal() {
        assert!((parse_ra("18:02:42.0").unwrap() - 270.675).abs() < 1e-5);
        assert!((parse_dec("-22:58:18").unwrap() - -22.97167).abs() < 1e-5);
        assert!((parse_dec("+41:16:08.6").unwrap() - (41.0 + 16.0 / 60.0 + 8.6 / 3600.0)).abs() < 1e-9);
        // A negative declination with zero degrees keeps its sign.
        assert!((parse_dec("-00:30:00").unwrap() - -0.5).abs() < 1e-12);
        assert_eq!(parse_ra(""), None);
        assert_eq!(parse_ra("25:00:00"), None);
        assert_eq!(parse_dec("12:30"), None);
        assert_eq!(parse_dec("+91:00:00"), None);
    }

    #[test]
    fn skips_rows_without_coordinates() {
        let csv = "Name;Type;RA;Dec;Const\n\
                   NGC6514;Neb;18:02:42.11;-22:58:18.8;Sgr\n\
                   IC1064;NonEx;;;\n\
                   IC9999;G;12:00:00.00;;Vir\n\
                   NGC0224;G;00:42:44.35;+41:16:08.6;And\n";
        let objects = load_catalog(csv);
        let names: Vec<&str> = objects.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["NGC6514", "NGC0224"]);
        assert_eq!(objects[0].kind, "Neb");
        assert!((objects[0].ra_deg - (18.0 + 2.0 / 60.0 + 42.11 / 3600.0) * 15.0).abs() < 1e-9);
    }

    #[test]
    fn duplicate_rows_are_dropped() {
        // OpenNGC lists an object under a second name as a `Dup` row (IC0011 is NGC0281); naming both would
        // report one object twice.
        let csv = "Name;Type;RA;Dec\nNGC0281;Neb;00:52:59.35;+56:37:18.8\nIC0011;Dup;00:52:59.35;+56:37:18.8\n";
        let names: Vec<String> = load_catalog(csv).into_iter().map(|o| o.name).collect();
        assert_eq!(names, ["NGC0281"]);
    }

    #[test]
    fn columns_are_found_by_header() {
        let csv = "Dec;Name;RA;Type\n-22:58:18.8;NGC6514;18:02:42.11;Neb\n";
        let objects = load_catalog(csv);
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].name, "NGC6514");
        assert_eq!(objects[0].kind, "Neb");
    }

    #[test]
    fn embedded_catalog_parses() {
        // OpenNGC v20260501 has 13,969 rows, 651 of them `Dup`; a handful have no coordinates.
        let n = catalog().len();
        assert!(n > 13_250 && n < 13_318, "{n}");
    }

    #[test]
    fn near_filters_by_radius() {
        let found: Vec<&str> = near(catalog(), 270.6, -23.0, 1.0).iter().map(|o| o.name.as_str()).collect();
        assert!(found.contains(&"NGC6514"), "{found:?}");
        assert!(!found.contains(&"NGC0224"));
        // Across RA 0/360.
        let objects = [obj("A", 359.9, 0.0), obj("B", 0.1, 0.0), obj("C", 1.0, 0.0)];
        let found: Vec<&str> = near(&objects, 0.0, 0.0, 0.5).iter().map(|o| o.name.as_str()).collect();
        assert_eq!(found, ["A", "B"]);
    }

    #[test]
    fn place_converts_and_keeps_inside() {
        let objects = [obj("A", 1.0, 2.0), obj("B", 3.0, 4.0), obj("C", 5.0, 6.0), obj("D", 7.0, 8.0)];
        let refs: Vec<&Object> = objects.iter().collect();
        // Binned edge convention: the binned plane is 540 × 960; original x = 2 (x_edge - 0.5) + 0.5.
        let ty = [Some(480.0), None, Some(0.1), Some(959.9)];
        let tx = [Some(270.0), Some(10.0), Some(0.1), Some(539.9)];
        let placed = place(&refs, &ty, &tx, 1080, 1920);
        let names: Vec<&str> = placed.iter().map(|p| p.name.as_str()).collect();
        // B has no position; C lands at -0.3 (outside 0..1080); D at 1079.3 / 1919.3 (inside).
        assert_eq!(names, ["A", "D"]);
        assert!((placed[0].x - 539.5).abs() < 1e-9 && (placed[0].y - 959.5).abs() < 1e-9, "{:?}", placed[0]);
        assert!((placed[1].x - 1079.3).abs() < 1e-9 && (placed[1].y - 1919.3).abs() < 1e-9, "{:?}", placed[1]);
        assert_eq!(placed[0].kind, "G");
        assert_eq!((placed[0].ra_deg, placed[0].dec_deg), (1.0, 2.0));
    }

    #[test]
    fn placed_json_shape() {
        let p = Placed { name: "NGC6514".into(), kind: "Neb".into(), ra_deg: 1.0, dec_deg: 2.0, x: 3.0, y: 4.0 };
        let v: serde_json::Value = serde_json::to_value(&p).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["dec_deg", "name", "ra_deg", "type", "x", "y"]);
    }
}
