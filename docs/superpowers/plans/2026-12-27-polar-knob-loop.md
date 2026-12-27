# Polar alignment: the knob-adjustment loop

**Goal:** after the three points, keep solving while the wedge knobs are turned, and report the remaining error. Host-tested only; nothing is wired to the app.

**Spec:** `docs/superpowers/specs/2026-12-23-polar-alignment-design.md`. **Code:** `daemons/front/src/polar.rs`, geometry from `polar_math.rs`. No new files or dependencies.

The app starts and stops an alignment and shows the error; the knobs are turned by hand; the scope takes and solves the frames. This plan is only
the calculation. The app's side needs one stock alignment recorded from the app (hand-over off, recorder on) and is planned from it.

## Tasks (done 2026-12-27)

- [x] `measure` also returns how far round each point was taken.
- [x] `measurable_spot`: the offset nearest the third point where both knobs can be told apart, now and after half an hour of tracking.
- [x] `adjust`: reports after every frame; chains the axis from good frame to good frame; 5 failures in a row mark the figure stale; a jump over 5 degrees needs a second frame; runs until stopped.
- [x] README, STATUS, D09.
- [x] Review fixes: the first frame after a move is checked; only a measurable frame is measured from; rules applied while tracking and along a move; a turn that does not fit, or over 10 degrees, gives no figure.

## Then, the same day, from a recording of a stock run

- [x] `solve_frame` answers the roll of date.
- [x] The knobs measured from the frame's position and roll, tracking off; the measurable-spot search and the move checks removed (they replace the two tasks above them).
- [x] `3PPA` and `EqModePA` builders; `polar_run.rs` wires `start_polar_align` and `stop_polar_align`.
- [ ] The run on the sky.

First written without the recording, when not in scope: the app's methods and events, stock's stage names, how a run finishes, the sky proof. The 5-degree, 5-failure and half-hour figures are choices, not measurements.
