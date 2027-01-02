//! A stack that grows one frame at a time: what a live stack and the saved-frame command both run on.

use crate::comet::Comet;
use crate::background::subtract_gradient;
use crate::calibrate::{self, Mosaic};
use crate::debayer::{debayer, Method, Rgb};
use crate::error::StackError;
use crate::fits::Meta;
use crate::gate::Gate;
use crate::mosaic;
use crate::register::{self, Pose};
use crate::stack::{balance_background, Counts, Stacker};
use freestar_solver::extract::{Detections, Quality};
use freestar_solver::fits::Frame;

/// What became of a frame offered to the stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Stacked,
    /// Left out, with the named reason (`not_grbg`, or the solver's).
    Dropped(&'static str),
}

pub struct LiveStack {
    kappa: f32,
    method: Method,
    dark: Option<Mosaic>,
    flat: Option<calibrate::Flat>,
    sharpen: bool,
    streaks: bool,
    /// Width, height, gain and exposure of the first frame offered; later frames must match.
    shape: Option<(usize, usize, Option<u32>, Option<f64>)>,
    reference: Option<Pose>,
    /// The stars of the reference frame, in its pixels: later frames are shifted to match them, over and above the solver's pose.
    reference_stars: Vec<(f64, f64)>,
    /// The reference frame's median per color: later frames are shifted to it.
    sky: [f32; 3],
    stacker: Option<Stacker>,
    stacked: u32,
    /// See `offset`.
    offset: Option<(f64, f64)>,
    dropped: u32,
    gate: Gate,
    comet: Option<Comet>,
    /// When the reference frame was taken, for a comet's motion.
    reference_time: f64,
    drift: Option<f64>,
}

impl LiveStack {
    pub fn new(kappa: f32, method: Method, dark: Option<Mosaic>) -> LiveStack {
        LiveStack { kappa, method, dark, flat: None, sharpen: true, streaks: false, shape: None, reference: None, reference_stars: Vec::new(), sky: [0.0; 3], stacker: None, stacked: 0, offset: None, dropped: 0, gate: Gate::default(), comet: None, reference_time: 0.0, drift: None }
    }

    /// Sets the dark subtracted from every frame stacked from now on.
    pub fn set_dark(&mut self, dark: Option<Mosaic>) {
        self.dark = dark;
    }

    /// Sets the flat every frame stacked from now on is divided by, after its dark.
    pub fn set_flat(&mut self, flat: Option<calibrate::Flat>) {
        self.flat = flat;
    }

    /// Whether the picture is sharpened (the default) as it is made.
    /// Shifts every frame by this comet's motion, so the comet stays where the first frame had it.
    pub fn set_comet(&mut self, comet: Option<Comet>) {
        self.comet = comet;
    }

    pub fn set_sharpen(&mut self, on: bool) {
        self.sharpen = on;
    }

    /// Keeps what the clip takes out in the picture (`Stacker::keep_streaks`). Set before the first frame; only `finish` shows them.
    pub fn keep_streaks(&mut self) {
        self.streaks = true;
    }

    pub fn stacked(&self) -> u32 {
        self.stacked
    }

    /// Where the last stacked frame points, in arcseconds of RA east of the reference frame (the front's wobble correction follows it).
    pub fn drift(&self) -> Option<f64> {
        self.drift
    }

    /// How far the last stacked frame lies from the reference frame at the center, in pixels; `None` before the first. The front's
    /// dither reads it to see whether a step of the mount moved the sky.
    pub fn offset(&self) -> Option<(f64, f64)> {
        self.offset
    }

    pub fn dropped(&self) -> u32 {
        self.dropped
    }

    /// The size of the frames stacked so far.
    pub fn size(&self) -> Option<(usize, usize)> {
        self.shape.map(|(w, h, _, _)| (w, h))
    }

    /// Starts over: the next frame becomes the reference. Keeps the dark and the settings.
    pub fn clear(&mut self) {
        self.shape = None;
        self.reference = None;
        self.reference_stars.clear();
        self.stacker = None;
        self.stacked = 0;
        self.drift = None;
        self.offset = None;
        self.gate.reset();
        self.dropped = 0;
    }

