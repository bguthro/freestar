# Polar alignment on a wedge under the hand-over (phase 4h)

## Intent

With the hand-over on, the app's polar alignment goes to the stock imager, which has no camera. It is the one stage 4 phase not started.
The owner sets the scope on a wedge, starts alignment in the app, turns the wedge's knobs as the app guides, and ends up aligned.

## Goals, non-goals, anti-goals

- **Goal:** the three-point procedure in equatorial mode (`start_polar_align` without `is_one_star`), as the app drives it.
- **Not now:** the one-star (gyro) procedure and the alt-azimuth three-point calibration. Decided after the recording night shows what the app
  offers in wedge mode. Each would be an addition, not a rework.
- **Failure even if it runs:** an error figure that reads small while the wedge is off; a slew toward the Sun or across the meridian (no flip is
  handled); the site written anywhere but where it already is.

## Approaches

- **In the front, like goto (chosen).** It already asks for a frame and a solve, moves the mount through the guider, sends stock-shaped events
  and applies the Sun rule. Alignment is another sequence of the same steps plus the geometry.
- In `freestar-stackd`: owns the camera and solver but has no mount client.
- Hand the camera back to stock for alignment: little code, but a slow switch that drops the app, and it keeps stock in the loop.

## How it measures

1. Take a frame, solve it, note the time. Rotate about the polar axis only. Three such points.
2. Each solution (J2000) is precessed to the date and turned into azimuth and altitude at its own time, so the sky's own motion drops out. The
   three directions lie on a circle around the mount's axis; the circle's center is the axis.
3. The error is the difference between that axis and the celestial pole as seen (refraction included), split into azimuth and altitude.
4. While the knobs are turned, tracking is off (as stock has it), so the telescope is fixed to the ground. Each frame's position and roll say
   how the camera is turned; the azimuth and height turns that take the third point's frame to this one are solved for, and applied to the
   axis. Nothing is chained, and the knobs can be read wherever the telescope points, the zenith included. A frame that no turn of the two
   knobs explains (a wrong solve, the mount moved) counts as a failed solve.

Precession is not optional: between J2000 and 2026 the pole moved about 9 arcminutes, more than the accuracy wanted.

## When a point does not solve

A run does not end because one picture fails (cloud, a tree, a roof, a lamp, a shaken tripod).

- A failed point is taken again once where it is: what failed may have moved.
- If it fails again, the scope goes to another spot instead: further round the polar axis by half a step, or, where a limit stops that, on the
  other side of the points already solved. Every spot obeys the Sun rule, stays off the meridian and above the horizon, and is at least half a
  step from each solved point, so the circle stays well defined. A spot that failed is not tried again.
- The first point is treated the same way.
- A run has 4 alternate spots in all. When they are used up, or no spot is left that obeys the rules, it ends with `fail` 251 (solve failed)
  and no error figure: two points are never turned into a guess.
- The app is kept in the current point's stage, with `retry_cnt` counting the retries (the status producer carries it). How the app shows it is
  seen on the recording night, if a stock point fails then.
- While the knobs are turned, a failed solve changes nothing. After 5 in a row the app is told it is working, not given the old figure, so
  that a stale figure is not taken for a live one.

The adjustment assumes the azimuth knob turns about the true vertical. On a base that is not level it does not: after taking out a large
azimuth error the figure can read zero with some arcminutes left (about 5' per degree of north-south tilt after 3 degrees of azimuth, in
simulation). So after a large correction the three points are taken again before the alignment is called done.

## What the recording showed (2026-12-27)

The app uses `check_pa_alt` (left with stock: sensors only), `start_polar_align` and `stop_polar_align`; it polls nothing else.
`{restart: true}` runs; `{restart: false}` asks for one fresh reading and ends the adjustment. Events: `3PPA` with the stages `start`, `move1`,
`delay1`, `move2`, `delay2`, `calc3` (with `pa_error`), `calc4` on the re-check; `EqModePA` `working`, then `complete` with `total`, `x`, `y`
repeated while the knobs are turned. `x` is the azimuth error with its sign reversed (not scaled by the latitude), `y` the height error,
degrees. The run starts 15 degrees west of the meridian at the zenith's declination and turns the RA axis alone, eastward, twice.
Run on the recorded solves, this geometry agreed with stock's result within 0.03 degrees.

## Pieces

- `daemons/front/src/polar.rs`: the sequence (states `start`, `exp1`, `solve1`, `calc1`, `move1`, `delay1`, ... as in the spec's stage table),
  stop and pause, events. Reuses the goto's solve and mount calls, the Sun check and `Hub`.
- The geometry, pure functions with no clock or site of their own: precession, fit of the axis, error, update from one later solve. It takes
  `freestar-sun`'s alt/az, which gains precession.
- The site comes from where the Moon goto takes it (the guider). It is never logged, and tests use made-up sites.
- The app's methods: `start_polar_align`, `stop_polar_align`, `pause_polar_align`, `clear_polar_align`, `get_polar_axis`, `get_3p_pa_state`,
  `get_3p_pa_setting`, `set_3p_pa_setting`, `check_pa_alt`, and the three `polar_align_image` methods. Events `EqModePA` and `3PPA`.
  Shapes from `daemons/events/spec/catalog/control/`.
- Refused (with stock's code, not guessed success): alt-azimuth mode and `is_one_star`, which stay with stock until decided.

## Proof

- Host: synthetic sites and a mount model with a known axis error give frames' positions; the fit returns the error within 10 arcseconds, the
  adjustment update tracks a knob turn, failed solves at one, several and all spots retake, move on
  and give up as above, and J2000 input without precession fails the test.
- Unit: after aligning with stock on the first night, ours on the same untouched wedge reads under 5 arcminutes; then a deliberate knob turn
  is reported in the right direction, and a long stack keeps round stars after aligning with ours alone.
