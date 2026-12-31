// SPDX-License-Identifier: GPL-3.0-or-later
//! The mosaic compositor (design `2026-12-21-mosaic-design.md`): joins the stacks of the centers of a mosaic, each with its plate solution, onto one canvas.
//! Every tile is mapped to the canvas by the tangent-plane maps of the two poses (the same maps registration uses), resampled bilinearly and averaged where
//! tiles overlap, with the weight fading toward a tile's edge so no seam shows.
use crate::debayer::Rgb;
use crate::fits::Meta;
use freestar_solver::extract::Detections;
use crate::register::{pixel_to_sky, refine, sky_to_pixel, Pose, Transform};

/// A canvas above this many pixels is binned by a whole number so that it fits (the unit has little memory).
pub const MAX_CANVAS_PIXELS: usize = 10_000_000;
/// A tile's weight rises to 1 over this many pixels from where its data ends: the file's edge, or the border a warp left empty.
const RAMP: f64 = 60.0;
/// How many stars of each tile the alignment takes.
const TILE_STARS: usize = 200;
/// Two tiles' stars this close (tile pixels) are one star.
const SAME_STAR_PX: f64 = 8.0;

/// What the cards of a stack file say.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    pub width: usize,
    pub height: usize,
    pub pose: Pose,
    pub meta: Meta,
}

