//! The stack run: calibrate, solve, debayer, register and stack, one frame in flight at a time.

use crate::calibrate::{self, Mosaic};
use crate::debayer::{debayer, Method, Rgb};
use crate::error::StackError;
use crate::fits::Meta;
use crate::register::{self, Pose};
use crate::stack::{Counts, Stacker};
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
    stack_with_cover(inputs, dark, solve, kappa, 0.0, Method::Bilinear)
}

/// As `stack_with`; a pixel seen in fewer than `min_cover` of the stacked frames is left missing (NaN).
pub fn stack_with_cover(
    inputs: impl Iterator<Item = (String, Result<Frame, &'static str>)>,
    dark: Option<&Mosaic>,
    mut solve: impl FnMut(&Frame) -> Result<Pose, &'static str>,
    kappa: f32,
    min_cover: f32,
    method: Method,
) -> Result<Stacked, StackError> {
    let mut skipped = Vec::new();
    let mut first: Option<(usize, usize, Option<u32>, Option<f64>)> = None;
    let mut reference: Option<Pose> = None;
    let mut stacker: Option<Stacker> = None;
    let mut stacked = 0u32;
    for (name, frame) in inputs {
        let frame = match frame {
            Ok(f) => f,
            Err(reason) => {
                skipped.push(Skipped { file: name, reason });
                continue;
            }
        };
        let shape = (frame.width, frame.height, frame.header.gain, frame.header.exptime_s);
        match first {
            None => first = Some(shape),
            Some(f) if f != shape => return Err(StackError::SizeMismatch),
            Some(_) => {}
        }
        if frame.header.bayer.as_deref().map(str::trim) != Some("GRBG") {
            skipped.push(Skipped { file: name, reason: "not_grbg" });
            continue;
        }
        if let Some(d) = dark {
            if d.width != frame.width || d.height != frame.height {
                return Err(StackError::SizeMismatch);
            }
        }
        let pose = match solve(&frame) {
            Ok(p) => p,
            Err(reason) => {
                skipped.push(Skipped { file: name, reason });
                continue;
            }
        };
        let (w, h) = (frame.width, frame.height);
        let mut mosaic = Mosaic { width: w, height: h, data: frame.pixels };
        if let Some(d) = dark {
            calibrate::subtract(&mut mosaic, d)?;
        }
        let mut rgb = debayer(method, &mosaic.data, w, h);
        drop(mosaic);
        match reference {
            None => reference = Some(pose),
            Some(r) => rgb = register::warp(&rgb, &register::between(&r, &pose, w, h)),
        }
        stacker.get_or_insert_with(|| Stacker::new(w, h, kappa)).add(&rgb);
        stacked += 1;
    }
    let (w, h, gain, exposure) = first.ok_or(StackError::NoFrames)?;
    let _ = (w, h);
    let (mut image, counts) = stacker.ok_or(StackError::NoFrames)?.finish_covered(min_cover);
    crate::stack::balance_background(&mut image);
    let meta = Meta { exposure_s: exposure.unwrap_or(0.0), gain: gain.unwrap_or(0), stack_count: stacked };
    Ok(Stacked { image, meta, counts, stacked, skipped })
}

#[cfg(test)]
mod tests {
    use super::*;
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
        // centre is the sky position of the first frame's pixel two to the right of the centre.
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
}
