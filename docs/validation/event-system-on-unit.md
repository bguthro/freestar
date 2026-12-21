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

## Release 747 (guider and updater moved: every daemon is on the crate), 2026-12-21

- Installed with the scope parked indoors; `current` 747, `pending: no`, hand-over on, `test_connection` answered, wheel 1, focuser 1563.
- `spec_shapes.py control`: 25 checked, 0 with problems. `spec_shapes.py guider`: 43 checked, 2 with problems, both stock's own behavior
  recorded earlier (`get_pixel_scale` answers `null`; `scope_get_beep_volume` answers 207, which the spec does not list); nothing new.
- A park through the front: `ScopeHome working` (0 ms) then the reply 0, then `ScopeHome complete`: the guider's movement events from the
  crate's `scope_home`.
- The updater's greeting on 4350 (read only, nothing sent) is the `Version` event with the updater's name.
- Not seen on the unit: guiding, calibration and settle events (no guiding runs indoors); they are pinned by the guider's 186 host tests and by
  the crate's schema check of every constructor. The schema check found the one shape difference of the whole effort: `CalibrationDataFlipped`
  lacked the `Mount` member the spec requires; it is added.
- The guards: with a literal event planted in a daemon, the no-literal test fails; with a registry row removed, the registry test fails.

## Release 751 (the review's fixes), 2026-12-21

- Installed with the scope parked indoors; `current` 751, `pending: no`, hand-over on, wheel 1, focuser 1563.
- `spec_shapes.py control`: 25 checked, 0 problems. `spec_shapes.py guider`: 43 checked, the same two stock-behavior problems as before.
- A star view start and stop: `View working, ContinuousExposure working`, then `ContinuousExposure cancel, View cancel, Setting, View cancel`: unchanged.
- A scenery view start and stop: `ScopeTrack off, WheelMove start, WheelMove complete, View working, RTSP working`, then `RTSP cancel, View cancel, Setting, View cancel`. The `View` event has `cam_id`, `exp_ms`, `lapse_ms`, `manual_exp`, `mode`, `port`, `route`, `state` and `timelapse`; `get_view_state` during the view has the same members except `Event` and `route`, with `stage` and the `RTSP` object.
- Not run: `Initialise working` and the Moon `AutoFocus fail` (they need a stack start and a Moon goto); the front's test pins their member order.

