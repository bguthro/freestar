# Goto under the camera hand-over

Written 2026-12-16. Status: draft for the owner's approval. Follows the [switch-over design](2026-12-14-switch-over-design.md).

## Intent

The app's goto (`iscope_start_view` with `target_ra_dec` and `target_name`) should put the target in the middle of the picture, as stock's
does, while Freestar owns the camera. Today it is refused (before that, it answered success and did not move). Mosaic and plans need goto.

## Goals

- The mount moves to the target; where the plate solver has a tile for that sky, the pointing is measured and corrected until the target
  is centered.
- The app sees stock's events (`AutoGoto` and its steps), can stop it, and gets the live view on the target afterwards.
- A goto near the Sun is refused before anything moves.

## Not in this design

Mosaic, plans, polar alignment, planet and Moon targets (no star field to solve), a whole-sky tile set.

## Approaches

1. **Move, measure and correct** (chosen by the owner).
2. Move only. Quick, but the target may be off-center or out of frame.
3. Refuse. Done already, and stays the answer when the guider cannot move.

## How it works

1. **Refuse early:** a target within 30 degrees of the Sun (my call; the Sun's RA/Dec needs only the time, never the site). Nothing in
   the guider or the front checks this today, so the check is new and comes first, before every slew, the corrections included.
2. **Front runs the job**, as it runs the stack's opening steps: stop whatever uses the camera, start the star view, `scope_goto` on the
   guider (which already turns tracking on and reports `ScopeGoto`), wait for it to finish.
3. **Measure:** viewd keeps the live view running and writes the newest raw frame to `/run/freestar` on request; stackd, which already
   has the solver, solves it with the target as the hint.
4. **Correct:** if the center is more than 0.1 degrees from the target (my call; the picture is about 0.7 by 1.3 degrees),
   `scope_sync` to the solved position and `scope_goto` again, at most 3 times (my call). Coordinates are of date on the mount and J2000
   in the solver; `epoch.rs` needs the way back.
5. **Stop** (`iscope_stop_view` with `stage: "AutoGoto"`): stop the mount and end the job.
6. **Where there is no tile**, or the solve fails: the goto still ends on the target's coordinates, and the app is told it was not
   centered, with stock's solve-failure code.

## Sky coverage

The unit holds 8 of the 768 solver tiles (nside 8), about 200 MB: roughly 1% of the sky, the fields imaged so far. Centering works only
there. A tile takes about 15 minutes to build on the Mac and 14 to 24 MB on the unit, so everything is about 8 days of building and
15 GB; a region (a list of targets) is much less. **Which tiles to build is a separate step** (my call), and `tools` for building one already
exist.

## Proof

- Host tests with a fake mount, camera and solver: convergence, no tile, solve failure, stop, the Sun refusal, the mount refusing
  (below horizon, moving).
- **Before the events are written:** one stock goto recorded with the hand-over off, to copy `AutoGoto`'s shapes. It moves the mount,
  and if it is to succeed it needs stars.
- On the unit, indoors: the slew, stop and refusals. Under stars: centering, and the app's screen following it.