pub(crate) fn cards(bytes: &[u8]) -> Option<(Vec<(String, String)>, usize)> {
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
    let (width, height) = (number(&c, "NAXIS1")?, number(&c, "NAXIS2")?);
    if !(2.0..=20_000.0).contains(&width) || !(2.0..=20_000.0).contains(&height) {
        return None;
    }
    let pose = Pose {
        ra_deg: number(&c, "CRVAL1")?,
        dec_deg: number(&c, "CRVAL2")?,
        // the writer's convention: CD1_1 = -s cos r, CD1_2 = s sin r
        roll_deg: cd12.atan2(-cd11).to_degrees(),
        scale_arcsec_per_px: cd11.hypot(cd12) * 3600.0,
    };
    if ![pose.ra_deg, pose.dec_deg, pose.roll_deg, pose.scale_arcsec_per_px].iter().all(|v| v.is_finite()) || pose.scale_arcsec_per_px <= 0.0 {
        return None;
    }
    Some(Header {
        width: width as usize,
        height: height as usize,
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
fn canvas_for(tiles: &[(usize, usize, Pose)], max_pixels: usize) -> Option<(Pose, usize, usize)> {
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
    let (wf, hf) = ((u1 - u0).ceil() + 2.0, (v1 - v0).ceil() + 2.0);
    // footprints that are not on one patch of sky (a bad pose) would ask for a canvas of no use
    if !(wf.is_finite() && hf.is_finite()) || wf > 100_000.0 || hf > 100_000.0 {
        return None;
    }
    let (w, h) = (wf as usize, hf as usize);
    let bin = ((wf * hf / max_pixels as f64).sqrt().ceil() as usize).max(1);
    pose.scale_arcsec_per_px *= bin as f64;
    Some((pose, w.div_ceil(bin), h.div_ceil(bin)))
}

/// The canvas being built: tiles are added one at a time, so only one need be in memory.
pub struct Canvas {
    pose: Pose,
    width: usize,
    height: usize,
    sum: [Vec<f32>; 3],
    weight: Vec<f32>,
}

impl Canvas {
    /// The canvas for tiles of these (width, height, pose) shapes; `max_pixels` bounds it (binned by a whole number above it). `None` for no tile or footprints that make no sense together.
    pub fn new(shapes: &[(usize, usize, Pose)], max_pixels: usize) -> Option<Canvas> {
        if shapes.is_empty() {
            return None;
        }
        let (pose, width, height) = canvas_for(shapes, max_pixels)?;
        let n = width * height;
        Some(Canvas { pose, width, height, sum: [vec![0.0; n], vec![0.0; n], vec![0.0; n]], weight: vec![0.0; n] })
    }

    pub fn add(&mut self, tile: &Tile) {
        add_tile(tile, &self.pose, self.width, self.height, &mut self.sum, &mut self.weight);
    }

    /// The mean of the tiles at each pixel (0 where none reached), in place, and the canvas pose.
    pub fn finish(self) -> (Rgb, Pose) {
        let Canvas { pose, width, height, mut sum, weight } = self;
        for plane in &mut sum {
            for (v, w) in plane.iter_mut().zip(&weight) {
                *v = if *w > 0.0 { *v / *w } else { 0.0 };
            }
        }
        (Rgb { width, height, planes: sum }, pose)
    }
}

/// The canvas of `tiles`, and its pose. A pixel no tile reaches is 0. `max_pixels` bounds the canvas (binned by a whole number above it).
pub fn compose(tiles: &[Tile], max_pixels: usize) -> Option<(Rgb, Pose)> {
    let shapes: Vec<(usize, usize, Pose)> = tiles.iter().map(|t| (t.rgb.width, t.rgb.height, t.pose)).collect();
    let mut canvas = Canvas::new(&shapes, max_pixels)?;
    for t in tiles {
        canvas.add(t);
    }
    Some(canvas.finish())
}

/// Each pixel's distance (steps in any of 8 directions, at most 255) from the nearest one with no data, 0 on such a pixel.
fn from_missing(rgb: &Rgb) -> Vec<u8> {
    let (w, h) = (rgb.width, rgb.height);
    let mut d: Vec<u8> = (0..w * h).map(|i| if rgb.planes.iter().all(|p| p[i] == 0.0) { 0 } else { u8::MAX }).collect();
    // one pass from the top left and one from the bottom right, each taking the four neighbors already done
    for backward in [false, true] {
        for n in 0..w * h {
            let i = if backward { w * h - 1 - n } else { n };
            // in the backward pass the picture is read as turned half round
            let (x, y) = (n % w, n / w);
            let at = |dx: usize, dy: usize| {
                let j = (y - dy) * w + x + dx - 1;
                d[if backward { w * h - 1 - j } else { j }]
            };
            let mut near = u8::MAX;
            if x > 0 {
                near = near.min(at(0, 0));
            }
            if y > 0 {
                near = near.min(at(1, 1));
                if x > 0 {
                    near = near.min(at(0, 1));
                }
                if x + 1 < w {
                    near = near.min(at(2, 1));
                }
            }
            d[i] = d[i].min(near.saturating_add(1));
        }
    }
    d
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
    let data_from = from_missing(&t.rgb);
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
            let wt = ((edge + 1.0).min(f64::from(data_from[iy * w + ix])) / RAMP).min(1.0) as f32;
            let i = y * cw + x;
            for (k, s) in sum.iter_mut().enumerate() {
                let v = at(k, ix, iy) * (1.0 - fx) * (1.0 - fy) + at(k, ix + 1, iy) * fx * (1.0 - fy) + at(k, ix, iy + 1) * (1.0 - fx) * fy + at(k, ix + 1, iy + 1) * fx * fy;
                s[i] += v * wt;
            }
            weight[i] += wt;
        }
    }
}

/// The median of each plane over the pixels that hold data (every ninth, which is plenty for a median of millions).
pub(crate) fn medians(rgb: &Rgb) -> [f32; 3] {
    let n = rgb.width * rgb.height;
    // one thread a plane, and the middle value picked out rather than the plane sorted: a stack runs this on every frame
    std::thread::scope(|scope| {
        rgb.planes
            .each_ref()
            .map(|plane| {
                scope.spawn(move || {
                    let mut v: Vec<f32> = (0..n).step_by(9).filter(|&i| plane[i].is_finite() && rgb.planes.iter().any(|p| p[i] != 0.0)).map(|i| plane[i]).collect();
                    let mid = v.len() / 2;
                    if v.is_empty() { 0.0 } else { *v.select_nth_unstable_by(mid, f32::total_cmp).1 }
                })
            })
            .map(|t| t.join().unwrap_or(0.0))
    })
}

/// Shifts each plane so its median is `target`'s (haze lifts one tile's background above its neighbor's and shows as a step where they meet); a pixel
/// with no data stays missing, and a data pixel never goes to 0.
pub(crate) fn level(rgb: &mut Rgb, target: [f32; 3]) {
    let now = medians(rgb);
    let n = rgb.width * rgb.height;
    let has: Vec<bool> = (0..n).map(|i| rgb.planes.iter().any(|p| p[i] != 0.0)).collect();
    let has = &has;
    std::thread::scope(|scope| {
        for (k, plane) in rgb.planes.iter_mut().enumerate() {
            let shift = target[k] - now[k];
            scope.spawn(move || {
                for (v, h) in plane.iter_mut().zip(has) {
                    // a warped frame marks what it does not cover with NaN, which `max` would turn into 1
                    if *h && v.is_finite() {
                        *v = (*v + shift).max(1.0);
                    }
                }
            });
        }
    });
}

/// A tile saved this long before the run began still counts: the unit's clock may be set while it runs.
const CLOCK_SLACK: std::time::Duration = std::time::Duration::from_secs(60);
/// Tiles further than this from the middle one are of another run and are left out, degrees.
const NEAR_DEG: f64 = 5.0;

fn unit(p: &Pose) -> [f64; 3] {
    let (ra, dec) = (p.ra_deg.to_radians(), p.dec_deg.to_radians());
    [dec.cos() * ra.cos(), dec.cos() * ra.sin(), dec.sin()]
}

fn separation_deg(a: &Pose, b: &Pose) -> f64 {
    let (u, v) = (unit(a), unit(b));
    (u[0] * v[0] + u[1] * v[1] + u[2] * v[2]).clamp(-1.0, 1.0).acos().to_degrees()
}

/// Which poses are within `NEAR_DEG` of the most central one (the one with the least total separation from the others).
fn near_the_middle(poses: &[Pose]) -> Vec<bool> {
    let total = |p: &Pose| poses.iter().map(|q| separation_deg(p, q)).sum::<f64>();
    let Some(middle) = poses.iter().min_by(|a, b| total(a).total_cmp(&total(b))) else { return vec![] };
    poses.iter().map(|p| separation_deg(middle, p) <= NEAR_DEG).collect()
}

/// The stars of a tile in its own pixels, from its green plane.
fn tile_stars(rgb: &Rgb) -> Vec<(f64, f64)> {
    let (w, g) = (rgb.width, &rgb.planes[1]);
    let plane = ndarray::Array2::from_shape_fn((rgb.height / 2, w / 2), |(y, x)| {
        let i = 2 * y * w + 2 * x;
        (g[i] + g[i + 1] + g[i + w] + g[i + w + 1]) / 4.0
    });
    Detections::from_plane(plane, TILE_STARS).stars(TILE_STARS).iter().map(|s| (s.x, s.y)).collect()
}

/// Adds a placed tile's stars to the canvas's (radians), leaving out those already there.
fn remember(placed: &mut Vec<(f64, f64)>, pose: &Pose, width: usize, height: usize, stars: &[(f64, f64)]) {
    let near = (SAME_STAR_PX * pose.scale_arcsec_per_px / 3600.0).to_radians();
    for &(x, y) in stars {
        let (ra, dec) = pixel_to_sky(pose, width, height, x, y);
        if !placed.iter().any(|&(a, d)| (d - dec).abs() < near && ((a - ra) * dec.cos()).abs() < near) {
            placed.push((ra, dec));
        }
    }
}

/// The tile's pose moved and turned so that its stars lie on the ones already on the canvas (`placed`, radians): a solve is only good to
/// tens of arcseconds and, from astrometry.net, about a degree of roll. A tile that shares too few stars keeps its pose.
fn align(pose: Pose, width: usize, height: usize, placed: &[(f64, f64)], stars: &[(f64, f64)]) -> Pose {
    let predicted: Vec<(f64, f64)> = placed
        .iter()
        .map(|&(ra, dec)| sky_to_pixel(&pose, width, height, ra, dec))
        .filter(|&(x, y)| x >= 0.0 && y >= 0.0 && x < width as f64 && y < height as f64)
        .collect();
    let Some(t) = refine(&Transform { m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0] }, &predicted, stars) else { return pose };
    // where the old pose says the tile's middle star-field is: the point that the fit carries to the middle
    let (cx, cy) = sky_to_pixel(&pose, width, height, pose.ra_deg.to_radians(), pose.dec_deg.to_radians());
    let origin = t.apply(0.0, 0.0);
    let along = t.apply(1.0, 0.0);
    let (cos, sin) = (along.0 - origin.0, along.1 - origin.1);
    let (dx, dy) = (cx - origin.0, cy - origin.1);
    let (ra, dec) = pixel_to_sky(&pose, width, height, cos * dx + sin * dy, -sin * dx + cos * dy);
    let mut moved = Pose { ra_deg: ra.to_degrees(), dec_deg: dec.to_degrees(), roll_deg: pose.roll_deg - sin.atan2(cos).to_degrees(), ..pose };
    // near the pole north turns as the middle moves in RA: the roll is corrected by where a point below the middle now falls
    let (px, py) = (cx - origin.0, cy + 100.0 - origin.1);
    let (below_ra, below_dec) = pixel_to_sky(&pose, width, height, cos * px + sin * py, -sin * px + cos * py);
    let (x, y) = sky_to_pixel(&moved, width, height, below_ra, below_dec);
    let (mx, my) = sky_to_pixel(&moved, width, height, ra, dec);
    moved.roll_deg -= (x - mx).atan2(y - my).to_degrees();
    moved
}