    /// Judges a frame by its quality before it is solved or offered: `Some(Dropped("poor_quality"))` (counted) when it is
    /// to be left out of the stack, `None` when it may go on to `add`.
    pub fn screen(&mut self, q: Quality) -> Option<Outcome> {
        if self.gate.judge(q) {
            return None;
        }
        self.dropped += 1;
        Some(Outcome::Dropped("poor_quality"))
    }

    /// Offers a frame. `solve` gives its pose or the reason it did not solve. A frame whose size, gain or exposure differs
    /// from the first, or a dark of another size, is an error and changes nothing else; a frame that is not GRBG or does not
    /// solve is dropped (and counted).
    pub fn add(&mut self, frame: Frame, solve: impl FnOnce(&Frame) -> Result<Pose, &'static str>) -> Result<Outcome, StackError> {
        let det = Detections::new(&frame, STARS);
        self.add_detected(frame, &det, solve)
    }

    /// As `add`, with the frame's stars already found (`det` for at least `STARS`): the registration uses them and the frame is not searched again.
    pub fn add_detected(&mut self, frame: Frame, det: &Detections, solve: impl FnOnce(&Frame) -> Result<Pose, &'static str>) -> Result<Outcome, StackError> {
        let shape = (frame.width, frame.height, frame.header.gain, frame.header.exptime_s);
        match self.shape {
            None => self.shape = Some(shape),
            Some(f) if f != shape => return Err(StackError::SizeMismatch),
            Some(_) => {}
        }
        if frame.header.bayer.as_deref().map(str::trim) != Some("GRBG") {
            self.dropped += 1;
            return Ok(Outcome::Dropped("not_grbg"));
        }
        if let Some(d) = &self.dark {
            if d.width != frame.width || d.height != frame.height {
                return Err(StackError::SizeMismatch);
            }
        }
        if self.flat.as_ref().is_some_and(|f| f.width != frame.width || f.height != frame.height) {
            return Err(StackError::SizeMismatch);
        }
        let time = frame.header.date_obs.as_deref().and_then(crate::comet::seconds);
        if self.comet.is_some() && time.is_none() {
            self.dropped += 1;
            return Ok(Outcome::Dropped("no_time"));
        }
        let pose = match solve(&frame) {
            Ok(p) => p,
            Err(reason) => {
                self.dropped += 1;
                return Ok(Outcome::Dropped(reason));
            }
        };
        let (w, h) = (frame.width, frame.height);
        let stars: Vec<(f64, f64)> = det.stars(STARS).iter().map(|s| (s.x, s.y)).collect();
        let mut mosaic = Mosaic { width: w, height: h, data: frame.pixels };
        if let Some(d) = &self.dark {
            calibrate::subtract(&mut mosaic, d)?;
        }
        if let Some(f) = &self.flat {
            calibrate::divide(&mut mosaic, f)?;
        }
        let mut rgb = debayer(self.method, &mosaic.data, w, h);
        drop(mosaic);
        let mut drift = 0.0;
        let offset = match self.reference {
            None => {
                self.sky = mosaic::medians(&rgb);
                self.reference = Some(pose);
                self.reference_stars = stars;
                self.reference_time = time.unwrap_or(0.0);
                (0.0, 0.0)
            }
            Some(r) => {
                let by_pose = register::between(&r, &pose, w, h);
                // the frame's center off the reference: the scope has left the field (nothing, or a sliver, would be added)
                let (cx, cy) = ((w - 1) as f64 / 2.0, (h - 1) as f64 / 2.0);
                let (x, y) = by_pose.apply(cx, cy);
                if (x - cx).abs() > cx || (y - cy).abs() > cy {
                    self.dropped += 1;
                    return Ok(Outcome::Dropped("off_target"));
                }
                let t = register::refine(&by_pose, &self.reference_stars, &stars).unwrap_or(by_pose);
                let mut taken_from = t;
                if let (Some(c), Some(now)) = (&self.comet, time) {
                    // what the comet has moved since the reference frame is taken out, after the stars have placed the frame
                    let (dx, dy) = c.shift(&r, self.reference_time, now, w, h);
                    let m = &mut taken_from.m;
                    m[2] += m[0] * dx + m[1] * dy;
                    m[5] += m[3] * dx + m[4] * dy;
                }
                rgb = register::warp(&rgb, &taken_from);
                // the sky changes during a stack (the Moon, haze): where only some frames cover, the difference would be a step
                mosaic::level(&mut rgb, self.sky);
                let (x, y) = t.apply(cx, cy);
                // the reference pixel this frame's center looks at (the turn between two frames of a stack is too small to matter here)
                let (ra, _) = register::pixel_to_sky(&r, w, h, cx + cx - x, cy + cy - y);
                let east = (ra - r.ra_deg.to_radians() + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
                drift = east.to_degrees() * 3600.0;
                (x - cx, y - cy)
            }
        };
        self.offset = Some(offset);
        self.drift = Some(drift);
        let (kappa, streaks) = (self.kappa, self.streaks);
        let stacker = self.stacker.get_or_insert_with(|| {
            let mut s = Stacker::new(w, h, kappa);
            if streaks {
                s.keep_streaks();
            }
            s
        });
        stacker.add(&rgb);
        self.stacked += 1;
        Ok(Outcome::Stacked)
    }

    /// The stack so far (channel medians balanced), and what it holds; the stack goes on growing. A pixel seen in fewer than
    /// `min_cover` of the frames is missing. `None` before the first frame is stacked. With `gradient`, the background gradient
    /// is subtracted.
    pub fn snapshot(&self, min_cover: f32, gradient: bool) -> Option<(Rgb, Meta, Counts)> {
        self.clone_stacker()?.finish_with(self.meta(), min_cover, gradient, self.sharpen, &|| ())
    }

    /// As `snapshot`, but only the copy is made now: the returned job does the work, away from whatever lock guards the stack. It calls
    /// `pause` between its passes, which may hold it there while something more urgent has the cores.
    pub fn later(&self) -> Option<impl FnOnce(f32, bool, &dyn Fn()) -> Snapshot> {
        let (stacker, meta, sharpen) = (self.clone_stacker()?, self.meta(), self.sharpen);
        Some(move |min_cover, gradient, pause: &dyn Fn()| stacker.finish_with(meta, min_cover, gradient, sharpen, pause))
    }

    fn clone_stacker(&self) -> Option<StackerCopy> {
        self.stacker.as_ref().map(|s| StackerCopy(s.for_finish()))
    }

    /// The pose of the reference frame, the grid the stack is on; `None` before the first frame.
    pub fn reference(&self) -> Option<Pose> {
        self.reference
    }

    fn meta(&self) -> Meta {
        let (gain, exposure) = self.shape.map(|(_, _, g, e)| (g, e)).unwrap_or((None, None));
        Meta { exposure_s: exposure.unwrap_or(0.0), gain: gain.unwrap_or(0), stack_count: self.stacked }
    }

    /// As `snapshot`, ending the stack (no copy).
    pub fn finish(self, min_cover: f32, gradient: bool) -> Result<(Rgb, Meta, Counts), StackError> {
        let meta = self.meta();
        StackerCopy(self.stacker.ok_or(StackError::NoFrames)?).finish_with(meta, min_cover, gradient, self.sharpen, &|| ()).ok_or(StackError::NoFrames)
    }
}

/// How many of a frame's brightest stars the registration matches, and how many the stack's one extraction looks for at least.
pub const STARS: usize = 60;

struct StackerCopy(Stacker);

/// What a snapshot gives: the picture, what it holds and the counts.
pub type Snapshot = Option<(Rgb, Meta, Counts)>;

impl StackerCopy {
    fn finish_with(self, meta: Meta, min_cover: f32, gradient: bool, sharpen: bool, pause: &dyn Fn()) -> Option<(Rgb, Meta, Counts)> {
        let (mut image, counts) = self.0.finish_covered(min_cover);
        if counts.frames == 0 {
            return None;
        }
        balance_background(&mut image);
        pause();
        if gradient {
            subtract_gradient(&mut image);
        }
        // stock's stack is sharper than a plain mean of the same frames; this is what closes the gap
        if sharpen {
            pause();
            crate::sharpen::sharpen_pausing(&mut image, pause);
        }
        Some((image, meta, counts))
    }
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
        Pose { ra_deg: 10.0, dec_deg: 20.0, roll_deg: 0.0, scale_arcsec_per_px: 3.0 }
    }

