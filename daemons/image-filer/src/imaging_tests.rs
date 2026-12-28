use super::*;

fn gray(w: u32, h: u32, f: impl Fn(u32, u32) -> f32) -> Image {
    let mut data = Vec::new();
    for y in 0..h {
        for x in 0..w {
            data.push(f(x, y));
        }
    }
    Image { width: w, height: h, planes: 1, data }
}

/// (width, height, components) from the first SOF0 marker.
fn sof(jpeg: &[u8]) -> (u16, u16, u8) {
    let mut i = 2;
    while i + 4 < jpeg.len() {
        if jpeg[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = jpeg[i + 1];
        let len = u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]) as usize;
        if m == 0xC0 || m == 0xC2 {
            let h = u16::from_be_bytes([jpeg[i + 5], jpeg[i + 6]]);
            let w = u16::from_be_bytes([jpeg[i + 7], jpeg[i + 8]]);
            return (w, h, jpeg[i + 9]);
        }
        i += 2 + len;
    }
    panic!("no SOF marker");
}

#[test]
fn to_jpeg_starts_with_soi_and_has_the_size() {
    let img = gray(40, 30, |x, y| (x + y) as f32);
    let j = to_jpeg(&img, None, QUALITY_FULL).unwrap();
    assert_eq!(&j[..2], &[0xFF, 0xD8]);
    assert_eq!(&j[j.len() - 2..], &[0xFF, 0xD9]);
    assert_eq!(sof(&j), (40, 30, 1));
}

#[test]
fn three_planes_make_a_color_jpeg() {
    let mut data = vec![];
    for p in 0..3 {
        for i in 0..(8 * 8) {
            data.push((i * (p + 1)) as f32);
        }
    }
    let img = Image { width: 8, height: 8, planes: 3, data };
    let j = to_jpeg(&img, None, QUALITY_FULL).unwrap();
    assert_eq!(sof(&j), (8, 8, 3));
}

#[test]
fn thumbnail_long_edge_is_264_like_zwos_and_small_images_are_not_upscaled() {
    // ZWO's own thumbnails: 191 of 192 on a real card are 148 x 264 for a 1080 x 1920 frame. 1080 * 264 / 1920 is
    // 148.5, so the short edge is cut, not rounded.
    let stock = gray(1080, 1920, |x, _| x as f32);
    assert_eq!(sof(&to_jpeg(&stock, Some(THUMB_LONG_EDGE), QUALITY_THUMB).unwrap()), (148, 264, 1));
    let big = gray(1000, 500, |x, _| x as f32);
    assert_eq!(sof(&to_jpeg(&big, Some(THUMB_LONG_EDGE), QUALITY_THUMB).unwrap()), (264, 132, 1));
    let tall = gray(300, 900, |_, y| y as f32);
    assert_eq!(sof(&to_jpeg(&tall, Some(THUMB_LONG_EDGE), QUALITY_THUMB).unwrap()), (88, 264, 1));
    // 703 * 264 / 1000 = 185.6: cut to 185 (rounding would give 186)
    let odd = gray(1000, 703, |x, _| x as f32);
    assert_eq!(sof(&to_jpeg(&odd, Some(THUMB_LONG_EDGE), QUALITY_THUMB).unwrap()), (264, 185, 1));
    let small = gray(100, 50, |x, _| x as f32);
    assert_eq!(sof(&to_jpeg(&small, Some(THUMB_LONG_EDGE), QUALITY_THUMB).unwrap()), (100, 50, 1));
}

#[test]
fn stretch_puts_the_sky_median_at_fifteen_percent_and_a_hot_pixel_does_not_move_it() {
    // A real frame has millions of samples, so one hot pixel sits above the 99.999th percentile.
    let mut vals: Vec<f32> = (0..200_000).map(|v| 1000.0 + (v % 100) as f32).collect();
    vals.push(1.0e9);
    let n = vals.len() as u32;
    let img = Image { width: n, height: 1, planes: 1, data: vals };
    let s = stretch(&img).unwrap();
    assert_eq!(s[200_000], 255); // the outlier clips to white
    let mut sorted = s.clone();
    sorted.sort_unstable();
    let median = sorted[sorted.len() / 2];
    assert!((36..=40).contains(&median), "the sky median maps to 15% of 255, got {median}");
}