/// Composes the newest stack of each `MyWorks/<name>_tile_<n>` folder under `album` and saves it as
/// `MyWorks/<name>_mosaic/Stacked_<frames>_<name>_mosaic_<exposure>s_<filter>_<stamp>.fit` (with the pictures beside it). Returns that name, relative to `album`.
/// Two passes, so one tile at a time is in memory: the headers size the canvas, then each tile is read and added. A tile more than `NEAR_DEG` from the
/// middle one (a leftover of another run of the same name) is left out, and with `since` (when the run began) one saved before it.
pub fn compose_album(album: &std::path::Path, name: &str, since: Option<std::time::SystemTime>) -> Result<String, String> {
    use crate::fits::{to_bytes_with, write_new, Sky};
    use std::io::Read;
    // the name comes from a request: it must stay one folder name in the album
    if name.is_empty() || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err("bad mosaic name".into());
    }
    let works = album.join("MyWorks");
    let prefix = format!("{name}_tile_");
    let mut dirs: Vec<_> = std::fs::read_dir(&works).map_err(|e| format!("no album: {e}"))?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&prefix)).collect();
    // by tile number (the names share the prefix, so the shorter name is the lower number): a tile is fitted to the ones before it
    dirs.sort_by_key(|e| (e.file_name().len(), e.file_name()));
    // pass 1: the newest stack of each folder, and its header (a file that is not a plate-solved stack is skipped)
    let mut found: Vec<(std::path::PathBuf, Header)> = Vec::new();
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
        let old = since.and_then(|t| t.checked_sub(CLOCK_SLACK)).is_some_and(|t| file.metadata().and_then(|m| m.modified()).is_ok_and(|m| m < t));
        if old {
            continue;
        }
        let mut head = Vec::new();
        std::fs::File::open(file.path()).and_then(|f| f.take(64 * 1024).read_to_end(&mut head)).map_err(|e| e.to_string())?;
        if let Some(h) = read_header(&head) {
            found.push((file.path(), h));
        }
    }
    let keep = near_the_middle(&found.iter().map(|f| f.1.pose).collect::<Vec<_>>());
    let found: Vec<_> = found.into_iter().zip(keep).filter(|(_, k)| *k).map(|(f, _)| f).collect();
    if found.is_empty() {
        return Err(format!("no stacked tiles for {name}"));
    }
    // the filter and the first stamp are the last two fields of the name: Stacked_<n>_<target>_<exposure>s_<filter>_<stamp>.fit
    let stem = found[0].0.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut fields = stem.rsplit('_');
    let stamp = fields.next().unwrap_or("").to_owned();
    let filter = fields.next().unwrap_or("").to_owned();
    let shapes: Vec<_> = found.iter().map(|(_, h)| (h.width, h.height, h.pose)).collect();
    let mut canvas = Canvas::new(&shapes, MAX_CANVAS_PIXELS).ok_or("the tiles do not fit one canvas")?;
    // pass 2
    let (mut frames, mut used) = (0u32, 0usize);
    let mut level_to: Option<[f32; 3]> = None;
    let mut placed: Vec<(f64, f64)> = Vec::new();
    for (path, _) in &found {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let Some((h, mut rgb)) = read_stack(&bytes) else { continue };
        drop(bytes);
        // the first tile sets the level of the sky; the others are brought to it
        match level_to {
            Some(target) => level(&mut rgb, target),
            None => level_to = Some(medians(&rgb)),
        }
        let stars = tile_stars(&rgb);
        let pose = align(h.pose, h.width, h.height, &placed, &stars);
        remember(&mut placed, &pose, h.width, h.height, &stars);
        canvas.add(&Tile { rgb, pose, meta: h.meta.clone() });
        frames += h.meta.stack_count;
        used += 1;
    }
    if used == 0 {
        return Err(format!("no stacked tiles for {name}"));
    }
    let (canvas, pose) = canvas.finish();
    let meta = Meta { exposure_s: found[0].1.meta.exposure_s, gain: found[0].1.meta.gain, stack_count: frames };
    let fits = to_bytes_with(&canvas, &meta, &Sky { pose: Some(pose), object: Some(format!("{name}_mosaic")), filter: Some(filter.clone()).filter(|f| !f.is_empty()) });
    let dir = works.join(format!("{name}_mosaic"));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = format!("Stacked_{frames}_{name}_mosaic_{:.1}s_{filter}_{stamp}.fit", meta.exposure_s);
    write_new(&dir.join(&file), &fits).map_err(|e| format!("could not write the mosaic: {e:?}"))?;
    drop(fits);
    crate::stackd::write_pictures_of(&dir.join(&file), &picture(canvas));
    Ok(format!("MyWorks/{name}_mosaic/{file}"))
}

