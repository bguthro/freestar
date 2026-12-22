// SPDX-License-Identifier: GPL-3.0-or-later
//! The mosaic compositor (design `2026-12-21-mosaic-design.md`): joins the stacks of the centers of a mosaic, each with its plate solution, onto one canvas.
//! Every tile is mapped to the canvas by the tangent-plane maps of the two poses (the same maps registration uses), resampled bilinearly and averaged where
//! tiles overlap, with the weight fading toward a tile's edge so no seam shows.
use crate::debayer::Rgb;
use crate::fits::Meta;
use crate::register::{pixel_to_sky, sky_to_pixel, Pose};

/// A canvas above this many pixels is binned by a whole number so that it fits (the unit has little memory).
pub const MAX_CANVAS_PIXELS: usize = 10_000_000;
/// A tile's weight rises to 1 over this many pixels from its edge.
const RAMP: f64 = 60.0;

/// What the cards of a stack file say.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    pub width: usize,
    pub height: usize,
    pub pose: Pose,
    pub meta: Meta,
}

fn cards(bytes: &[u8]) -> Option<(Vec<(String, String)>, usize)> {
    let mut out = Vec::new();
    for (i, c) in bytes.chunks(80).enumerate() {
        if c.len() < 80 {
            return None;
        }
        let key = String::from_utf8_lossy(&c[..8]).trim().to_owned();
        if key == "END" {
            return Some((out, ((i + 1) * 80).div_ceil(2880) * 2880));
        }
        if &c[8..10] == b"= " {
            let value = String::from_utf8_lossy(&c[10..]);
            let value = value.split('/').next().unwrap_or("").trim().trim_matches('\'').trim().to_owned();
            out.push((key, value));
        }
    }
    None
}

fn find<'a>(cards: &'a [(String, String)], key: &str) -> Option<&'a str> {
    cards.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn number(cards: &[(String, String)], key: &str) -> Option<f64> {
    find(cards, key)?.parse().ok()
}

/// The header of a stack file written by `fits::to_bytes_with` with a pose, or `None` if it is anything else (no plate solution, another shape).
pub fn read_header(bytes: &[u8]) -> Option<Header> {
    let (c, _) = cards(bytes)?;
    if number(&c, "BITPIX")? != 16.0 || number(&c, "NAXIS")? != 3.0 || number(&c, "NAXIS3")? != 3.0 || find(&c, "CTYPE1")? != "RA---TAN" {
        return None;
    }
    let (cd11, cd12) = (number(&c, "CD1_1")?, number(&c, "CD1_2")?);
    let pose = Pose {
        ra_deg: number(&c, "CRVAL1")?,
        dec_deg: number(&c, "CRVAL2")?,
        // the writer's convention: CD1_1 = -s cos r, CD1_2 = s sin r
        roll_deg: cd12.atan2(-cd11).to_degrees(),
        scale_arcsec_per_px: cd11.hypot(cd12) * 3600.0,
    };
    Some(Header {
        width: number(&c, "NAXIS1")? as usize,
        height: number(&c, "NAXIS2")? as usize,
        pose,
        meta: Meta { exposure_s: number(&c, "EXPTIME").unwrap_or(0.0), gain: number(&c, "GAIN").unwrap_or(0.0) as u32, stack_count: number(&c, "STACKCNT").unwrap_or(1.0) as u32 },
    })
}

/// The header and the three planes of a stack file.
pub fn read_stack(bytes: &[u8]) -> Option<(Header, Rgb)> {
    let h = read_header(bytes)?;
    let (_, start) = cards(bytes)?;
    let n = h.width * h.height;
    let data = bytes.get(start..start + n * 6)?;
    let plane = |k: usize| -> Vec<f32> { data[k * n * 2..(k + 1) * n * 2].chunks_exact(2).map(|b| (i16::from_be_bytes([b[0], b[1]]) as i32 + 32768) as f32).collect() };
    let rgb = Rgb { width: h.width, height: h.height, planes: [plane(0), plane(1), plane(2)] };
    Some((h, rgb))
}