    #[test]
    fn a_flat_takes_a_shadow_out_of_the_stack_after_the_dark() {
        // an even sky of 4000 over a pedestal of 300, the left half of the field passing half the light
        let shadowed = || {
            let mut f = frame(0, 80);
            for (i, p) in f.pixels.iter_mut().enumerate() {
                *p = 300 + if i % W < W / 2 { 2000 } else { 4000 };
            }
            f
        };
        let dark = Mosaic { width: W, height: H, data: vec![300; W * H] };
        let master = Mosaic { width: W, height: H, data: (0..W * H).map(|i| if i % W < W / 2 { 10000 } else { 20000 }).collect() };
        let spread = |flat: Option<calibrate::Flat>| {
            let mut s = LiveStack::new(3.5, Method::Bilinear, Some(dark.clone()));
            s.set_sharpen(false);
            s.set_flat(flat);
            for _ in 0..2 {
                assert_eq!(s.add(shadowed(), |_| Ok(pose())), Ok(Outcome::Stacked));
            }
            let (image, _, _) = s.snapshot(0.0, false).unwrap();
            let seen: Vec<f32> = image.planes[1].iter().copied().filter(|v| v.is_finite()).collect();
            seen.iter().cloned().fold(f32::MIN, f32::max) - seen.iter().cloned().fold(f32::MAX, f32::min)
        };
        assert!(spread(None) > 1500.0, "the shadow shows without a flat: {}", spread(None));
        let flat = calibrate::flat_gain(&master, None).unwrap();
        assert!(spread(Some(flat)) < 2.0, "and is gone with one");
    }

