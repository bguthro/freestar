// SPDX-License-Identifier: GPL-3.0-or-later
//! The tile index (`tiles.json` in the tile directory) and the field-of-view estimate used to pick a tile.

use std::path::Path;

use serde::Deserialize;

use crate::fits::Header;

/// Field width used when the header lacks a usable `FOCALLEN` or `XPIXSZ` (the S50's 1080 px short side).
pub const FALLBACK_FIELD_WIDTH_DEG: f64 = 0.71;

/// The only index format version this build reads.
pub const INDEX_VERSION: u32 = 1;

/// `tiles.json`: the catalogue tiles and what they were built for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TileIndex {
    pub version: u32,
    pub catalog: String,
    pub mag_limit: f64,
    pub fov_min_deg: f64,
    pub fov_max_deg: f64,
    pub tiles: Vec<Tile>,
}

/// One tile: a cone of sky and the database file that covers it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Tile {
    pub id: String,
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub radius_deg: f64,
    pub file: String,
}

/// Why the tile index could not be used.
#[derive(Debug, Clone, PartialEq)]
pub enum TileError {
    /// The index file could not be read; carries the system's message.
    Io(String),
    /// The file was read but is not a valid index; carries what was wrong.
    Parse(String),
    /// A valid index of a version this build does not read; carries the version found.
    UnsupportedVersion(u64),
}

impl std::fmt::Display for TileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TileError::Io(e) => write!(f, "tile index read failed: {e}"),
            TileError::Parse(e) => write!(f, "tile index is not valid: {e}"),
            TileError::UnsupportedVersion(v) => {
                write!(f, "tile index version {v} is not supported (expected {INDEX_VERSION})")
            }
        }
    }
}

impl std::error::Error for TileError {}

/// Reads `dir/tiles.json`.
pub fn load_index(dir: &Path) -> Result<TileIndex, TileError> {
    let text = std::fs::read_to_string(dir.join("tiles.json")).map_err(|e| TileError::Io(e.to_string()))?;
    parse_index(&text)
}

/// Checks `version` before the rest, so a newer format is reported as a version mismatch, not a parse error.
fn parse_index(text: &str) -> Result<TileIndex, TileError> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| TileError::Parse(e.to_string()))?;
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| TileError::Parse("missing or invalid `version`".into()))?;
    if version != u64::from(INDEX_VERSION) {
        return Err(TileError::UnsupportedVersion(version));
    }
    serde_json::from_value(value).map_err(|e| TileError::Parse(e.to_string()))
}

impl TileIndex {
    /// The tile with the nearest centre whose cone holds the whole field, or `None`.
    /// A non-finite input matches nothing, and neither does a negative field radius.
    pub fn choose(&self, ra_deg: f64, dec_deg: f64, field_radius_deg: f64) -> Option<&Tile> {
        if field_radius_deg < 0.0 {
            return None;
        }
        self.tiles
            .iter()
            .map(|t| (angular_sep_deg(ra_deg, dec_deg, t.ra_deg, t.dec_deg), t))
            .filter(|(sep, t)| *sep + field_radius_deg <= t.radius_deg)
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
            .map(|(_, t)| t)
    }
}

/// The field's width in degrees across `width_px` pixels.
/// `width_px * pixel_um / focal_mm * 206.264806 / 3600`; [`FALLBACK_FIELD_WIDTH_DEG`] when either key is
/// missing, not finite or not positive.
pub fn field_width_deg(header: &Header, width_px: usize) -> f64 {
    let usable = |v: Option<f64>| v.filter(|x| x.is_finite() && *x > 0.0);
    match (usable(header.pixel_um), usable(header.focal_mm)) {
        (Some(pixel_um), Some(focal_mm)) => width_px as f64 * pixel_um / focal_mm * 206.264_806 / 3600.0,
        _ => FALLBACK_FIELD_WIDTH_DEG,
    }
}

