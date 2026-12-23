# Polar alignment, part 1 (what needs no recording): implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans (inline; no subagents, see CLAUDE.md). Steps use checkboxes.

**Goal:** the geometry and the three-point sequence of polar alignment, tested on the host, and the first night's recording steps.

**Architecture:** precession and refraction go into `freestar-sun`; the geometry is pure functions in `daemons/front/src/polar_math.rs`; the sequence
in `daemons/front/src/polar.rs` runs against a small trait, so it is tested without a mount. Nothing is wired to the app: part 2, written after
the recording night, does events and methods.

**Tech:** Rust, no new dependency. **Spec:** `docs/superpowers/specs/2026-12-23-polar-alignment-design.md`.

## Global constraints

- Tests use made-up sites. The site is never logged.
- No app method changes behavior in part 1.
- `cargo test` and `cargo clippy --all-targets -- -D warnings` clean per crate. American spelling.

## Review focus

- Southern hemisphere: the axis is compared with the south pole and the signs still point the right way (test in Task 2).
- Azimuth wrapping at north: an axis at 359.9 degrees is 0.1 degrees off, not 359.9 (test in Task 2).
- A pointing that cannot measure a knob (near the zenith, or low due east or west) is reported, not turned into a number (test in Task 3).
- Stop during a retry ends the run without another turn (test in Task 4).
- Three nearly coincident points give no axis, not a wild one (test in Task 2).

## Task 1: precession and refraction

**Files:** modify `daemons/sun/src/lib.rs` (tests in the same file).

**Produces:** `pub fn of_date(unix_secs: f64, ra_hours: f64, dec_deg: f64) -> (f64, f64)` (J2000 in, mean of date out, same units);
`pub fn refraction(alt_deg: f64) -> f64` (degrees to add to a true altitude; Saemundsson; 0 below -1).

- [ ] Tests: `precession_moves_the_pole_about_nine_arcminutes_by_2026` (`of_date` at 2026-12-23 of Dec 90 gives Dec 89.85 ± 0.01);
  `precession_matches_a_worked_example` (Meeus example 21.b: theta Persei, to 2028 Nov 13.19, within 5 arcseconds after its proper motion is
  applied to the input); `refraction_is_about_an_arcminute_at_45_degrees` (0.0167 ± 0.002, and 0.48 ± 0.05 at the horizon).
- [ ] Run `cargo test` in `daemons/sun`: fails to compile (no `of_date`).
- [ ] Implement (the rigorous three-angle method, Meeus chapter 21).
- [ ] Tests and clippy pass. Commit `sun: precession to date and refraction`.

## Task 2: the axis from three points

**Files:** create `daemons/front/src/polar_math.rs`; modify `daemons/front/src/lib.rs` (`mod polar_math;`).

**Consumes:** `freestar_sun::{of_date, horizontal, refraction}`.

**Produces:**
- `pub(crate) type Dir = [f64; 3]` (east, north, up), `fn dir(alt_deg, az_deg) -> Dir`, `fn alt_az(d: Dir) -> (f64, f64)`
- `fn seen(unix: f64, site: (f64, f64), ra_hours: f64, dec_deg: f64) -> Dir`: J2000 solve to the direction the telescope points
- `fn axis(points: [Dir; 3], site: (f64, f64)) -> Option<Dir>`: normal of the circle through them, on the pole's side; `None` if any two are
  closer than 5 degrees
- `struct PoleError { az_deg: f64, alt_deg: f64, total_arcsec: f64, x_arcsec: f64, y_arcsec: f64 }`, `fn pole_error(axis: Dir, site) -> PoleError`
  (x is the azimuth difference times cos of the altitude, y the altitude difference, both axis minus pole)

- [ ] Test helper `mount_points(axis_err_az, axis_err_alt, site, unix, offsets) -> [(ra_hours_j2000, dec_deg, unix); 3]`: rotates a boresight about
  a chosen axis in the Earth frame and converts back to J2000 RA and Dec (the inverse of `seen`, in the test only).