    #[test]
    fn a_flat_of_another_size_refuses_the_frame() {
        let mut s = LiveStack::new(3.5, Method::Bilinear, None);
        s.set_flat(Some(calibrate::Flat { width: 4, height: 4, gain: vec![1.0; 16] }));
        assert_eq!(s.add(frame(100, 80), |_| Ok(pose())), Err(StackError::SizeMismatch));
    }

    #[test]
    fn frames_grow_the_stack_and_a_snapshot_does_not_end_it() {
        let mut s = LiveStack::new(3.5, Method::Bilinear, None);
        assert!(s.snapshot(0.0, false).is_none(), "nothing before the first frame");
        for v in [100, 102, 98] {
            assert_eq!(s.add(frame(v, 80), |_| Ok(pose())), Ok(Outcome::Stacked));
        }
        let (img, meta, counts) = s.snapshot(0.0, false).unwrap();
        assert_eq!((meta.stack_count, meta.gain, counts.frames), (3, 80, 3));
        assert!((img.planes[1][5] - 100.0).abs() < 1.0);
        assert_eq!(s.add(frame(100, 80), |_| Ok(pose())), Ok(Outcome::Stacked));
        assert_eq!((s.stacked(), s.snapshot(0.0, false).unwrap().1.stack_count), (4, 4));
    }

    #[test]
    fn with_a_comets_motion_the_comet_stays_put_instead_of_smearing() {
        // a block that moves 10 pixels right from frame to frame, 60 s apart, on an unmoved pointing
        let (w, h) = (64usize, 48usize);
        let shot = |k: usize| {
            let mut f = Frame { width: w, height: h, pixels: vec![100; w * h], header: Header { bayer: Some("GRBG".into()), gain: Some(80), exptime_s: Some(10.0), date_obs: Some(format!("2027-01-02T03:0{k}:00")), ..Header::default() } };
            for y in 20..26 {
                for x in 0..6 {
                    f.pixels[y * w + 10 + 10 * k + x] = 3000;
                }
            }
            f
        };
        let at = |x: f64| crate::register::pixel_to_sky(&pose(), w, h, x, 22.5);
        let t0 = crate::comet::seconds("2027-01-02T03:00:00").unwrap();
        let comet = crate::comet::Comet::new((t0, at(12.5)), (t0 + 180.0, at(42.5))).unwrap();
        let green = |comet: Option<crate::comet::Comet>| {
            let mut s = LiveStack::new(3.5, Method::Bilinear, None);
            s.set_sharpen(false);
            s.set_comet(comet);
            for k in 0..4 {
                assert_eq!(s.add(shot(k), |_| Ok(pose())), Ok(Outcome::Stacked));
            }
            let (image, _, _) = s.snapshot(0.0, false).unwrap();
            let row = |x: usize| image.planes[1][22 * w + x];
            (row(12), row(32))
        };
        let (smeared_start, smeared_later) = green(None);
        assert!(smeared_start < 1500.0 && smeared_later < 1500.0, "without it the comet is smeared or clipped away: {smeared_start} {smeared_later}");
        let (start, later) = green(Some(comet));
        assert!(start > 2500.0 && later < 400.0, "with it the comet is where the first frame had it: {start} {later}");
    }

