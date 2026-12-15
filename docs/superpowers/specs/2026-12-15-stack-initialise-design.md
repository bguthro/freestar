# The continuous capture's `Initialise` step (design)

Status: proposed 2026-12-15, after the owner's app run showed `Initialise` completing in the same second it started.

## Problem

Under the hand-over, `iscope_start_stack` in continuous-capture mode answers with canned `Initialise` working and complete events
(`daemons/imaging/src/stackd.rs`, "which this does not yet"). Stock's `Initialise` closes the wheel, takes a dark when the library
has no matching master (about 45 s, `DarkLibrary` events), reopens the wheel and runs an auto-focus sweep
(`docs/validation/continuous-capture-on-stock.md`). So frames are stacked uncalibrated when no master exists, and the app sees none
of the wheel, dark or focus progress.

## Goals

- A continuous capture with no matching master takes one, with the wheel closed, then reopens the wheel, then focuses, then stacks.
- The events the app sees match stock's order: `ContinuousExposure` cancel, `Initialise` working, the wheel moves, `DarkLibrary`
  working (when a dark is taken), `AutoFocus` events, `Initialise` complete, then `Stack`.
- With a matching master already in the library, no dark and no wheel move for the dark (stock: the wheel moves still happened in
  the run with a master; we reproduce what the recordings show, see Open facts).

## Non-goals

Polar alignment and goto steps of stock's start (deferred row 4g to 4i), bias and flat frames.

## Where it lives

The wheel is stock's (4700), the camera jobs are stackd's. Only the front sees both, so the **front** runs the sequence for
`iscope_start_stack` while the hand-over is on and the capture mode is continuous:

1. Ask stackd whether a master matches (`get_dark_files` already reads the library; add a `dark_match {exposure_ms}` query that
   uses `darks::pick`).
2. No match: `set_wheel_position [0]` to stock, `start_create_dark` on stackd (same exposure, count 5, as the app's own dark run),
   relay its `DarkLibrary` events, wait for `complete`, `set_wheel_position [1]`.
3. `start_auto_focuse` on stackd (the focus job exists); relay its events; a `fail` (stock: 279 no star) does not stop the stack.
4. Then the existing stack start.

A cancel (`iscope_stop_view`) at any point stops the running job and reopens the wheel. The wheel is always reopened on every exit
path, including a failed dark.

## Approaches

A. The front orchestrates (chosen): it already owns the stock link and the event broadcast; stackd stays free of the wheel.
B. stackd calls the wheel itself: needs a stock client in stackd and a second writer to stock. Rejected.
C. Skip the dark, only fix the events: keeps frames uncalibrated. Rejected.

## My calls (the owner can override)

- Dark parameters: the stack's exposure, count 5, gain 80. Read from stock's own masters on the unit (2026-12-08, 6.3 C and 2.4 C):
  `STACKCNT` 5, `EXPTIME` 10, `GAIN` 80, and the first run's `DarkLibrary` events lasted about 45 s, which is five 10 s frames. The
  masters do not say whether stock's `Initialise` or the app's dark button made them, so the on-unit test confirms it by counting the
  `DarkLibrary` frames of a real stock `Initialise` (no master present).
- Always run auto-focus (stock does).
- A failure of the dark (not the wheel) logs a warning and the stack goes on uncalibrated; a failed wheel close or reopen stops
  with `Stack` fail and the wheel reopened.

## Open facts to settle on the unit first

Stock's event sequence with a matching master present (wheel moves or not, `AutoFocus` always?). To be read from a recorded stock
run (recorder on, stock mode), not guessed.

## Tests

Host: a fake stock and fake stackd sockets in `daemons/front` (the `events.rs` style): no master gives wheel close, dark, wheel
open, focus, stack in order; a master gives no dark; a dark failure reopens the wheel and the stack goes on; a stop mid-dark
reopens the wheel. On the unit: a continuous capture indoors, wheel position read before, during and after.
