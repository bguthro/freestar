# Goto when the mount's azimuth is far off (design)

Approved by the owner 2026-12-17 ("Yes", after the night run, `docs/validation/night-2026-12-17.md`).

## Intent

On the first clear night the mount's azimuth was 226 degrees from the truth (the scope was set down on another heading). The goto
solves each frame with the mount's own pointing as the hint, so it found nothing and ended 251; tracking then ran on the wrong model and
every stack frame trailed. A `scope_sync` to a blind solve repaired it. Stock does that itself: solve, `AutoGotoStep fail`, goto, solve.

## Design

- The solver can run stock's astrometry.net **wide**: `Astrometry.radius_deg` (15 as now; 180 for the wide run) and
  `RunOptions.blind` (skip the tile, go straight to astrometry.net; used with the wide radius).
- `freestar-stackd` holds a second solver closure for it (`StackService::with_wide_solve`) and `solve_frame` takes `"wide": true`.
- The goto loop: when the hinted solve fails, or lands more than `WRONG_SOLVE_DEG` from the target, **once per goto** it saves a new frame and
  asks for a wide solve. A wide solve is a real astrometry.net solve (not a guess), so the mount is synced to it however far it is (the
  sum of the sync distances is not counted against `WRONG_SOLVE_DEG` for this one), and the loop goes again. The goto after it must
  centre within `WRONG_SOLVE_DEG` with the hinted solve, as now; if it does not, the goto ends 251 as today. No wide solve gives 251 as today.
- The events are stock's: the failed first step is `AutoGotoStep fail 251` (as stock's), then the goto goes round again.

## Non-goals / anti-goals

No blind solve for stacking (`no_hint` stays a drop); no sync to a wide solve more than once per goto; nothing is sent outside the unit.
The Sun rule is unchanged (it is checked before every slew, corrections included).

## Proof

Host tests (fake solve-field, a fake wide closure, a fake mount); then on the unit a goto with a mount deliberately synced wrong.