    #[test]
    fn where_a_frame_points_is_told_as_arcseconds_of_ra_from_the_reference() {
        let mut s = LiveStack::new(3.5, Method::Bilinear, None);
        assert_eq!(s.drift(), None);
        let big = || Frame { width: 640, height: 480, pixels: vec![100; 640 * 480], header: Header { bayer: Some("GRBG".into()), gain: Some(80), exptime_s: Some(10.0), ..Header::default() } };
        assert_eq!(s.add(big(), |_| Ok(pose())), Ok(Outcome::Stacked));
        assert!(s.drift().unwrap().abs() < 1e-6);
        // 0.02 degrees of RA further east: 72 arcsec of RA, whatever the declination
        assert_eq!(s.add(big(), |_| Ok(Pose { ra_deg: 10.02, ..pose() })), Ok(Outcome::Stacked));
        assert!((s.drift().unwrap() - 72.0).abs() < 1.0, "{:?}", s.drift());
    }

    #[test]
    fn a_picture_made_behind_can_be_held_between_its_passes() {
        let mut s = LiveStack::new(3.5, Method::Bilinear, None);
        for _ in 0..2 {
            s.add(frame(3000, 80), |_| Ok(pose())).unwrap();
        }
        let paused = std::cell::Cell::new(0);
        assert!(s.later().unwrap()(0.0, true, &|| paused.set(paused.get() + 1)).is_some());
        // before the gradient, before the sharpening, and between its passes
        assert_eq!(paused.get(), 2 + 7);
    }