/// Great-circle separation in degrees (haversine).
pub fn angular_sep_deg(ra1: f64, dec1: f64, ra2: f64, dec2: f64) -> f64 {
    let (dec1, dec2) = (dec1.to_radians(), dec2.to_radians());
    let half_ddec = (dec2 - dec1) / 2.0;
    let half_dra = (ra2 - ra1).to_radians() / 2.0;
    let h = half_ddec.sin().powi(2) + dec1.cos() * dec2.cos() * half_dra.sin().powi(2);
    2.0 * h.sqrt().clamp(0.0, 1.0).asin().to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(id: &str, ra: f64, dec: f64, r: f64) -> Tile {
        Tile { id: id.into(), ra_deg: ra, dec_deg: dec, radius_deg: r, file: format!("{id}.npz") }
    }

    fn index(tiles: Vec<Tile>) -> TileIndex {
        TileIndex {
            version: 1,
            catalog: "Gaia DR3".into(),
            mag_limit: 12.0,
            fov_min_deg: 0.6,
            fov_max_deg: 1.4,
            tiles,
        }
    }

    #[test]
    fn chooses_nearest_containing_tile() {
        let idx = index(vec![tile("a", 270.0, -24.0, 6.5), tile("b", 280.0, -24.0, 6.5)]);
        assert_eq!(idx.choose(271.0, -24.0, 0.75).map(|t| t.id.as_str()), Some("a"));
        // Order does not matter.
        let idx = index(vec![tile("b", 280.0, -24.0, 6.5), tile("a", 270.0, -24.0, 6.5)]);
        assert_eq!(idx.choose(271.0, -24.0, 0.75).map(|t| t.id.as_str()), Some("a"));
    }

    #[test]
    fn rejects_tile_not_containing_field() {
        let idx = index(vec![tile("a", 0.0, 0.0, 6.5)]);
        // 6.0 deg away: 6.0 + 0.75 > 6.5.
        assert_eq!(idx.choose(0.0, 6.0, 0.75), None);
        assert_eq!(index(vec![]).choose(0.0, 0.0, 0.75), None);
    }

    #[test]
    fn wraps_ra() {
        let idx = index(vec![tile("a", 359.5, 10.0, 6.5)]);
        assert_eq!(idx.choose(0.3, 10.0, 0.75).map(|t| t.id.as_str()), Some("a"));
    }

    #[test]
    fn origin_is_a_valid_position() {
        let idx = index(vec![tile("o", 0.0, 0.0, 6.5)]);
        assert_eq!(idx.choose(0.5, 0.5, 0.75).map(|t| t.id.as_str()), Some("o"));
    }

    #[test]
    fn non_finite_hint_matches_nothing() {
        let idx = index(vec![tile("o", 0.0, 0.0, 6.5)]);
        assert_eq!(idx.choose(f64::NAN, 0.0, 0.75), None);
        assert_eq!(idx.choose(0.0, f64::NAN, 0.75), None);
        assert_eq!(idx.choose(0.0, 0.0, f64::NAN), None);
    }

    #[test]
    fn angular_sep_known_values() {
        assert!((angular_sep_deg(0.0, 0.0, 0.0, 0.0)).abs() < 1e-12);
        assert!((angular_sep_deg(0.0, 0.0, 90.0, 0.0) - 90.0).abs() < 1e-9);
        assert!((angular_sep_deg(10.0, 89.0, 190.0, 89.0) - 2.0).abs() < 1e-9);
        assert!((angular_sep_deg(359.5, 0.0, 0.3, 0.0) - 0.8).abs() < 1e-9);
    }

    #[test]
    fn field_width_from_header() {
        let h = Header { focal_mm: Some(250.0), pixel_um: Some(2.9), ..Default::default() };
        let w = field_width_deg(&h, 1080);
        assert!((w - 0.7178).abs() < 0.001, "{w}");
    }

    #[test]
    fn field_width_fallback() {
        let h = Header { pixel_um: Some(2.9), ..Default::default() };
        assert_eq!(field_width_deg(&h, 1080), FALLBACK_FIELD_WIDTH_DEG);
        let h = Header { focal_mm: Some(250.0), ..Default::default() };
        assert_eq!(field_width_deg(&h, 1080), FALLBACK_FIELD_WIDTH_DEG);
        let h = Header { focal_mm: Some(0.0), pixel_um: Some(2.9), ..Default::default() };
        assert_eq!(field_width_deg(&h, 1080), FALLBACK_FIELD_WIDTH_DEG);
        let h = Header { focal_mm: Some(250.0), pixel_um: Some(-2.9), ..Default::default() };
        assert_eq!(field_width_deg(&h, 1080), FALLBACK_FIELD_WIDTH_DEG);
        let h = Header { focal_mm: Some(f64::NAN), pixel_um: Some(2.9), ..Default::default() };
        assert_eq!(field_width_deg(&h, 1080), FALLBACK_FIELD_WIDTH_DEG);
    }

    const GOOD: &str = r#"{"version": 1, "catalog": "Gaia DR3", "mag_limit": 12.0, "fov_min_deg": 0.6,
        "fov_max_deg": 1.4, "tiles": [{"id": "n8-0123", "ra_deg": 270.0, "dec_deg": -24.6,
        "radius_deg": 6.5, "file": "n8-0123.npz"}]}"#;

    #[test]
    fn parses_good_index() {
        let idx = parse_index(GOOD).unwrap();
        assert_eq!(idx.version, 1);
        assert_eq!(idx.catalog, "Gaia DR3");
        assert_eq!(idx.mag_limit, 12.0);
        assert_eq!(idx.fov_min_deg, 0.6);
        assert_eq!(idx.fov_max_deg, 1.4);
        assert_eq!(idx.tiles, vec![Tile {
            id: "n8-0123".into(),
            ra_deg: 270.0,
            dec_deg: -24.6,
            radius_deg: 6.5,
            file: "n8-0123.npz".into(),
        }]);
    }

    #[test]
    fn a_negative_field_radius_matches_no_tile() {
        let idx = parse_index(GOOD).unwrap();
        let t = &idx.tiles[0];
        assert!(idx.choose(t.ra_deg, t.dec_deg, 0.5).is_some());
        // a tile's radius plus a negative radius would otherwise admit a field far outside the cone
        assert!(idx.choose(t.ra_deg, t.dec_deg + t.radius_deg + 3.0, -5.0).is_none());
    }

    #[test]
    fn a_field_exactly_filling_the_cone_is_chosen() {
        let idx = parse_index(GOOD).unwrap();
        let t = &idx.tiles[0];
        assert!(idx.choose(t.ra_deg, t.dec_deg, t.radius_deg).is_some());
        assert!(idx.choose(t.ra_deg, t.dec_deg, t.radius_deg + 1e-9).is_none());
    }

    #[test]
    fn bad_index_is_an_error() {
        let v2 = GOOD.replace("\"version\": 1", "\"version\": 2");
        assert_eq!(parse_index(&v2), Err(TileError::UnsupportedVersion(2)));
        let huge = GOOD.replace("\"version\": 1", "\"version\": 5000000000");
        assert_eq!(parse_index(&huge), Err(TileError::UnsupportedVersion(5_000_000_000)));
        let no_tiles = r#"{"version": 1, "catalog": "Gaia DR3", "mag_limit": 12.0, "fov_min_deg": 0.6, "fov_max_deg": 1.4}"#;
        assert!(matches!(parse_index(no_tiles), Err(TileError::Parse(_))));
        assert!(matches!(parse_index("not json"), Err(TileError::Parse(_))));
    }

    #[test]
    fn load_index_reads_tiles_json() {
        let dir = std::env::temp_dir().join(format!("freestar-tiles-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tiles.json"), GOOD).unwrap();
        let idx = load_index(&dir).unwrap();
        assert_eq!(idx.tiles.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(matches!(load_index(&dir), Err(TileError::Io(_))));
    }
}
