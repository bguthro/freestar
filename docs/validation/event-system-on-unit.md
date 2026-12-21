# The event system on the unit

What was seen on the unit as each daemon moved its emitters to `freestar-events` (design: `docs/superpowers/specs/2026-12-21-event-system-design.md`,
plan: `docs/superpowers/plans/2026-12-21-event-system.md`). No event body is quoted: names and states only.

## Release 740 (view daemon moved), 2026-12-21

- Installed with the scope parked indoors; `current` 740, `pending: no`, hand-over on, `test_connection` answered, wheel 1, focuser 1563.
- `tools/validation/spec_shapes.py control`: 25 checked, 0 with problems.
- Star view through the front (4705): start events `View working`, `ContinuousExposure working`; stop events `ContinuousExposure cancel`,
  `View cancel`, `Setting`, `View cancel`. The same sequence as release 729 to 734.
- The first build failed on a stale `daemons/imaging/Cargo.lock` (imaging depends on the camera crate, which now depends on the events crate; the
  release build uses `--locked`). Any crate that gains the dependency needs its lock refreshed and committed first.

## Release 743 (stack daemon and front moved), 2026-12-21

- Installed with the scope parked indoors; `current` 743, `pending: no`, hand-over on, `test_connection` answered, wheel 1, focuser 1563.
- `spec_shapes.py control`: 25 checked, 0 with problems. Star view start and stop events as in release 740.
- Dark run through the front (wheel closed for it, reopened after): start 0 with `DarkLibrary working` events; a second start 268; stop 0 in
  0.1 s with a `DarkLibrary cancel`; restart 0 in 0.4 s; stop 0 with a `DarkLibrary cancel`. The same as releases 731 to 734.
- Not seen on the unit: the goto, plan and `Initialise` events (a slew needs the owner and a clear sky); they are pinned by the front's host tests,
  which passed unchanged (218 + 66 + 10), and by the crate's schema check of every constructor.