/// A tile: a stack and where it points.
pub struct Tile {
    pub rgb: Rgb,
    pub pose: Pose,
    pub meta: Meta,
}

/// The canvas pose and size (pixels of the binned canvas) that holds every tile's footprint, north up.
fn canvas_for(tiles: &[(usize, usize, Pose)], max_pixels: usize) -> (Pose, usize, usize) {
    // the tangent point: the mean direction of the tile centers
    let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
    for (_, _, p) in tiles {
        let (ra, dec) = (p.ra_deg.to_radians(), p.dec_deg.to_radians());
        x += dec.cos() * ra.cos();
        y += dec.cos() * ra.sin();
        z += dec.sin();
    }
    let scale = tiles.iter().map(|t| t.2.scale_arcsec_per_px).sum::<f64>() / tiles.len() as f64;
    let mut pose = Pose { ra_deg: y.atan2(x).to_degrees().rem_euclid(360.0), dec_deg: z.atan2(x.hypot(y)).to_degrees(), roll_deg: 0.0, scale_arcsec_per_px: scale };
    let extent = |pose: &Pose| {
        let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for (w, h, p) in tiles {
            for (cx, cy) in [(0.0, 0.0), (*w as f64 - 1.0, 0.0), (0.0, *h as f64 - 1.0), (*w as f64 - 1.0, *h as f64 - 1.0)] {
                let (ra, dec) = pixel_to_sky(p, *w, *h, cx, cy);
                // a 1 by 1 frame has its center pixel at offset (0, 0): the offset from the tangent point
                let (u, v) = sky_to_pixel(pose, 1, 1, ra, dec);
                (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
            }
        }
        (u0, u1, v0, v1)
    };
    // center the tangent point on the footprint, then measure again
    for _ in 0..2 {
        let (u0, u1, v0, v1) = extent(&pose);
        let (ra, dec) = pixel_to_sky(&pose, 1, 1, (u0 + u1) / 2.0, (v0 + v1) / 2.0);
        pose.ra_deg = ra.to_degrees().rem_euclid(360.0);
        pose.dec_deg = dec.to_degrees();
    }
    let (u0, u1, v0, v1) = extent(&pose);
    let (w, h) = ((u1 - u0).ceil() as usize + 2, (v1 - v0).ceil() as usize + 2);
    let bin = (((w * h) as f64 / max_pixels as f64).sqrt().ceil() as usize).max(1);
    pose.scale_arcsec_per_px *= bin as f64;
    (pose, w.div_ceil(bin), h.div_ceil(bin))
}

/// The canvas of `tiles`, and its pose. A pixel no tile reaches is 0. `max_pixels` bounds the canvas (binned by a whole number above it).
pub fn compose(tiles: &[Tile], max_pixels: usize) -> Option<(Rgb, Pose)> {
    let shapes: Vec<(usize, usize, Pose)> = tiles.iter().map(|t| (t.rgb.width, t.rgb.height, t.pose)).collect();
    if shapes.is_empty() {
        return None;
    }
    let (canvas, cw, ch) = canvas_for(&shapes, max_pixels);
    let mut sum = [vec![0f32; cw * ch], vec![0f32; cw * ch], vec![0f32; cw * ch]];
    let mut weight = vec![0f32; cw * ch];
    for t in tiles {
        add_tile(t, &canvas, cw, ch, &mut sum, &mut weight);
    }
    let mut out = Rgb { width: cw, height: ch, planes: [vec![0.0; cw * ch], vec![0.0; cw * ch], vec![0.0; cw * ch]] };
    for i in 0..cw * ch {
        if weight[i] > 0.0 {
            for (o, s) in out.planes.iter_mut().zip(&sum) {
                o[i] = s[i] / weight[i];
            }
        }
    }
    Some((out, canvas))
}

fn add_tile(t: &Tile, canvas: &Pose, cw: usize, ch: usize, sum: &mut [Vec<f32>; 3], weight: &mut [f32]) {
    let (w, h) = (t.rgb.width, t.rgb.height);
    // canvas pixel -> tile pixel, exact at the tile's center and fitted to it by a step along each axis (over a tile the curvature is far under a pixel)
    let map = |x: f64, y: f64| {
        let (ra, dec) = pixel_to_sky(canvas, cw, ch, x, y);
        sky_to_pixel(&t.pose, w, h, ra, dec)
    };
    let (cx, cy) = sky_to_pixel(canvas, cw, ch, t.pose.ra_deg.to_radians(), t.pose.dec_deg.to_radians());
    let step = 100.0;
    let (p0, px, py) = (map(cx, cy), map(cx + step, cy), map(cx, cy + step));
    let (a, d) = ((px.0 - p0.0) / step, (px.1 - p0.1) / step);
    let (b, e) = ((py.0 - p0.0) / step, (py.1 - p0.1) / step);
    let (c, f) = (p0.0 - a * cx - b * cy, p0.1 - d * cx - e * cy);
    // the canvas pixels the tile can reach: its corners mapped onto the canvas
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for (px, py) in [(0.0, 0.0), (w as f64 - 1.0, 0.0), (0.0, h as f64 - 1.0), (w as f64 - 1.0, h as f64 - 1.0)] {
        let (ra, dec) = pixel_to_sky(&t.pose, w, h, px, py);
        let (x, y) = sky_to_pixel(canvas, cw, ch, ra, dec);
        (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
    }
    let (xs, xe) = ((x0.floor() - 1.0).max(0.0) as usize, ((x1.ceil() + 1.0).max(0.0) as usize).min(cw - 1));
    let (ys, ye) = ((y0.floor() - 1.0).max(0.0) as usize, ((y1.ceil() + 1.0).max(0.0) as usize).min(ch - 1));
    for y in ys..=ye {
        for x in xs..=xe {
            let (tx, ty) = (a * x as f64 + b * y as f64 + c, d * x as f64 + e * y as f64 + f);
            if tx < 0.0 || ty < 0.0 || tx > w as f64 - 1.0 || ty > h as f64 - 1.0 {
                continue;
            }
            let (ix, iy) = ((tx.floor() as usize).min(w - 2), (ty.floor() as usize).min(h - 2));
            let (fx, fy) = ((tx - ix as f64) as f32, (ty - iy as f64) as f32);
            let at = |k: usize, xx: usize, yy: usize| t.rgb.planes[k][yy * w + xx];
            // a missing pixel (0 in every plane, as a warp leaves at a stack's border) is not data
            let missing = |xx: usize, yy: usize| (0..3).all(|k| at(k, xx, yy) == 0.0);
            if missing(ix, iy) || missing(ix + 1, iy) || missing(ix, iy + 1) || missing(ix + 1, iy + 1) {
                continue;
            }
            let edge = tx.min(w as f64 - 1.0 - tx).min(ty).min(h as f64 - 1.0 - ty);
            let wt = ((edge + 1.0) / RAMP).min(1.0) as f32;
            let i = y * cw + x;
            for (k, s) in sum.iter_mut().enumerate() {
                let v = at(k, ix, iy) * (1.0 - fx) * (1.0 - fy) + at(k, ix + 1, iy) * fx * (1.0 - fy) + at(k, ix, iy + 1) * (1.0 - fx) * fy + at(k, ix + 1, iy + 1) * fx * fy;
                s[i] += v * wt;
            }
            weight[i] += wt;
        }
    }
}

/// The canvas as the picture stretch takes it: a pixel no tile reached (0 in every plane) is missing, so the sky's median sets the stretch, not the empty margin's.
fn picture(canvas: &Rgb) -> freestar_image_filer::imaging::Image {
    let n = canvas.width * canvas.height;
    let mut data = Vec::with_capacity(3 * n);
    for plane in &canvas.planes {
        data.extend((0..n).map(|i| if canvas.planes.iter().all(|p| p[i] == 0.0) { f32::NAN } else { plane[i] }));
    }
    freestar_image_filer::imaging::Image { width: canvas.width as u32, height: canvas.height as u32, planes: 3, data }
}

/// Composes the newest stack of each `MyWorks/<name>_tile_<n>` folder under `album` and saves it as
/// `MyWorks/<name>_mosaic/Stacked_<frames>_<name>_mosaic_<exposure>s_<filter>_<stamp>.fit` (with the pictures beside it). Returns that name, relative to `album`.
pub fn compose_album(album: &std::path::Path, name: &str) -> Result<String, String> {
    use crate::fits::{to_bytes_with, write_new, Sky};
    let works = album.join("MyWorks");
    let prefix = format!("{name}_tile_");
    let mut tiles = Vec::new();
    let mut filter = String::new();
    let mut stamp = String::new();
    let mut dirs: Vec<_> = std::fs::read_dir(&works).map_err(|e| format!("no album: {e}"))?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&prefix)).collect();
    dirs.sort_by_key(|e| e.file_name());
    for d in dirs {
        let newest = std::fs::read_dir(d.path())
            .map_err(|e| e.to_string())?
            .flatten()
            .filter(|f| {
                let n = f.file_name().to_string_lossy().into_owned();
                n.starts_with("Stacked_") && n.ends_with(".fit")
            })
            .max_by_key(|f| f.metadata().and_then(|m| m.modified()).ok());
        let Some(file) = newest else { continue };
        let bytes = std::fs::read(file.path()).map_err(|e| e.to_string())?;
        // a file that is not a plate-solved stack is skipped (the compose says how many it used)
        let Some((h, rgb)) = read_stack(&bytes) else { continue };
        if filter.is_empty() {
            // the filter and the first stamp are the last two fields of the name: Stacked_<n>_<target>_<exposure>s_<filter>_<stamp>.fit
            let stem = file.file_name().to_string_lossy().trim_end_matches(".fit").to_owned();
            let mut f = stem.rsplit('_');
            stamp = f.next().unwrap_or("").to_owned();
            filter = f.next().unwrap_or("").to_owned();
        }
        tiles.push(Tile { rgb, pose: h.pose, meta: h.meta });
    }
    if tiles.is_empty() {
        return Err(format!("no stacked tiles for {name}"));
    }
    let (canvas, pose) = compose(&tiles, MAX_CANVAS_PIXELS).ok_or("nothing to compose")?;
    let frames: u32 = tiles.iter().map(|t| t.meta.stack_count).sum();
    let meta = Meta { exposure_s: tiles[0].meta.exposure_s, gain: tiles[0].meta.gain, stack_count: frames };
    let fits = to_bytes_with(&canvas, &meta, &Sky { pose: Some(pose), object: Some(format!("{name}_mosaic")), filter: Some(filter.clone()).filter(|f| !f.is_empty()) });
    let dir = works.join(format!("{name}_mosaic"));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = format!("Stacked_{frames}_{name}_mosaic_{:.1}s_{filter}_{stamp}.fit", meta.exposure_s);
    write_new(&dir.join(&file), &fits).map_err(|e| format!("could not write the mosaic: {e:?}"))?;
    crate::stackd::write_pictures_of(&dir.join(&file), &picture(&canvas));
    Ok(format!("MyWorks/{name}_mosaic/{file}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fits::{to_bytes_with, Sky};

    /// A smooth made-up sky: a value for each (ra, dec) in radians, slow enough that bilinear sampling and a pixel of error show up as a few counts.
    fn sky(ra: f64, dec: f64) -> f64 {
        20000.0 + 8000.0 * ((ra - 2.0) * 200.0).sin() * ((dec - 0.3) * 200.0).cos()
    }

    fn render(pose: &Pose, w: usize, h: usize) -> Rgb {
        let mut planes = [vec![0f32; w * h], vec![0f32; w * h], vec![0f32; w * h]];
        for y in 0..h {
            for x in 0..w {
                let (ra, dec) = pixel_to_sky(pose, w, h, x as f64, y as f64);
                for (k, p) in planes.iter_mut().enumerate() {
                    p[y * w + x] = (sky(ra, dec) + 1000.0 * k as f64) as f32;
                }
            }
        }
        Rgb { width: w, height: h, planes }
    }

    fn pose(ra: f64, dec: f64, roll: f64) -> Pose {
        Pose { ra_deg: ra, dec_deg: dec, roll_deg: roll, scale_arcsec_per_px: 2.39 }
    }

    fn meta() -> Meta {
        Meta { exposure_s: 10.0, gain: 80, stack_count: 4 }
    }

    // 2 radians is 114.6 degrees; the field is 0.16 by 0.27 degrees
    fn tiles() -> Vec<Tile> {
        let (w, h) = (240, 400);
        [pose(114.59, 17.2, 0.0), pose(114.67, 17.32, 25.0)].iter().map(|p| Tile { rgb: render(p, w, h), pose: *p, meta: meta() }).collect()
    }

    #[test]
    fn every_canvas_pixel_a_tile_reaches_shows_the_sky_that_is_there() {
        let (canvas, cp) = compose(&tiles(), MAX_CANVAS_PIXELS).unwrap();
        let (w, h) = (canvas.width, canvas.height);
        assert!(w > 240 && h > 400, "the canvas is larger than one tile: {w} x {h}");
        let (mut seen, mut worst) = (0, 0f64);
        for y in 2..h - 2 {
            for x in 2..w - 2 {
                let v = canvas.planes[0][y * w + x] as f64;
                if v == 0.0 {
                    continue;
                }
                let (ra, dec) = pixel_to_sky(&cp, w, h, x as f64, y as f64);
                worst = worst.max((v - sky(ra, dec)).abs());
                seen += 1;
            }
        }
        assert!(seen > 150_000, "{seen}");
        assert!(worst < 60.0, "worst error {worst} counts (a pixel of misplacement is about 18)");
    }

    #[test]
    fn the_overlap_is_covered_by_both_tiles_and_the_corners_by_neither() {
        let (canvas, _) = compose(&tiles(), MAX_CANVAS_PIXELS).unwrap();
        let (w, h) = (canvas.width, canvas.height);
        let empty = canvas.planes[0].iter().filter(|v| **v == 0.0).count();
        assert!(empty > 0 && empty < w * h / 2, "some canvas is empty ({empty} of {})", w * h);
        // the four canvas corners lie outside a footprint that is a turned rectangle
        assert!([0, w - 1, (h - 1) * w, h * w - 1].iter().any(|&i| canvas.planes[0][i] == 0.0));
    }

    #[test]
    fn a_big_canvas_is_binned_to_fit_and_still_shows_the_sky() {
        let (canvas, cp) = compose(&tiles(), 100_000).unwrap();
        assert!(canvas.width * canvas.height <= 100_000);
        assert!(cp.scale_arcsec_per_px > 2.39 * 1.9, "binned: {}", cp.scale_arcsec_per_px);
        let (w, h) = (canvas.width, canvas.height);
        let mut worst = 0f64;
        for y in 2..h - 2 {
            for x in 2..w - 2 {
                let v = canvas.planes[0][y * w + x] as f64;
                if v != 0.0 {
                    let (ra, dec) = pixel_to_sky(&cp, w, h, x as f64, y as f64);
                    worst = worst.max((v - sky(ra, dec)).abs());
                }
            }
        }
        assert!(worst < 120.0, "{worst}");
    }

    #[test]
    fn a_written_stack_reads_back_with_its_pose_and_pixels() {
        let p = pose(114.59, 17.2, 31.0);
        let rgb = render(&p, 60, 80);
        let bytes = to_bytes_with(&rgb, &meta(), &Sky { pose: Some(p), object: None, filter: None });
        let (h, back) = read_stack(&bytes).unwrap();
        assert_eq!((h.width, h.height), (60, 80));
        assert!((h.pose.ra_deg - p.ra_deg).abs() < 1e-6 && (h.pose.dec_deg - p.dec_deg).abs() < 1e-6);
        assert!((h.pose.roll_deg - 31.0).abs() < 1e-4 && (h.pose.scale_arcsec_per_px - 2.39).abs() < 1e-6, "{:?}", h.pose);
        assert_eq!((h.meta.stack_count, h.meta.gain), (4, 80));
        assert!((back.planes[1][1234] - rgb.planes[1][1234]).abs() <= 1.0);
    }

    #[test]
    fn a_stack_with_no_plate_solution_is_not_a_tile() {
        let bytes = crate::fits::to_bytes(&render(&pose(114.0, 17.0, 0.0), 20, 20), &meta());
        assert!(read_stack(&bytes).is_none());
    }

    #[test]
    fn a_border_a_warp_left_empty_is_not_data() {
        let mut ts = tiles();
        // blank a 20 pixel border of the first tile as a stack's warp does
        let (w, h) = (ts[0].rgb.width, ts[0].rgb.height);
        for k in 0..3 {
            for y in 0..h {
                for x in 0..w {
                    if x < 20 || y < 20 || x >= w - 20 || y >= h - 20 {
                        ts[0].rgb.planes[k][y * w + x] = 0.0;
                    }
                }
            }
        }
        let (canvas, cp) = compose(&ts, MAX_CANVAS_PIXELS).unwrap();
        let (cw, ch) = (canvas.width, canvas.height);
        for y in 2..ch - 2 {
            for x in 2..cw - 2 {
                let v = canvas.planes[0][y * cw + x] as f64;
                if v != 0.0 {
                    let (ra, dec) = pixel_to_sky(&cp, cw, ch, x as f64, y as f64);
                    assert!((v - sky(ra, dec)).abs() < 60.0, "a blank border leaked into the canvas at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn an_album_of_tiles_becomes_one_saved_mosaic() {
        let dir = std::env::temp_dir().join(format!("freestar-mosaic-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let works = dir.join("MyWorks");
        for (i, t) in tiles().iter().enumerate() {
            let d = works.join(format!("Sky_tile_{i}"));
            std::fs::create_dir_all(&d).unwrap();
            let bytes = to_bytes_with(&t.rgb, &t.meta, &Sky { pose: Some(t.pose), object: None, filter: Some("IRCUT".into()) });
            std::fs::write(d.join(format!("Stacked_4_Sky_tile_{i}_10.0s_IRCUT_20261221-230000.fit")), &bytes).unwrap();
        }
        // another target's tiles and a tile folder with no stack in it are left out
        std::fs::create_dir_all(works.join("Other_tile_0")).unwrap();
        std::fs::create_dir_all(works.join("Sky_tile_9")).unwrap();
        let saved = compose_album(&dir, "Sky").unwrap();
        assert!(saved.starts_with("MyWorks/Sky_mosaic/Stacked_8_Sky_mosaic_10.0s_IRCUT_") && saved.ends_with(".fit"), "{saved}");
        let (h, _) = read_stack(&std::fs::read(dir.join(&saved)).unwrap()).unwrap();
        assert!(h.width > 240 && h.height > 400);
        assert_eq!(h.meta.stack_count, 8, "the frames of every tile");
        assert!(compose_album(&dir, "Nothing").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_picture_of_a_canvas_is_stretched_by_the_sky_not_the_empty_margin() {
        let (canvas, _) = compose(&tiles(), MAX_CANVAS_PIXELS).unwrap();
        let n = canvas.width * canvas.height;
        assert!(canvas.planes[0].iter().filter(|v| **v == 0.0).count() > n / 5, "a large empty margin");
        let shown = freestar_image_filer::imaging::stretch(&picture(&canvas)).unwrap();
        let mut sky: Vec<u8> = (0..n).filter(|&i| canvas.planes[0][i] != 0.0).map(|i| shown[i]).collect();
        sky.sort_unstable();
        // the stretch puts the sky median at a tenth of full scale; counting the margin as sky would turn the picture white or black
        assert!((15..=45).contains(&sky[sky.len() / 2]), "median {}", sky[sky.len() / 2]);
        assert!((0..n).filter(|&i| canvas.planes[0][i] == 0.0).all(|i| shown[i] == 0), "the margin stays black");
    }
}
