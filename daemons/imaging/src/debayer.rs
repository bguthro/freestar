//! Bilinear debayering of the Seestar's GRBG mosaic (after stock's rotation: row 0 is G R G R, row 1 is B G B G).

/// Three float planes, `planes[c][y * width + x]`, c = 0 red, 1 green, 2 blue. NaN marks a missing pixel.
#[derive(Debug, Clone, PartialEq)]
pub struct Rgb {
    pub width: usize,
    pub height: usize,
    pub planes: [Vec<f32>; 3],
}

/// Which demosaicing to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Bilinear,
    Mhc,
}

/// Debayers `mosaic` with `method`.
pub fn debayer(method: Method, mosaic: &[u16], width: usize, height: usize) -> Rgb {
    match method {
        Method::Bilinear => bilinear_grbg(mosaic, width, height),
        Method::Mhc => mhc_grbg(mosaic, width, height),
    }
}

/// Debayers `mosaic` (`width * height` values) as GRBG.
pub fn bilinear_grbg(mosaic: &[u16], width: usize, height: usize) -> Rgb {
    // An index past the edge is reflected, which keeps its parity and so its colour.
    let reflect = |i: isize, n: usize| -> usize {
        let n = n as isize;
        let j = if i < 0 { -i } else if i >= n { 2 * (n - 1) - i } else { i };
        j.clamp(0, n - 1) as usize
    };
    let at = |x: isize, y: isize| mosaic[reflect(y, height) * width + reflect(x, width)] as f32;
    let mut planes = [vec![0f32; width * height], vec![0f32; width * height], vec![0f32; width * height]];
    for y in 0..height {
        for x in 0..width {
            let (xi, yi) = (x as isize, y as isize);
            let v = at(xi, yi);
            let cross = (at(xi - 1, yi) + at(xi + 1, yi) + at(xi, yi - 1) + at(xi, yi + 1)) / 4.0;
            let diag = (at(xi - 1, yi - 1) + at(xi + 1, yi - 1) + at(xi - 1, yi + 1) + at(xi + 1, yi + 1)) / 4.0;
            let horiz = (at(xi - 1, yi) + at(xi + 1, yi)) / 2.0;
            let vert = (at(xi, yi - 1) + at(xi, yi + 1)) / 2.0;
            let (r, g, b) = match (x % 2, y % 2) {
                (1, 0) => (v, cross, diag),     // red site
                (0, 1) => (diag, cross, v),     // blue site
                (0, 0) => (horiz, v, vert),     // green on a red row
                _ => (vert, v, horiz),          // green on a blue row
            };
            let i = y * width + x;
            planes[0][i] = r;
            planes[1][i] = g;
            planes[2][i] = b;
        }
    }
    Rgb { width, height, planes }
}