#[test]
fn stretch_clips_below_the_black_point_to_zero() {
    // 99% sky around 1000 +-10, 1% much darker pixels (dead area): those fall under median - 4 sigma.
    let img = gray(200, 100, |x, y| if y < 1 { 100.0 } else { 1000.0 + ((x * 31 + y * 17) % 21) as f32 - 10.0 });
    let s = stretch(&img).unwrap();
    assert!(s[..200].iter().all(|&v| v == 0), "dark pixels clip to black");
}

#[test]
fn stretch_puts_a_typical_sky_background_near_ten_percent_like_zwo() {
    // Fitted on 14 stacks against ZWO's own JPEGs: the sky median lands near 26 of 255, bright stars reach white.
    let img = gray(400, 400, |x, y| {
        let noise = ((x * 7919 + y * 104_729) % 101) as f32; // 0..100 around a 1000 background
        if (x % 40 == 20) && (y % 40 == 20) { 60_000.0 } else { 1000.0 + noise }
    });
    let mut s = stretch(&img).unwrap();
    assert_eq!(s[20 * 400 + 20], 255, "a star is white");
    s.sort_unstable();
    let median = s[s.len() / 2];
    assert!((15..=40).contains(&median), "sky median should be dark but visible, got {median}");
}

#[test]
fn flat_image_stretches_to_black_without_dividing_by_zero() {
    let img = gray(8, 8, |_, _| 7.0);
    let s = stretch(&img).unwrap();
    assert!(s.iter().all(|&v| v == 0));
    assert!(to_jpeg(&img, None, QUALITY_FULL).is_ok());
}

#[test]
fn nan_and_infinity_do_not_panic() {
    let mut img = gray(16, 16, |x, y| (x * y) as f32);
    img.data[3] = f32::NAN;
    img.data[9] = f32::INFINITY;
    img.data[10] = f32::NEG_INFINITY;
    let s = stretch(&img).unwrap();
    assert_eq!((s[3], s[9], s[10]), (0, 0, 0));
    assert!(to_jpeg(&img, None, QUALITY_FULL).is_ok());
    let all_nan = gray(4, 4, |_, _| f32::NAN);
    assert_eq!(stretch(&all_nan), Err(ImageError::Malformed));
}

#[test]
fn percentiles_match_a_sorted_reference() {
    let mut x = 12345u64;
    let vals: Vec<f32> = (0..100_000)
        .map(|_| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((x >> 33) as f32 / 2147483648.0) * 5000.0 - 1000.0
        })
        .collect();
    let mut sorted = vals.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    for p in [0.01, 0.5, 0.995] {
        let got = percentile(&vals, p).unwrap();
        let want = sorted[((vals.len() - 1) as f64 * p) as usize];
        assert!((got - want).abs() < 1.0, "p={p}: {got} vs {want}");
    }
    assert_eq!(percentile(&[], 0.5), None);
    assert_eq!(percentile(&[f32::NAN], 0.5), None);
}

#[test]
fn second_conversion_waits_for_the_first() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let first = convert_lock();
    let got = Arc::new(AtomicBool::new(false));
    let g = got.clone();
    let t = std::thread::spawn(move || {
        let _second = convert_lock();
        g.store(true, Ordering::SeqCst);
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!got.load(Ordering::SeqCst), "the second conversion ran while the first held the lock");
    drop(first);
    t.join().unwrap();
    assert!(got.load(Ordering::SeqCst));
}

#[test]
fn stretch_balances_the_sky_of_each_color_plane() {
    // A raw sub: the green plane sits 15 counts above red and blue. Each plane gets its own black point and curve, so
    // the three skies come out equally bright and there is no color cast.
    let n = 200 * 200;
    let mut data = Vec::new();
    for offset in [0.0f32, 15.0, 0.0] {
        data.extend((0..n).map(|i| 1000.0 + offset + ((i * 7919) % 101) as f32));
    }
    let img = Image { width: 200, height: 200, planes: 3, data };
    let s = stretch(&img).unwrap();
    let med = |p: usize| {
        let mut v = s[p * n..(p + 1) * n].to_vec();
        v.sort_unstable();
        v[n / 2] as i32
    };
    let (r, g, b) = (med(0), med(1), med(2));
    assert!((r - g).abs() <= 1 && (b - g).abs() <= 1, "skies should match, got {r} {g} {b}");
}