/// The canvas as the picture stretch takes it: a pixel no tile reached (0 in every plane) is missing, so the sky's median sets the stretch, not the empty margin's.
fn picture(canvas: Rgb) -> freestar_image_filer::imaging::Image {
    let n = canvas.width * canvas.height;
    let empty: Vec<bool> = (0..n).map(|i| canvas.planes.iter().all(|p| p[i] == 0.0)).collect();
    let (width, height) = (canvas.width as u32, canvas.height as u32);
    let mut data = Vec::with_capacity(3 * n);
    for plane in canvas.planes {
        data.extend(plane.into_iter().zip(&empty).map(|(v, e)| if *e { f32::NAN } else { v }));
    }
    freestar_image_filer::imaging::Image { width, height, planes: 3, data }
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
        let saved = compose_album(&dir, "Sky", None).unwrap();
        assert!(saved.starts_with("MyWorks/Sky_mosaic/Stacked_8_Sky_mosaic_10.0s_IRCUT_") && saved.ends_with(".fit"), "{saved}");
        let (h, _) = read_stack(&std::fs::read(dir.join(&saved)).unwrap()).unwrap();
        assert!(h.width > 240 && h.height > 400);
        assert_eq!(h.meta.stack_count, 8, "the frames of every tile");
        assert!(compose_album(&dir, "Nothing", None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_picture_of_a_canvas_is_stretched_by_the_sky_not_the_empty_margin() {
        let (canvas, _) = compose(&tiles(), MAX_CANVAS_PIXELS).unwrap();
        let n = canvas.width * canvas.height;
        assert!(canvas.planes[0].iter().filter(|v| **v == 0.0).count() > n / 5, "a large empty margin");
        let shown = freestar_image_filer::imaging::stretch(&picture(Rgb { width: canvas.width, height: canvas.height, planes: canvas.planes.clone() })).unwrap();
        let mut sky: Vec<u8> = (0..n).filter(|&i| canvas.planes[0][i] != 0.0).map(|i| shown[i]).collect();
        sky.sort_unstable();
        // the stretch puts the sky median at 15% of full scale; counting the margin as sky would turn the picture white or black
        assert!((25..=55).contains(&sky[sky.len() / 2]), "median {}", sky[sky.len() / 2]);
        assert!((0..n).filter(|&i| canvas.planes[0][i] == 0.0).all(|i| shown[i] == 0), "the margin stays black");
    }

    /// Composes tiles of a made-up star field and says how far from its place (canvas pixels) any star shows. Each tile is its folder
    /// number, where it really points and what its header says.
    fn worst_star(name: &str, tiles: &[(u32, Pose, Pose)]) -> f64 {
        let dir = std::env::temp_dir().join(format!("freestar-mosaic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (w, h) = (400usize, 600usize);
        // made-up stars over all the fields, a fixed scatter
        let stars: Vec<(f64, f64)> = (0..320u32)
            .map(|i| pixel_to_sky(&tiles[0].1, w, h, f64::from((i * 7919) % 700) - 100.0, f64::from((i * 104_729) % 2000) - 1100.0))
            .collect();
        let field = |p: &Pose| {
            let mut planes = [vec![500f32; w * h], vec![500f32; w * h], vec![500f32; w * h]];
            for (n, &(ra, dec)) in stars.iter().enumerate() {
                let (sx, sy) = sky_to_pixel(p, w, h, ra, dec);
                for y in (sy as i64 - 5)..=(sy as i64 + 5) {
                    for x in (sx as i64 - 5)..=(sx as i64 + 5) {
                        if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
                            continue;
                        }
                        let v = (3000.0 + 40.0 * (n % 50) as f64) * (-((x as f64 - sx).powi(2) + (y as f64 - sy).powi(2)) / 6.0).exp();
                        for plane in &mut planes {
                            plane[y as usize * w + x as usize] += v as f32;
                        }
                    }
                }
            }
            Rgb { width: w, height: h, planes }
        };
        for (i, seen, said) in tiles {
            let d = dir.join(format!("MyWorks/Sky_tile_{i}"));
            std::fs::create_dir_all(&d).unwrap();
            let bytes = to_bytes_with(&field(seen), &meta(), &Sky { pose: Some(*said), object: None, filter: Some("IRCUT".into()) });
            std::fs::write(d.join(format!("Stacked_4_Sky_tile_{i}_10.0s_IRCUT_20261221-230000.fit")), &bytes).unwrap();
        }
        let saved = compose_album(&dir, "Sky", None).unwrap();
        let (hd, canvas) = read_stack(&std::fs::read(dir.join(&saved)).unwrap()).unwrap();
        let (cw, ch) = (canvas.width, canvas.height);
        // every star reaches the canvas at one place: what is bright near it lies within a few pixels of it
        let mut worst = 0f64;
        for &(ra, dec) in &stars {
            let (cx, cy) = sky_to_pixel(&hd.pose, cw, ch, ra, dec);
            if cx < 15.0 || cy < 15.0 || cx > cw as f64 - 15.0 || cy > ch as f64 - 15.0 {
                continue;
            }
            for y in (cy as usize - 14)..(cy as usize + 14) {
                for x in (cx as usize - 14)..(cx as usize + 14) {
                    let here = (x as f64 - cx).hypot(y as f64 - cy);
                    // only what this star made: nothing nearer to another star
                    let other = stars.iter().filter(|&&o| o != (ra, dec)).any(|&(a, d)| {
                        let (ox, oy) = sky_to_pixel(&hd.pose, cw, ch, a, d);
                        (x as f64 - ox).hypot(y as f64 - oy) < here + 12.0
                    });
                    if !other && canvas.planes[1][y * cw + x] > 1400.0 {
                        worst = worst.max(here);
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        worst
    }

    /// The header as astrometry.net may give it: 30 arcseconds and a degree off.
    fn off(mut p: Pose) -> Pose {
        p.dec_deg += 30.0 / 3600.0;
        p.roll_deg += 1.0;
        p
    }

    #[test]
    fn a_tile_whose_pose_is_a_little_wrong_is_laid_on_the_stars_of_the_others() {
        // seen on the sky: tiles solved by astrometry.net disagree by up to 30 arcseconds and a degree, and every star was doubled
        let (a, b) = (pose(114.59, 17.2, 0.0), pose(114.66, 17.27, 10.0));
        let worst = worst_star("align", &[(0, a, a), (1, b, off(b))]);
        assert!(worst < 5.0, "a star shows {worst:.1} pixels from where it is");
    }

    #[test]
    fn tiles_are_taken_in_the_order_of_their_numbers_not_of_their_names() {
        // review: tile_10 sorted before tile_2, was placed while nothing overlapped it, and kept its wrong pose
        let (a, b, c) = (pose(114.59, 17.0, 0.0), pose(114.59, 17.2, 0.0), pose(114.59, 17.4, 0.0));
        let worst = worst_star("order", &[(1, a, a), (2, b, b), (10, c, off(c))]);
        assert!(worst < 5.0, "a star shows {worst:.1} pixels from where it is");
    }

    #[test]
    fn near_the_pole_the_roll_follows_north_when_the_middle_moves_in_ra() {
        // review D84: 40 arcseconds sideways at dec 89.5 turns north by more than a degree
        let truth = pose(114.0, 89.5, 0.0);
        let mut said = truth;
        said.ra_deg += 40.0 / 3600.0 / 89.5f64.to_radians().cos();
        let (w, h) = (1000usize, 1600usize);
        let stars: Vec<(f64, f64)> = (0..80u32).map(|i| (f64::from((i * 7919) % 900) + 50.0, f64::from((i * 104_729) % 1500) + 50.0)).collect();
        let placed: Vec<(f64, f64)> = stars.iter().map(|&(x, y)| pixel_to_sky(&truth, w, h, x, y)).collect();
        let got = align(said, w, h, &placed, &stars);
        let worst = placed.iter().zip(&stars).map(|(&(ra, dec), &(x, y))| { let (a, b) = sky_to_pixel(&got, w, h, ra, dec); (a - x).hypot(b - y) }).fold(0.0, f64::max);
        assert!(worst < 1.0, "a star lands {worst:.1} pixels off");
    }

    #[test]
    fn a_star_seen_by_several_tiles_is_remembered_once() {
        // review: three copies of a star let two chance matches pass for six
        let p = pose(114.59, 17.2, 0.0);
        let mut placed = Vec::new();
        remember(&mut placed, &p, 400, 600, &[(100.0, 100.0), (200.0, 300.0)]);
        remember(&mut placed, &p, 400, 600, &[(101.0, 100.5), (200.0, 300.0), (50.0, 50.0)]);
        assert_eq!(placed.len(), 3);
    }

    #[test]
    fn a_header_that_cannot_be_a_tile_is_refused() {
        let thin = to_bytes_with(&render(&pose(114.0, 17.0, 0.0), 1, 5), &meta(), &Sky { pose: Some(pose(114.0, 17.0, 0.0)), object: None, filter: None });
        assert!(read_header(&thin).is_none(), "a tile of one pixel across");
        let mut bad = pose(114.0, 17.0, 0.0);
        bad.ra_deg = f64::NAN;
        let nan = to_bytes_with(&render(&pose(114.0, 17.0, 0.0), 20, 20), &meta(), &Sky { pose: Some(bad), object: None, filter: None });
        assert!(read_header(&nan).is_none(), "a pose that is not a number");
    }

    #[test]
    fn a_stale_tile_far_from_the_others_is_left_out() {
        let dir = std::env::temp_dir().join(format!("freestar-mosaic-far-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let works = dir.join("MyWorks");
        let mut all = tiles();
        // a third tile of an old run on another part of the sky
        let far = pose(200.0, -30.0, 0.0);
        all.push(Tile { rgb: render(&far, 240, 400), pose: far, meta: meta() });
        for (i, t) in all.iter().enumerate() {
            let d = works.join(format!("Sky_tile_{i}"));
            std::fs::create_dir_all(&d).unwrap();
            let bytes = to_bytes_with(&t.rgb, &t.meta, &Sky { pose: Some(t.pose), object: None, filter: Some("IRCUT".into()) });
            std::fs::write(d.join(format!("Stacked_4_Sky_tile_{i}_10.0s_IRCUT_20261221-230000.fit")), &bytes).unwrap();
        }
        let saved = compose_album(&dir, "Sky", None).unwrap();
        let (h, _) = read_stack(&std::fs::read(dir.join(&saved)).unwrap()).unwrap();
        assert_eq!(h.meta.stack_count, 8, "the two near tiles' frames only");
        assert!(h.width < 1000 && h.height < 1000, "{} x {}", h.width, h.height);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_that_leaves_the_album_is_refused() {
        let dir = std::env::temp_dir().join(format!("freestar-mosaic-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("MyWorks")).unwrap();
        for bad in ["../x", "a/b", "", "..", "x\0y"] {
            assert!(compose_album(&dir, bad, None).is_err(), "{bad:?}");
        }
        assert!(std::fs::read_dir(dir.join("MyWorks")).unwrap().next().is_none(), "nothing was made");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tiles_are_leveled_to_the_first_before_they_are_joined() {
        let dir = std::env::temp_dir().join(format!("freestar-mosaic-level-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let works = dir.join("MyWorks");
        let base = tiles().remove(0);
        // the same sky twice, the second under a brighter haze
        for (i, offset) in [0.0f32, 1000.0].iter().enumerate() {
            let mut rgb = base.rgb.clone();
            for p in &mut rgb.planes {
                p.iter_mut().for_each(|v| *v += offset);
            }
            let d = works.join(format!("Sky_tile_{i}"));
            std::fs::create_dir_all(&d).unwrap();
            let bytes = to_bytes_with(&rgb, &base.meta, &Sky { pose: Some(base.pose), object: None, filter: Some("IRCUT".into()) });
            std::fs::write(d.join(format!("Stacked_4_Sky_tile_{i}_10.0s_IRCUT_20261221-230000.fit")), &bytes).unwrap();
        }
        let saved = compose_album(&dir, "Sky", None).unwrap();
        let (_, mosaic) = read_stack(&std::fs::read(dir.join(&saved)).unwrap()).unwrap();
        let (_, first) = read_stack(&std::fs::read(works.join("Sky_tile_0").join("Stacked_4_Sky_tile_0_10.0s_IRCUT_20261221-230000.fit")).unwrap()).unwrap();
        // the canvas holds the first tile's level of sky, not the middle of it and the brighter copy (500 counts up); the resampling of this test's sharp sky moves a median by tens of counts
        let (m, f) = (first_median(&mosaic, 0), first_median(&first, 0));
        assert!((m - f).abs() < 100.0, "mosaic {m}, first tile {f}");
        // and the level function itself
        let mut rgb = first.clone();
        level(&mut rgb, [first_median(&first, 0) + 100.0, 0.0, 0.0]);
        assert!((first_median(&rgb, 0) - first_median(&first, 0) - 100.0).abs() < 2.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn first_median(r: &Rgb, k: usize) -> f32 {
        medians(r)[k]
    }

    #[test]
    fn a_tile_saved_before_this_run_began_is_left_out() {
        // D75: a folder an older run of the same name left, within the 5 degrees, was joined to the new one
        let dir = std::env::temp_dir().join(format!("freestar-mosaic-old-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let started = std::time::SystemTime::now();
        for (i, t) in tiles().iter().enumerate() {
            let d = dir.join(format!("MyWorks/Sky_tile_{i}"));
            std::fs::create_dir_all(&d).unwrap();
            let file = d.join(format!("Stacked_4_Sky_tile_{i}_10.0s_IRCUT_20261221-230000.fit"));
            std::fs::write(&file, to_bytes_with(&t.rgb, &t.meta, &Sky { pose: Some(t.pose), object: None, filter: Some("IRCUT".into()) })).unwrap();
            if i == 1 {
                std::fs::File::options().write(true).open(&file).unwrap().set_modified(started - std::time::Duration::from_secs(3600)).unwrap();
            }
        }
        let count = |since| {
            let saved = compose_album(&dir, "Sky", since).unwrap();
            read_stack(&std::fs::read(dir.join(saved)).unwrap()).unwrap().0.meta.stack_count
        };
        assert_eq!(count(Some(started)), 4, "this run's tile only");
        assert_eq!(count(None), 8, "by hand, every tile");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_blank_border_leaves_no_step_where_the_tile_under_it_ends() {
        // D75: the weight rose from the file's edge, so a stack whose warp left a border came in at a third of its weight: a seam
        let mut ts = tiles();
        ts.truncate(2);
        for (t, level) in ts.iter_mut().zip([1000.0f32, 2000.0]) {
            t.rgb.planes.iter_mut().for_each(|p| p.fill(level));
        }
        let (w, h) = (ts[0].rgb.width, ts[0].rgb.height);
        for plane in &mut ts[0].rgb.planes {
            for (i, v) in plane.iter_mut().enumerate() {
                if i % w < 30 || i / w < 30 || i % w >= w - 30 || i / w >= h - 30 {
                    *v = 0.0;
                }
            }
        }
        let (canvas, cp) = compose(&ts, MAX_CANVAS_PIXELS).unwrap();
        let (cw, ch) = (canvas.width, canvas.height);
        // well inside the second tile, where only the first tile's data edge can make a step
        let inside = |x: usize, y: usize| {
            let (ra, dec) = pixel_to_sky(&cp, cw, ch, x as f64, y as f64);
            let (tx, ty) = sky_to_pixel(&ts[1].pose, w, h, ra, dec);
            tx > 70.0 && ty > 70.0 && tx < w as f64 - 71.0 && ty < h as f64 - 71.0
        };
        let mut worst = 0f32;
        for y in 0..ch {
            for x in 0..cw - 1 {
                if inside(x, y) && inside(x + 1, y) {
                    worst = worst.max((canvas.planes[0][y * cw + x + 1] - canvas.planes[0][y * cw + x]).abs());
                }
            }
        }
        assert!(worst < 60.0, "a step of {worst} where one tile's data ends");
    }

}