/// Debayers `mosaic` as GRBG with the Malvar-He-Cutler 5 x 5 gradient-corrected filters, which keep more of the
/// resolution of a point source than bilinear interpolation does. Values are clamped at 0.
pub fn mhc_grbg(mosaic: &[u16], width: usize, height: usize) -> Rgb {
    let reflect = |i: isize, n: usize| -> usize {
        let n = n as isize;
        let j = if i < 0 { -i } else if i >= n { 2 * (n - 1) - i } else { i };
        j.clamp(0, n - 1) as usize
    };
    let at = |x: isize, y: isize| mosaic[reflect(y, height) * width + reflect(x, width)] as f32;
    // Each filter is applied as (dx, dy, weight) taps over eight.
    const G_AT_RB: &[(i8, i8, f32)] = &[(0, 0, 4.0), (-1, 0, 2.0), (1, 0, 2.0), (0, -1, 2.0), (0, 1, 2.0), (-2, 0, -1.0), (2, 0, -1.0), (0, -2, -1.0), (0, 2, -1.0)];
    // Chroma at a green site whose same-colour neighbours are left and right (H) or above and below (V).
    const CH_H: &[(i8, i8, f32)] = &[(0, 0, 5.0), (-1, 0, 4.0), (1, 0, 4.0), (-2, 0, -1.0), (2, 0, -1.0), (-1, -1, -1.0), (1, -1, -1.0), (-1, 1, -1.0), (1, 1, -1.0), (0, -2, 0.5), (0, 2, 0.5)];
    const CH_V: &[(i8, i8, f32)] = &[(0, 0, 5.0), (0, -1, 4.0), (0, 1, 4.0), (0, -2, -1.0), (0, 2, -1.0), (-1, -1, -1.0), (1, -1, -1.0), (-1, 1, -1.0), (1, 1, -1.0), (-2, 0, 0.5), (2, 0, 0.5)];
    // The other chroma at a red or blue site: from the four diagonals.
    const CH_D: &[(i8, i8, f32)] = &[(0, 0, 6.0), (-1, -1, 2.0), (1, -1, 2.0), (-1, 1, 2.0), (1, 1, 2.0), (-2, 0, -1.5), (2, 0, -1.5), (0, -2, -1.5), (0, 2, -1.5)];
    let mut planes = [vec![0f32; width * height], vec![0f32; width * height], vec![0f32; width * height]];
    for y in 0..height {
        for x in 0..width {
            let (xi, yi) = (x as isize, y as isize);
            let f = |taps: &[(i8, i8, f32)]| -> f32 {
                (taps.iter().map(|&(dx, dy, w)| w * at(xi + dx as isize, yi + dy as isize)).sum::<f32>() / 8.0).max(0.0)
            };
            let v = at(xi, yi);
            let (r, g, b) = match (x % 2, y % 2) {
                (1, 0) => (v, f(G_AT_RB), f(CH_D)),
                (0, 1) => (f(CH_D), f(G_AT_RB), v),
                (0, 0) => (f(CH_H), v, f(CH_V)),
                _ => (f(CH_V), v, f(CH_H)),
            };
            let i = y * width + x;
            planes[0][i] = r;
            planes[1][i] = g;
            planes[2][i] = b;
        }
    }
    Rgb { width, height, planes }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A GRBG mosaic of a scene whose colours are given by `rgb(x, y)`.
    fn mosaic(w: usize, h: usize, rgb: impl Fn(usize, usize) -> [f32; 3]) -> Vec<u16> {
        let mut m = vec![0u16; w * h];
        for y in 0..h {
            for x in 0..w {
                let c = match (x % 2, y % 2) {
                    (1, 0) => 0, // red
                    (0, 1) => 2, // blue
                    _ => 1,      // green
                };
                m[y * w + x] = rgb(x, y)[c].round() as u16;
            }
        }
        m
    }

    #[test]
    fn a_uniform_colour_comes_back_everywhere_with_red_and_blue_not_swapped() {
        let m = mosaic(8, 6, |_, _| [1000.0, 2000.0, 300.0]);
        let r = bilinear_grbg(&m, 8, 6);
        assert!(r.planes[0].iter().all(|&v| v == 1000.0), "red plane");
        assert!(r.planes[1].iter().all(|&v| v == 2000.0), "green plane");
        assert!(r.planes[2].iter().all(|&v| v == 300.0), "blue plane");
    }

    #[test]
    fn a_linear_ramp_is_exact_in_the_interior() {
        let m = mosaic(12, 10, |x, y| [100.0 + 10.0 * x as f32, 200.0 + 10.0 * y as f32, 50.0 + 5.0 * (x + y) as f32]);
        let r = bilinear_grbg(&m, 12, 10);
        for y in 1..9 {
            for x in 1..11 {
                let want = [100.0 + 10.0 * x as f32, 200.0 + 10.0 * y as f32, 50.0 + 5.0 * (x + y) as f32];
                for (c, w) in want.iter().enumerate() {
                    assert!((r.planes[c][y * 12 + x] - w).abs() < 1e-3, "plane {c} at ({x},{y})");
                }
            }
        }
    }

    #[test]
    fn the_sample_at_a_site_is_kept() {
        let m = mosaic(6, 4, |x, y| [(x * 7 + y) as f32 * 3.0, 500.0, (x + y * 5) as f32 * 2.0]);
        let r = bilinear_grbg(&m, 6, 4);
        // (1, 0) is a red site, (0, 1) a blue site, (0, 0) and (1, 1) green sites.
        assert_eq!(r.planes[0][1], m[1] as f32);
        assert_eq!(r.planes[2][6], m[6] as f32);
        assert_eq!(r.planes[1][0], m[0] as f32);
        assert_eq!(r.planes[1][6 + 1], m[6 + 1] as f32);
    }

    #[test]
    fn mhc_returns_a_uniform_colour_and_a_ramp_in_the_interior() {
        let m = mosaic(12, 10, |_, _| [1000.0, 2000.0, 300.0]);
        let r = mhc_grbg(&m, 12, 10);
        assert!(r.planes[0].iter().all(|&v| (v - 1000.0).abs() < 1e-3), "red plane");
        assert!(r.planes[1].iter().all(|&v| (v - 2000.0).abs() < 1e-3), "green plane");
        assert!(r.planes[2].iter().all(|&v| (v - 300.0).abs() < 1e-3), "blue plane");
        let m = mosaic(16, 14, |x, y| [100.0 + 10.0 * x as f32, 200.0 + 10.0 * y as f32, 50.0 + 5.0 * (x + y) as f32]);
        let r = mhc_grbg(&m, 16, 14);
        for y in 2..12 {
            for x in 2..14 {
                let want = [100.0 + 10.0 * x as f32, 200.0 + 10.0 * y as f32, 50.0 + 5.0 * (x + y) as f32];
                for (c, w) in want.iter().enumerate() {
                    assert!((r.planes[c][y * 16 + x] - w).abs() < 1.0, "plane {c} at {x},{y}: {} vs {w}", r.planes[c][y * 16 + x]);
                }
            }
        }
    }

    #[test]
    fn mhc_keeps_a_point_sharper_than_bilinear() {
        // A grey point of 1000 on a flat 100 field, at a red site.
        let mut m = vec![100u16; 16 * 16];
        m[8 * 16 + 9] = 1000;
        let peak = |r: &Rgb| (0..3).map(|c| r.planes[c][8 * 16 + 9]).sum::<f32>();
        let spread = |r: &Rgb| (0..3).map(|c| r.planes[c].iter().map(|v| (v - 100.0).abs()).sum::<f32>()).sum::<f32>();
        let (b, h) = (bilinear_grbg(&m, 16, 16), mhc_grbg(&m, 16, 16));
        assert!(peak(&h) >= peak(&b), "mhc peak {} bilinear {}", peak(&h), peak(&b));
        assert!(spread(&h) > 0.0 && h.planes[0][8 * 16 + 9] == 1000.0);
    }
}
