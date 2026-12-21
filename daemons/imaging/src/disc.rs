// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds the Moon's bright disc in a raw frame, for the Moon button to centre it. The lit part, not the whole disc: for a crescent its centroid
//! sits off the disc's centre by a fraction of the radius, which is close enough to frame it.

/// A bright region is a disc only if it is this far above the sky (raw counts) and above twice the sky: a glow or a haze is not.
const MIN_CONTRAST: u16 = 400;
/// Fewer bright pixels than this (a frame is about two million) is a star or a hot pixel, not the Moon.
const MIN_AREA: usize = 5_000;

#[derive(Debug, PartialEq)]
pub struct Disc {
    /// The centroid of the bright region, in pixels from the frame's top left.
    pub cx: f64,
    pub cy: f64,
    pub area: usize,
    /// Whether the region reaches the frame's edge (the disc is cut off, so its centroid is nearer the middle than the disc's).
    pub touches_edge: bool,
}

/// The bright region of a `width` by `height` frame, or `None` when there is no disc in it.
pub fn find(data: &[u16], width: usize, height: usize) -> Option<Disc> {
    if width == 0 || height == 0 || data.len() != width * height {
        return None;
    }
    // the sky and the brightest part from a thin sample: the disc is far bigger than the step
    let mut sample: Vec<u16> = data.iter().step_by(37).copied().collect();
    sample.sort_unstable();
    let (sky, top) = (sample[sample.len() / 2], sample[sample.len() * 999 / 1000]);
    if top < sky.saturating_add(MIN_CONTRAST) || top < sky.saturating_mul(2) {
        return None;
    }
    let level = sky + (top - sky) / 4;
    let (mut n, mut sx, mut sy, mut edge) = (0usize, 0.0f64, 0.0f64, false);
    for (i, &v) in data.iter().enumerate() {
        if v > level {
            let (x, y) = (i % width, i / width);
            n += 1;
            sx += x as f64;
            sy += y as f64;
            edge |= x == 0 || y == 0 || x == width - 1 || y == height - 1;
        }
    }
    (n >= MIN_AREA).then(|| Disc { cx: sx / n as f64, cy: sy / n as f64, area: n, touches_edge: edge })
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 300;
    const H: usize = 500;

    fn frame(sky: u16, disc: Option<(f64, f64, f64)>) -> Vec<u16> {
        (0..W * H)
            .map(|i| {
                let (x, y) = ((i % W) as f64, (i / W) as f64);
                match disc {
                    Some((cx, cy, r)) if (x - cx).powi(2) + (y - cy).powi(2) <= r * r => 4000,
                    _ => sky,
                }
            })
            .collect()
    }

    #[test]
    fn a_disc_is_found_where_it_is() {
        let d = find(&frame(100, Some((120.0, 300.0, 80.0))), W, H).expect("a disc");
        assert!((d.cx - 120.0).abs() < 1.0 && (d.cy - 300.0).abs() < 1.0, "{d:?}");
        assert!((d.area as f64 - std::f64::consts::PI * 6400.0).abs() < 400.0, "{d:?}");
        assert!(!d.touches_edge);
    }

    #[test]
    fn a_dark_frame_and_a_glow_have_no_disc() {
        assert_eq!(find(&frame(100, None), W, H), None);
        // a smooth glow rising to one edge, as moonlight made at 2 s: 700 to 1000 counts
        let glow: Vec<u16> = (0..W * H).map(|i| 700 + (i % W) as u16).collect();
        assert_eq!(find(&glow, W, H), None);
    }

    #[test]
    fn a_disc_cut_by_the_edge_says_so() {
        let d = find(&frame(100, Some((10.0, 250.0, 80.0))), W, H).expect("a disc");
        assert!(d.touches_edge);
    }

    #[test]
    fn a_speck_is_not_a_disc() {
        assert_eq!(find(&frame(100, Some((100.0, 100.0, 20.0))), W, H), None);
    }
}
