# The continuous capture's `Initialise` step (design)

Status: proposed 2026-12-15, after the owner's app run showed `Initialise` completing in the same second it started.

## Problem

Under the hand-over, `iscope_start_stack` in continuous-capture mode answers with canned `Initialise` working and complete events
(`daemons/imaging/src/stackd.rs`, "which this does not yet"). Stock's `Initialise` closes the wheel, takes a dark when the library
has no matching master (about 45 s, `DarkLibrary` events), reopens the wheel and runs an auto-focus sweep
(`docs/validation/continuous-capture-on-stock.md`). So frames are stacked uncalibrated when no master exists, and the app sees none
of the wheel, dark or focus progress.

## What stock does (recorded on the unit 2026-12-15, stock mode, recorder on, arm open)

Two cases, from two continuous captures of 5 frames at 10 s:

| Case | Events before `Stack working` |
|---|---|
| A matching master exists | `ContinuousExposure` cancel, `View` working, `Initialise` working, `WheelMove` (close, open), `AutoFocus` (a sweep of `FocuserMove` and `Exposure`, ending `fail` with no stars), `Initialise` complete |
| No matching master (the 10 s folder moved aside) | `ContinuousExposure` cancel, `View` working, `DarkLibrary` working, `WheelMove` close, `DarkLibrary` working with `percent` 1 to 100 (about 100 events, `lapse_ms` to about 57 s), `WheelMove` open, `DarkLibrary` complete (`lapse_ms` about 59.5 s). **No `Initialise` and no auto-focus.** |

The new master stock wrote: `MasterDark_5_10.0s_20.4C_<stamp>.fit`, `STACKCNT` 5, `EXPTIME` 10, `GAIN` 80. So stock's dark is 5 frames
at the stack's exposure, gain 80 (what the earlier version of this note inferred from older masters). The `DarkLibrary` events carry
`lapse_ms` and `percent`, route `["View"]`. The old note in `continuous-capture-on-stock.md` (a `DarkLibrary` run inside `Initialise`)
was one observation; this is the second, and shows the two cases above. The library was restored afterwards with stock's new master kept.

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
2. No match (stock: this replaces `Initialise` and the auto-focus, see above): `set_wheel_position [0]` to stock, `start_create_dark` on stackd (same exposure, count 5, as the app's own dark run),
   relay its `DarkLibrary` events, wait for `complete`, `set_wheel_position [1]`.
3. A match: stock runs `Initialise` with the wheel close and open and an auto-focus; run `start_auto_focuse` on stackd (the focus job exists), relay its events; a `fail` (stock: 279 no star) does not stop the stack.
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
- Auto-focus only in the master-present case (that is what stock does).
- A failure of the dark (not the wheel) logs a warning and the stack goes on uncalibrated; a failed wheel close or reopen stops
  with `Stack` fail and the wheel reopened.

## Open facts

None that block the build. Not recorded: the `Initialise` and `AutoFocus` event fields in full (names and states are in the table; the
build reads the field values from the stock `AutoFocus` events it already mirrors in `start_auto_focuse`).

## Tests

Host: a fake stock and fake stackd sockets in `daemons/front` (the `events.rs` style): no master gives wheel close, dark, wheel
open, focus, stack in order; a master gives no dark; a dark failure reopens the wheel and the stack goes on; a stop mid-dark
reopens the wheel. On the unit: a continuous capture indoors, wheel position read before, during and after.

## Every stack, and the stop (2026-12-15, after the app's record button)

Recorded on stock: the Live tab's record button is `iscope_start_stack {"restart": true}` with the same opening steps as a continuous capture, then per frame the `Exposure` events and `Stack` `frame_complete`; its stop is `iscope_stop_view {"stage": "Stack"}`, after which the live view goes on. So the opening steps and the per-frame events apply to every stack, and the front ends the stack on any `iscope_stop_view` (restarting the view for stage `Stack`). Before this, the stop reached only the view daemon and the stack ran on, holding the camera.

**Correction after the app runs (releases 459 to 462).** A normal stack with a master goes straight to stacking, with no opening steps (stock does that once it has initialised); continuous capture keeps them, and a normal stack with no master still takes the dark. What the app needs for its stop button: the `ContinuousExposure cancel` and `View working` events at the start, and at each frame the next exposure announced before a `frame_complete` that has `lapse_ms` and no `route`. With the earlier shapes the button stayed dimmed, then turned back into record at the first frame.