/// Seen on real stacks (2026-12-24): each plane had its own curve, set by its own noise and its own brightest pixels, and the red
/// plane of a stack is the noisiest (it is scaled up the most), so red was stretched least: white stars and a red nebula came out
/// green. Stock's JPEGs use one curve for the three planes, measured from each plane's own sky (six stacks, fitted per plane: the
/// same black offset and the same half-grey point in all three).
#[test]
fn light_the_same_height_above_the_sky_comes_out_the_same_in_every_plane() {
    let (w, h) = (300usize, 200usize);
    let n = w * h;
    let mut data = Vec::new();
    // red: a brighter sky, half as much noise again, and far brighter stars; a white patch stands 150 above each plane's sky
    for (sky, noise, star) in [(1200.0f32, 1.5f32, 60_000.0f32), (1000.0, 1.0, 20_000.0), (1100.0, 1.0, 25_000.0)] {
        data.extend((0..n).map(|i| {
            let (x, y) = (i % w, i / w);
            let grain = (((i * 7919) % 101) as f32 - 50.0) * noise;
            if x % 50 == 25 && y % 50 == 25 {
                star
            } else if (100..140).contains(&x) && (80..120).contains(&y) {
                sky + 150.0
            } else {
                sky + grain
            }
        }));
    }
    let s = stretch(&Image { width: w as u32, height: h as u32, planes: 3, data }).unwrap();
    let at = |p: usize, x: usize, y: usize| s[p * n + y * w + x] as i32;
    let (r, g, b) = (at(0, 120, 100), at(1, 120, 100), at(2, 120, 100));
    assert!((r - g).abs() <= 1 && (b - g).abs() <= 1, "a white patch must stay white, got {r} {g} {b}");
    assert!(g > 60, "and it stands well clear of the sky (38): {g}");
    // the three skies are still equally bright
    let med = |p: usize| {
        let mut v = s[p * n..(p + 1) * n].to_vec();
        v.sort_unstable();
        v[n / 2] as i32
    };
    assert!((med(0) - med(1)).abs() <= 1 && (med(2) - med(1)).abs() <= 1, "{} {} {}", med(0), med(1), med(2));
}

#[test]
fn extreme_aspect_ratios_make_a_thumbnail_without_a_zero_side() {
    for (w, h) in [(2000usize, 1usize), (1, 2000), (4000, 3), (3, 4000)] {
        let img = Image { width: w as u32, height: h as u32, planes: 1, data: (0..w * h).map(|i| (i % 97) as f32).collect() };
        let jpeg = to_jpeg(&img, Some(THUMB_LONG_EDGE), QUALITY_THUMB).unwrap_or_else(|e| panic!("{w}x{h}: {e:?}"));
        assert_eq!(&jpeg[..2], &[0xff, 0xd8], "{w}x{h}");
    }
}

#[test]
fn pictures_made_together_are_the_ones_made_one_at_a_time() {
    // the stretch is most of a conversion, so a .jpg and its thumbnail share one (D78)
    let mono = gray(600, 400, |x, y| 500.0 + ((x * 7 + y * 13) % 41) as f32);
    let mut color = gray(600, 400, |x, y| 700.0 + ((x * 31 + y * 17) % 23) as f32);
    color.planes = 3;
    color.data = [0.0, 40.0, 90.0].iter().flat_map(|lift| color.data.iter().map(move |v| v + lift)).collect();
    color.data[5] = f32::NAN;
    for img in [mono, color] {
        let both = to_jpegs(&img, &[(None, QUALITY_FULL), (Some(THUMB_LONG_EDGE), QUALITY_THUMB)]).unwrap();
        assert_eq!(both, [to_jpeg(&img, None, QUALITY_FULL).unwrap(), to_jpeg(&img, Some(THUMB_LONG_EDGE), QUALITY_THUMB).unwrap()]);
    }
}
