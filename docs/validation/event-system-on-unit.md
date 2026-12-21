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
