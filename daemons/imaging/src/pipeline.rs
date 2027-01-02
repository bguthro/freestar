//! The stack run: calibrate, solve, debayer, register and stack, one frame in flight at a time.

use crate::calibrate::{self, Mosaic};
use crate::debayer::{debayer, Method, Rgb};
use crate::error::StackError;
use crate::fits::Meta;
use crate::live::{LiveStack, Outcome, STARS};
use freestar_solver::extract::Detections;
use crate::register::Pose;
use crate::stack::{balance_background, Counts};
use freestar_solver::fits::Frame;

/// A frame left out of the stack, with the named reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub file: String,
    pub reason: &'static str,
}

/// The result of a run.
#[derive(Debug)]
pub struct Stacked {
    pub image: Rgb,
    pub meta: Meta,
    pub counts: Counts,
    pub stacked: u32,
    pub skipped: Vec<Skipped>,
}

/// Stacks `inputs` (name, frame or the reason it could not be read). `solve` gives a frame's pose or the reason it did
/// not solve. A frame that cannot be read, is not GRBG or does not solve is skipped; a frame whose size, exposure or gain
/// differs from the first readable one, or a dark of another size, refuses the whole run.
pub fn stack_with(
    inputs: impl Iterator<Item = (String, Result<Frame, &'static str>)>,
    dark: Option<&Mosaic>,
    solve: impl FnMut(&Frame) -> Result<Pose, &'static str>,
    kappa: f32,
) -> Result<Stacked, StackError> {
    stack_with_cover(inputs, dark, None, solve, kappa, 0.0, Method::Bilinear, true, false, None)
}

/// As `stack_with`; a pixel seen in fewer than `min_cover` of the stacked frames is left missing (NaN). Every frame is divided by
/// `flat`, if there is one, after its dark; a flat of another size refuses the run. With `streaks` the picture keeps what the clip
/// takes out.
#[allow(clippy::too_many_arguments)]
pub fn stack_with_cover(
    inputs: impl Iterator<Item = (String, Result<Frame, &'static str>)>,
    dark: Option<&Mosaic>,
    flat: Option<crate::calibrate::Flat>,
    mut solve: impl FnMut(&Frame) -> Result<Pose, &'static str>,
    kappa: f32,
    min_cover: f32,
    method: Method,
    sharpen: bool,
    streaks: bool,
    comet: Option<crate::comet::Comet>,
) -> Result<Stacked, StackError> {
    let mut skipped = Vec::new();
    let mut live = LiveStack::new(kappa, method, dark.cloned());
    live.set_sharpen(sharpen);
    live.set_comet(comet);
    live.set_flat(flat);
    if streaks {
        live.keep_streaks();
    }
    for (name, frame) in inputs {
        let frame = match frame {
            Ok(f) => f,
            Err(reason) => {
                skipped.push(Skipped { file: name, reason });
                continue;
            }
        };
        // a frame with smeared stars would have them painted back as streaks
        let smeared = if streaks { live.screen(Detections::new(&frame, STARS).quality()) } else { None };
        let outcome = match smeared {
            Some(dropped) => dropped,
            None => live.add(frame, &mut solve)?,
        };
        if let Outcome::Dropped(reason) = outcome {
            skipped.push(Skipped { file: name, reason });
        }
    }
    let stacked = live.stacked();
    let (image, meta, counts) = live.finish(min_cover, false)?;
    Ok(Stacked { image, meta, counts, stacked, skipped })
}

/// The brightest value of every pixel over the frames, on the sensor's own grid: no solving and no registration, so whatever
/// moved across the sensor leaves a trail. Frames are calibrated and refused as `stack_with_cover` does.
pub fn trails(
    inputs: impl Iterator<Item = (String, Result<Frame, &'static str>)>,
    dark: Option<&Mosaic>,
    flat: Option<calibrate::Flat>,
    method: Method,
) -> Result<Stacked, StackError> {
    let mut skipped = Vec::new();
    let mut shape = None;
    let mut top: Option<Mosaic> = None;
    let mut stacked = 0;
    for (name, frame) in inputs {
        let frame = match frame {
            Ok(f) => f,
            Err(reason) => {
                skipped.push(Skipped { file: name, reason });
                continue;
            }
        };
        let this = (frame.width, frame.height, frame.header.gain, frame.header.exptime_s);
        if *shape.get_or_insert(this) != this {
            return Err(StackError::SizeMismatch);
        }
        if frame.header.bayer.as_deref().map(str::trim) != Some("GRBG") {
            skipped.push(Skipped { file: name, reason: "not_grbg" });
            continue;
        }
        let mut mosaic = Mosaic { width: frame.width, height: frame.height, data: frame.pixels };
        if let Some(d) = dark {
            calibrate::subtract(&mut mosaic, d)?;
        }
        if let Some(f) = &flat {
            calibrate::divide(&mut mosaic, f)?;
        }
        match &mut top {
            None => top = Some(mosaic),
            Some(t) => t.data.iter_mut().zip(&mosaic.data).for_each(|(a, &b)| *a = (*a).max(b)),
        }
        stacked += 1;
    }
    let (Some(top), Some((_, _, gain, exposure))) = (top, shape) else { return Err(StackError::NoFrames) };
    let mut image = debayer(method, &top.data, top.width, top.height);
    balance_background(&mut image);
    let meta = Meta { exposure_s: exposure.unwrap_or(0.0), gain: gain.unwrap_or(0), stack_count: stacked };
    Ok(Stacked { image, meta, counts: Counts { frames: stacked, rejected: 0 }, stacked, skipped })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::register;
    use freestar_solver::fits::Header;

    const W: usize = 16;
    const H: usize = 12;

    fn frame(value: u16, gain: u32) -> Frame {
        Frame {
            width: W,
            height: H,
            pixels: vec![value; W * H],
            header: Header { bayer: Some("GRBG".into()), gain: Some(gain), exptime_s: Some(10.0), ..Header::default() },
        }
    }

    fn pose() -> Pose {
        Pose { ra_deg: 30.0, dec_deg: -5.0, roll_deg: 0.0, scale_arcsec_per_px: 2.4 }
    }

    fn named(frames: Vec<Frame>) -> impl Iterator<Item = (String, Result<Frame, &'static str>)> {
        frames.into_iter().enumerate().map(|(i, f)| (format!("f{i}"), Ok(f)))
    }

    #[test]
    fn sharpening_can_be_left_out_of_a_stack() {
        let mut f = frame(100, 80);
        for (x, y) in [(8, 6), (9, 6), (8, 7), (9, 7)] {
            f.pixels[y * W + x] = 3000;
        }
        let peak = |sharpen| {
            let s = stack_with_cover(named(vec![f.clone()]), None, None, |_| Ok(pose()), 3.0, 0.0, Method::Bilinear, sharpen, false, None).unwrap();
            s.image.planes[1].iter().cloned().fold(f32::MIN, f32::max)
        };
        assert!(peak(true) > peak(false) * 1.05, "{} against {}", peak(true), peak(false));
    }

    #[test]
    fn stacks_solved_frames_and_reports_the_header_values() {
        let out = stack_with(named((0..4).map(|_| frame(1000, 80)).collect()), None, |_| Ok(pose()), 3.0).unwrap();
        assert_eq!(out.stacked, 4);
        assert!(out.skipped.is_empty());
        assert_eq!(out.meta, Meta { exposure_s: 10.0, gain: 80, stack_count: 4 });
        assert!(out.image.planes[1].iter().all(|&v| (v - 1000.0).abs() < 1e-3 || v.is_nan()));
    }

    #[test]
    fn a_frame_that_does_not_solve_is_skipped_and_named_not_stacked() {
        let mut n = 0;
        let out = stack_with(
            named((0..3).map(|_| frame(1000, 80)).collect()),
            None,
            |_| {
                n += 1;
                if n == 2 { Err("no_match") } else { Ok(pose()) }
            },
            3.0,
        )
        .unwrap();
        assert_eq!(out.stacked, 2);
        assert_eq!(out.skipped, vec![Skipped { file: "f1".into(), reason: "no_match" }]);
    }

    #[test]
    fn an_unreadable_frame_is_skipped_with_its_reason() {
        let inputs = vec![("a".to_string(), Ok(frame(1, 80))), ("b".to_string(), Err("bad_fits"))];
        let out = stack_with(inputs.into_iter(), None, |_| Ok(pose()), 3.0).unwrap();
        assert_eq!((out.stacked, out.skipped[0].reason), (1, "bad_fits"));
    }

    #[test]
    fn a_frame_of_another_gain_size_or_exposure_refuses_the_run() {
        let r = stack_with(named(vec![frame(1, 80), frame(1, 100)]), None, |_| Ok(pose()), 3.0);
        assert_eq!(r.err(), Some(StackError::SizeMismatch));
        let mut odd = frame(1, 80);
        odd.header.exptime_s = Some(20.0);
        let r = stack_with(named(vec![frame(1, 80), odd]), None, |_| Ok(pose()), 3.0);
        assert_eq!(r.err(), Some(StackError::SizeMismatch));
        let mut small = frame(1, 80);
        small.width = 8;
        small.pixels.truncate(8 * H);
        let r = stack_with(named(vec![frame(1, 80), small]), None, |_| Ok(pose()), 3.0);
        assert_eq!(r.err(), Some(StackError::SizeMismatch));
    }

    #[test]
    fn a_dark_of_another_size_refuses_the_run_and_a_dark_is_subtracted() {
        let bad = Mosaic { width: 4, height: 4, data: vec![0; 16] };
        let r = stack_with(named(vec![frame(1000, 80)]), Some(&bad), |_| Ok(pose()), 3.0);
        assert_eq!(r.err(), Some(StackError::SizeMismatch));
        let dark = Mosaic { width: W, height: H, data: vec![300; W * H] };
        let out = stack_with(named(vec![frame(1000, 80), frame(1000, 80)]), Some(&dark), |_| Ok(pose()), 3.0).unwrap();
        assert!(out.image.planes[0].iter().all(|&v| (v - 700.0).abs() < 1e-3));
    }

    #[test]
    fn a_flat_is_divided_out_of_every_frame_and_one_of_another_size_refuses_the_run() {
        // the left half of the field passes half the light, in the frames and in the flat
        let shadowed = |level: u16| {
            let mut f = frame(0, 80);
            for (i, p) in f.pixels.iter_mut().enumerate() {
                *p = if i % W < W / 2 { level / 2 } else { level };
            }
            f
        };
        let s = shadowed(20000);
        let flat = crate::calibrate::flat_gain(&Mosaic { width: W, height: H, data: s.pixels }, None).unwrap();
        let spread = |flat: Option<crate::calibrate::Flat>| {
            let out = stack_with_cover(named(vec![shadowed(4000), shadowed(4000)]), None, flat, |_| Ok(pose()), 3.0, 0.0, Method::Bilinear, false, false, None).unwrap();
            let p = &out.image.planes[1];
            p.iter().cloned().fold(f32::MIN, f32::max) - p.iter().cloned().fold(f32::MAX, f32::min)
        };
        assert!(spread(None) > 1500.0);
        assert!(spread(Some(flat)) < 2.0);
        let small = crate::calibrate::Flat { width: 4, height: 4, gain: vec![1.0; 16] };
        let r = stack_with_cover(named(vec![frame(1000, 80)]), None, Some(small), |_| Ok(pose()), 3.0, 0.0, Method::Bilinear, false, false, None);
        assert_eq!(r.err(), Some(StackError::SizeMismatch));
    }

    #[test]
    fn a_non_grbg_frame_is_skipped_and_no_frames_is_an_error() {
        let mut other = frame(1, 80);
        other.header.bayer = Some("RGGB".into());
        let r = stack_with(named(vec![other]), None, |_| Ok(pose()), 3.0);
        assert_eq!(r.err(), Some(StackError::NoFrames));
        let r = stack_with(std::iter::empty(), None, |_| Ok(pose()), 3.0);
        assert_eq!(r.err(), Some(StackError::NoFrames));
    }

    #[test]
    fn a_shifted_second_pose_is_registered_onto_the_first() {
        // A star at (8, 6) in the first frame; the second frame sees the same star 2 px to the left (6, 6), so its pointing
        // center is the sky position of the first frame's pixel two to the right of the center.
        let mut a = frame(100, 80);
        a.pixels[6 * W + 8] = 4000;
        let mut b = frame(100, 80);
        b.pixels[6 * W + 6] = 4000;
        let pa = pose();
        let (ra, dec) = register::pixel_to_sky(&pa, W, H, (W as f64 - 1.0) / 2.0 + 2.0, (H as f64 - 1.0) / 2.0);
        let pb = Pose { ra_deg: ra.to_degrees(), dec_deg: dec.to_degrees(), ..pa };
        let mut k = 0;
        let poses = [pa, pb];
        let out = stack_with(named(vec![a, b]), None, |_| { k += 1; Ok(poses[k - 1]) }, 3.0).unwrap();
        // Both stars land on (8, 6): the stacked peak is the star, not half of it with a ghost two pixels away.
        let peak = out.image.planes[1][6 * W + 8];
        let ghost = out.image.planes[1][6 * W + 6];
        assert!(peak > 3000.0, "peak {peak}");
        assert!(ghost < 1000.0, "ghost {ghost}");
    }

    #[test]
    fn trails_keep_the_brightest_of_every_pixel_without_solving_and_subtract_the_dark() {
        // the same star seen at two places on the sensor, over a pedestal of 300
        let lit = |x: usize| {
            let mut f = frame(400, 80);
            f.pixels[6 * W + x] = 4300;
            f
        };
        let dark = Mosaic { width: W, height: H, data: vec![300; W * H] };
        let out = trails(named(vec![lit(4), lit(10)]), Some(&dark), None, Method::Bilinear).unwrap();
        assert_eq!((out.stacked, out.meta.stack_count), (2, 2));
        let g = &out.image.planes[1];
        assert!(g[6 * W + 4] > 3000.0 && g[6 * W + 10] > 3000.0, "{} {}", g[6 * W + 4], g[6 * W + 10]);
        assert!((g[2 * W + 2] - 100.0).abs() < 1.0, "{}", g[2 * W + 2]);
    }

    #[test]
    fn trails_skip_what_cannot_be_used_and_refuse_frames_that_do_not_match() {
        let mut other = frame(1, 80);
        other.header.bayer = Some("RGGB".into());
        let inputs = vec![("a".to_string(), Ok(frame(5, 80))), ("b".to_string(), Err("bad_fits")), ("c".to_string(), Ok(other))];
        let out = trails(inputs.into_iter(), None, None, Method::Bilinear).unwrap();
        assert_eq!((out.stacked, out.skipped.iter().map(|s| s.reason).collect::<Vec<_>>()), (1, vec!["bad_fits", "not_grbg"]));
        let r = trails(named(vec![frame(1, 80), frame(1, 100)]), None, None, Method::Bilinear);
        assert_eq!(r.err(), Some(StackError::SizeMismatch));
        let small = Mosaic { width: 4, height: 4, data: vec![0; 16] };
        assert_eq!(trails(named(vec![frame(1, 80)]), Some(&small), None, Method::Bilinear).err(), Some(StackError::SizeMismatch));
        assert_eq!(trails(std::iter::empty(), None, None, Method::Bilinear).err(), Some(StackError::NoFrames));
    }

    /// A star field of 128 by 128; `smear` draws every star out along x, as a mount still moving does.
    fn field(smear: usize) -> Frame {
        const N: usize = 128;
        let mut f = frame(100, 80);
        (f.width, f.height, f.pixels) = (N, N, vec![100; N * N]);
        for (sx, sy) in [(20, 24), (60, 30), (96, 20), (30, 70), (70, 64), (100, 80), (44, 104), (88, 108)] {
            for y in 0..N {
                for x in 0..N {
                    let dx = (x as f64 - (x as f64).clamp(sx as f64, (sx + smear) as f64)).abs();
                    let r2 = dx * dx + (y as f64 - sy as f64).powi(2);
                    f.pixels[y * N + x] = f.pixels[y * N + x].max(100 + (4000.0 * (-r2 / 8.0).exp()) as u16);
                }
            }
        }
        f
    }

    #[test]
    fn a_smeared_frame_is_left_out_of_a_streak_picture_and_stays_in_a_plain_stack() {
        let run = |streaks| {
            let frames = (0..8).map(|i| field(if i == 6 { 14 } else { 0 })).collect();
            stack_with_cover(named(frames), None, None, |_| Ok(pose()), 3.5, 0.0, Method::Bilinear, false, streaks, None).unwrap()
        };
        assert_eq!(run(true).skipped, vec![Skipped { file: "f6".into(), reason: "poor_quality" }]);
        assert!(run(false).skipped.is_empty());
    }
}
