# Stack dither (design, awaiting approval)

Date: 2026-12-22. Status: approved 2026-12-22 (approach 1). Built on the host: `daemons/front/src/dither.rs`; the calibration is `dither_speed_per_pixel` in `front.json` (0 = off) and no `scope_sync` is sent until stock's is known.

## Why

Stock dithers a stack: with `stack_dither` `{pix, interval, enable}` set in the app, the imager moves the mount a few pixels every
`interval` good frames, so hot pixels and fixed-pattern noise do not line up across the stack ("walking noise" is the cure's name; the
stack averages them out once the sky moves under them). Under the hand-over `freestar-stackd` runs the stack, nothing reads
`stack_dither`, and the setting is stored by stock and ignored. Our stacks (the 161-frame M81 stack, the mosaics) have no dither at all.

## What stock does (validation `guider-on-unit.md`, 2026-12-08)

- With `stack_dither` on (50 px, every 3 frames) the imager sends `scope_fine_move` and then `scope_sync` in the same second, a few
  seconds after the third good frame. It never sends the guider's `dither`.
- Not known: how `pix` becomes the `speed` pair and `dur_sec` of `scope_fine_move`; whether the offset is random or a fixed pattern; how
  long the imager waits before it takes the next frame. Our guider already implements `scope_fine_move` (altitude compensation, clamp to
  [-16, 16], per-axis rate and timed move), and the front already has `scope_sync`.

## Goals

- The app's dither setting (`enable`, `pix`, `interval`) is honored during a hand-over stack, as stock does.
- A dithered frame that trails or lands mid-move is not stacked.
- Off by default exactly as the setting is (nothing moves unless the app turned it on).

## Non-goals

- Guiding (stock's stack does not guide on the S50). No dither during a mosaic's tile frames (each center is already a separate pointing).
- Tuning the pattern beyond what stock does.

## Approaches

1. **Stock's way, calibrated on the sky.** In the front, while a stack runs, read `stack_dither` from stock (`get_setting`) when the stack
   starts; every `interval` good frames send `scope_fine_move` with a random offset of about `pix` pixels, then `scope_sync` to the target, then
   resume counting. The unknown `pix` to `speed` mapping is measured once at night: a few fine moves of known speed, each solved before and
   after, and the pose shift read from the solver. Parity with stock; no extra solves; needs one night.
2. **Dither by goto.** Same trigger, but send the target's coordinates plus a small random offset through the front's goto (goto, solve, sync).
   Uses only units we know, so it can be built and tested today. Costs a goto and solve loop (tens of seconds) every `interval` frames, and
   the mount settles through its slow approach each time. Frames lost to that are a real cost on a 10 s sub-frame stack.
3. **Dither inside `stackd`.** Rejected: stackd has no mount connection and should not get one.

## Recommendation

Approach 1. It is what stock does and it is cheap per dither. Build it test-first with the mapping behind one constant, ship it with the
setting honored and a fallback of "no dither" if the mapping is not yet calibrated (so a release before the night never moves the mount in
a way nobody measured), then calibrate on the first clear night and set the constant. Approach 2 stays as the fallback if the calibration
shows `scope_fine_move` is too coarse or too slow.

## Open (the builder settles, or the night shows)

- `pix` to `speed`/`dur_sec` mapping and axis signs (night, needs stars).
- Random offset or fixed pattern, and the wait before the next frame (stock trace at the same night).
- How the front tells `stackd` to ignore the frames taken while the mount moves (the frame quality gate already drops trailed frames
  ("too few stars"); a short "settling" mark would avoid counting them as failures).
- Where the front learns the good-frame count: the stack's view state it already maps.