- [ ] Tests: `a_known_axis_error_is_returned_within_ten_arcseconds` (errors (0.7, -0.4), (-2.0, 1.5), (0, 0) degrees; sites 45 N and 35 S;
  points 60 s apart); `an_axis_just_west_of_north_wraps` (az_deg -0.1 ± 0.003); `points_too_close_give_no_axis`;
  `without_precession_the_error_is_off_by_arcminutes` (skipping `of_date` changes `total_arcsec` by more than 300).
- [ ] Fails, implement, passes, commit `front: the polar axis from three solved points`.

## Task 3: following the knobs

**Files:** modify `daemons/front/src/polar_math.rs`.

**Produces:** `fn knob_turn(axis: Dir, before: (Dir, f64), after: (Dir, f64)) -> Option<Dir>`: takes the tracking turn about `axis` out of the
`after` point (sidereal rate times the time between them), solves for the azimuth and altitude turns (two unknowns, Newton steps; the altitude
axis is level and square to the axis' azimuth) and returns the new axis; `None` when the two turns move the picture the same way or hardly at
all (smallest singular value under 0.2: near due east or west at any height). Takes `site` for the hemisphere.

- [ ] Tests: `tracking_alone_leaves_the_axis_where_it_was` (a point 10 minutes later from `horizontal` of a fixed star with the axis on the pole:
  moves under 5 arcseconds, which fixes the sign of the tracking turn); `a_knob_turn_is_followed` (turns (0.5, -0.3) degrees: new axis within
  10 arcseconds); `near_the_zenith_the_azimuth_knob_cannot_be_measured` and `due_east_or_west_at_any_height_the_knobs_cannot_be_told_apart` (`None`).
- [ ] Fails, implement, passes, commit `front: follow the wedge knobs from one solve`.

## Task 4: the sequence, with retries

**Files:** create `daemons/front/src/polar.rs`; modify `daemons/front/src/lib.rs` (`mod polar;`).

**Produces:**
- `trait Ops { fn turn_to(&mut self, offset_deg: f64) -> bool; fn take(&mut self) -> Option<(Dir, f64)>; fn allowed(&self, offset_deg: f64) -> bool;
  fn canceled(&self) -> bool; fn retrying(&mut self, count: u32); }`
- `fn next_spot(step: f64, tried: &[f64], good: &[f64], allowed: &dyn Fn(f64) -> bool) -> Option<f64>`
- `enum Stop { Canceled, Solve, Mount }`, `fn measure(ops: &mut dyn Ops, step: f64) -> Result<[(Dir, f64); 3], Stop>`

Offsets are degrees round the polar axis from the start, positive away from the meridian. Planned: 0, `step`, `2 * step`. A failed take is
taken once more in place, then `next_spot`: further on in half steps from the farthest tried, then back past the nearest side, never within half
a step of a good spot, never a tried one, never outside ±180 or where `allowed` says no. At most 4 alternates in a run. `turn_to` false ends
with `Mount`.

- [ ] Tests with a scripted fake: `three_good_points_turn_twice` (turns `[step, 2 step]`); `a_point_that_fails_once_is_retaken_where_it_is`;
  `a_point_that_fails_twice_moves_half_a_step_on` (step 30, the second spot fails twice: turns include 45); `the_first_point_moves_on_too`;
  `a_limit_sends_it_back_past_the_start` (nothing allowed above 60: an alternate is -15); `four_alternates_then_it_gives_up` (`Stop::Solve`,
  `retrying` counted up, no further turn); `stop_during_a_retry_turns_no_more` (`Stop::Canceled`).
- [ ] Fails, implement, passes, commit `front: the three-point sequence with retries`.

## Task 5: the first night's steps

**Files:** modify `docs/validation/night-tests.md`.

- [ ] Add "Recording stock's polar alignment (before part 2)": hand-over off; `handover.sh record on`; wedge and EQ mode from the app; start
  alignment pointing well to the north or south, not near due east or west at any height; follow it to the end once; then once more with a deliberate knob turn during
  adjustment; try pause, cancel and restart; visit every alignment or calibration screen in EQ mode and note what it offers (one-star?); if it
  can be done without risk, cover the lens for one point to see how stock reports a retry. Note stock's final error figure and leave the wedge
  untouched. Then `record off`; the recording stays private on the unit (it holds the site).
- [ ] Commit `docs: polar alignment recording steps`.

## After part 1

Part 2 (events, the app's methods, the front's wiring, the unit run) is planned from the recording.