    /// A frame big enough for the star extractor, with a scatter of stars shifted by `shift` pixels.
    fn starry(shift: usize) -> Frame {
        let (w, h) = (640usize, 480usize);
        let mut f = Frame { width: w, height: h, pixels: vec![100; w * h], header: Header { bayer: Some("GRBG".into()), gain: Some(80), exptime_s: Some(10.0), ..Header::default() } };
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as usize
        };
        for p in f.pixels.iter_mut() {
            *p += (next() % 7) as u16;
        }
        for k in 0..40 {
            let (cx, cy) = (30 + next() % 560 + shift, 30 + next() % 420);
            for dy in 0..6usize {
                for dx in 0..6usize {
                    f.pixels[(cy + dy) * w + cx + dx] += 2000 + 40 * k as u16;
                }
            }
        }
        f
    }

    #[test]
    fn a_brighter_sky_leaves_no_step_where_only_some_frames_cover() {
        // seen on the unit (2026-12-26): the sky brightened mid-stack while the field walked, and the edge only the early frames covered was darker
        let mut s = LiveStack::new(3.5, Method::Bilinear, None);
        assert_eq!(s.add(frame(100, 80), |_| Ok(pose())), Ok(Outcome::Stacked));
        let moved = Pose { dec_deg: pose().dec_deg + 4.0 * pose().scale_arcsec_per_px / 3600.0, ..pose() };
        assert_eq!(s.add(frame(200, 80), |_| Ok(moved)), Ok(Outcome::Stacked));
        let (image, _, _) = s.snapshot(0.0, false).unwrap();
        for plane in &image.planes {
            let seen: Vec<f32> = plane.iter().copied().filter(|v| v.is_finite()).collect();
            let (lo, hi) = seen.iter().fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
            assert!(hi - lo < 1.0, "a step of {} in the sky", hi - lo);
        }
    }

    #[test]
    fn where_the_last_stacked_frame_lies_is_told_in_reference_pixels() {
        // the front's dither reads this to see whether the mount's step moved the sky (D110)
        let mut s = LiveStack::new(3.5, Method::Bilinear, None);
        assert_eq!(s.offset(), None);
        assert_eq!(s.add(frame(100, 80), |_| Ok(pose())), Ok(Outcome::Stacked));
        assert_eq!(s.offset(), Some((0.0, 0.0)));
        let moved = Pose { dec_deg: pose().dec_deg + 4.0 * pose().scale_arcsec_per_px / 3600.0, ..pose() };
        assert_eq!(s.add(frame(100, 80), |_| Ok(moved)), Ok(Outcome::Stacked));
        let (x, y) = s.offset().unwrap();
        assert!((x.hypot(y) - 4.0).abs() < 0.01, "{x} {y}");
        assert_eq!(s.add(frame(100, 80), |_| Err("no_solve")), Ok(Outcome::Dropped("no_solve")));
        assert_eq!(s.offset(), Some((x, y)), "a dropped frame says nothing");
        s.clear();
        assert_eq!(s.offset(), None);
    }

    #[test]
    fn a_frame_of_another_field_is_not_counted_as_stacked() {
        // seen on the unit (2026-12-26): a dither step threw the mount 4.4 degrees and 25 frames of another field were "stacked"
        let mut s = LiveStack::new(3.5, Method::Bilinear, None);
        assert_eq!(s.add(frame(100, 80), |_| Ok(pose())), Ok(Outcome::Stacked));
        let away = Pose { dec_deg: pose().dec_deg + 4.4, ..pose() };
        assert_eq!(s.add(frame(100, 80), |_| Ok(away)), Ok(Outcome::Dropped("off_target")));
        assert_eq!((s.stacked(), s.dropped()), (1, 1));
        // a few pixels off, as a dither step leaves it, is the same field
        let near = Pose { dec_deg: pose().dec_deg + 2.0 * pose().scale_arcsec_per_px / 3600.0, ..pose() };
        assert_eq!(s.add(frame(100, 80), |_| Ok(near)), Ok(Outcome::Stacked));
    }

    #[test]
    fn a_stack_gives_the_same_picture_when_the_stars_are_found_once_outside_it() {
        // review R24: the stack's registration took its own extraction; now the one made for the frame is handed in
        let run = |detected: bool| {
            let mut s = LiveStack::new(3.5, Method::Bilinear, None);
            for shift in [0, 3, 0] {
                let f = starry(shift);
                let outcome = if detected {
                    let det = Detections::new(&f, 100);
                    s.add_detected(f, &det, |_| Ok(pose()))
                } else {
                    s.add(f, |_| Ok(pose()))
                };
                assert_eq!(outcome, Ok(Outcome::Stacked));
            }
            (s.reference_stars.clone(), s.snapshot(0.0, false).unwrap().0.planes)
        };
        let (own, found_once) = (run(false), run(true));
        assert!(own.0.len() > 8, "the fixture must have stars to register with: {}", own.0.len());
        assert_eq!(own.0, found_once.0, "the reference stars");
        assert!(own.1 == found_once.1, "the stacked picture");
    }

    #[test]
    fn the_picture_is_sharper_than_the_plain_mean_of_the_frames() {
        let mut s = LiveStack::new(3.5, Method::Bilinear, None);
        let mut f = frame(100, 80);
        for (x, y) in [(8, 6), (9, 6), (8, 7), (9, 7)] {
            f.pixels[y * W + x] = 3000;
        }
        let raw = crate::debayer::bilinear_grbg(&f.pixels, W, H);
        s.add(f, |_| Ok(pose())).unwrap();
        let (img, _, _) = s.snapshot(0.0, false).unwrap();
        let peak = |i: &Rgb| i.planes[1].iter().cloned().fold(f32::MIN, f32::max);
        assert!(peak(&img) > peak(&raw) * 1.05, "{} against {}", peak(&img), peak(&raw));
    }

    #[test]
    fn an_unsolved_or_non_grbg_frame_is_dropped_and_counted_and_a_different_gain_is_refused() {
        let mut s = LiveStack::new(3.5, Method::Bilinear, None);
        assert_eq!(s.add(frame(100, 80), |_| Err("no_match")), Ok(Outcome::Dropped("no_match")));
        let mut f = frame(100, 80);
        f.header.bayer = Some("RGGB".into());
        assert_eq!(s.add(f, |_| Ok(pose())), Ok(Outcome::Dropped("not_grbg")));
        assert_eq!((s.stacked(), s.dropped()), (0, 2));
        assert_eq!(s.add(frame(100, 81), |_| Ok(pose())), Err(StackError::SizeMismatch));
        assert!(s.snapshot(0.0, false).is_none());
    }

    fn good() -> Quality {
        Quality { stars: 40, width: 2.0, elongation: 1.1, doubled: false }
    }

    /// A stack with five accepted frames, so the gate is judging.
    fn warm() -> LiveStack {
        let mut s = LiveStack::new(3.5, Method::Bilinear, None);
        for _ in 0..crate::gate::WARMUP {
            assert_eq!(s.screen(good()), None);
            s.add(frame(100, 80), |_| Ok(pose())).unwrap();
        }
        s
    }

    #[test]
    fn a_screened_out_frame_is_dropped_and_counted_and_not_stacked() {
        let mut s = warm();
        assert_eq!(s.screen(Quality { stars: 5, ..good() }), Some(Outcome::Dropped("poor_quality")));
        assert_eq!((s.stacked(), s.dropped()), (5, 1));
    }

    #[test]
    fn a_poor_frame_never_becomes_the_reference() {
        let mut s = warm();
        let before = s.reference();
        assert!(before.is_some());
        s.screen(Quality { elongation: 3.0, ..good() });
        assert_eq!(s.reference(), before);
    }

    #[test]
    fn clear_starts_the_gates_warmup_again() {
        let mut s = warm();
        s.clear();
        assert_eq!(s.screen(Quality { stars: 1, ..good() }), None);
    }

    #[test]
    fn clear_starts_over_and_keeps_the_settings() {
        let mut s = LiveStack::new(3.5, Method::Bilinear, None);
        s.add(frame(100, 80), |_| Ok(pose())).unwrap();
        s.clear();
        assert_eq!((s.stacked(), s.dropped(), s.size()), (0, 0, None));
        assert!(s.add(frame(100, 81), |_| Ok(pose())).is_ok(), "a new first frame sets the shape afresh");
        assert_eq!(s.stacked(), 1);
    }

    #[test]
    fn finish_ends_the_stack_and_no_frames_is_an_error() {
        let mut s = LiveStack::new(3.5, Method::Bilinear, None);
        assert_eq!(s.add(frame(100, 80), |_| Ok(pose())), Ok(Outcome::Stacked));
        assert!(s.finish(0.0, false).is_ok());
        assert_eq!(LiveStack::new(3.5, Method::Bilinear, None).finish(0.0, false).unwrap_err(), StackError::NoFrames);
    }

    /// A synthetic sky: gaussian stars on noise, in a frame of the real shape's proportions, shifted by `(dx, dy)` pixels.
    fn sky(dx: f64, dy: f64) -> Frame {
        let (w, h) = (400usize, 600usize);
        let mut px = vec![0u16; w * h];
        let mut seed = 12345u32;
        for v in px.iter_mut() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *v = 1000 + (seed >> 28) as u16;
        }
        for i in 0..60 {
            let (sx, sy) = (30.0 + (i % 8) as f64 * 48.0 + (i * 13 % 11) as f64, 40.0 + (i / 8) as f64 * 70.0 + (i * 7 % 13) as f64);
            let (cx, cy) = (sx + dx, sy + dy);
            for y in (cy as i64 - 6)..(cy as i64 + 7) {
                for x in (cx as i64 - 6)..(cx as i64 + 7) {
                    let r2 = (x as f64 - cx).powi(2) + (y as f64 - cy).powi(2);
                    px[y as usize * w + x as usize] += (4000.0 * (-r2 / (2.0 * 1.6 * 1.6)).exp()) as u16;
                }
            }
        }
        Frame { width: w, height: h, pixels: px, header: Header { bayer: Some("GRBG".into()), gain: Some(80), exptime_s: Some(10.0), ..Header::default() } }
    }

    #[test]
    fn a_frame_the_pose_misplaces_is_put_where_its_stars_are() {
        // the solver says both frames point at the same place; the second one's stars are 2 pixels right and 1.5 up
        let peak = |s: &LiveStack| s.snapshot(0.0, false).unwrap().0.planes[1].iter().cloned().fold(f32::MIN, f32::max);
        let mut one = LiveStack::new(3.5, Method::Bilinear, None);
        one.set_sharpen(false);
        one.add(sky(0.0, 0.0), |_| Ok(pose())).unwrap();
        let mut two = LiveStack::new(3.5, Method::Bilinear, None);
        two.set_sharpen(false);
        two.add(sky(0.0, 0.0), |_| Ok(pose())).unwrap();
        two.add(sky(2.0, -1.5), |_| Ok(pose())).unwrap();
        assert!(peak(&two) > 0.9 * peak(&one), "stacked peak {} against one frame's {}", peak(&two), peak(&one));
    }
}
