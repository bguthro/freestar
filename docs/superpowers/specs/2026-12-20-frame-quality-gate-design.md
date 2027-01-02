# Frame quality gate: design

## Intent

A frame that solves can still be bad (thin cloud, wind, a tracking slip, focus drift). Today only the plate solve gates a frame, so such a frame
stacks at full weight and blurs the result. The owner wants frames judged bad kept out of the stack, and the app's "save failed frames"
setting to decide whether they are still written to the album.

## Goals / non-goals

- A bad frame never enters the stack. It counts as dropped (`dropped_frame`, `frame_errcode` 263) with reason `poor_quality`.
- The two stock flags decide what is written to `<target>_sub`: a frame that stacked is saved if `save_discrete_ok_frame` or
  `save_discrete_frame` is on; a frame that did not stack (poor quality, no solve, not GRBG) is saved only if `save_discrete_frame` is on.
  Stock reports `save_discrete_frame` false and `save_discrete_ok_frame` true by default, so failed frames are not saved until the owner turns it on.
  Flags that cannot be read: save everything, as before.
- Non-goals: options for the thresholds, a score shown to the app, `set_stack_setting` (stock answers 103: the flags live in `get_setting`'s `stack` block and
  are set with `set_setting {"stack":{...}}`, which stock already handles).

## Approaches

1. **Measure in the solver crate, judge in the imaging crate (chosen).** Stars, width and elongation come from the extractor the solver already uses (its
   `m2_xx`, `m2_yy`, `m2_xy` per star); a small pure `Gate` judges against the running medians of accepted frames. Costs a second extraction per frame
   (`shortcut: extract twice; fold into the solve result if the time shows`).
2. Add the measures to `Solved` and `Pose`: one extraction, but 24 `Solve` closures and every `Pose` literal change. Rejected: too wide a diff.
3. Judge from the stacked image's residuals: needs a stack first, late, and costs a debayer per bad frame. Rejected.

## Rule (constants are our guess, to be tuned on the sky)

After 5 accepted frames, a frame is bad if its star count is under 0.5 of the median of accepted frames, or its median star width or median
elongation is over 1.3 times theirs (first 1.5; tightened 2026-12-20 after the sky run: good frames vary by about 5 percent, 200 steps of defocus widen stars 1.4 to 1.5 times). A bad frame is not added to the history and never becomes the reference. From 2026-12-30: a median elongation over 3 is bad at any time, the first five included (a stack of M97 began with the mount still, and stacked its trails).

## Doubled stars (2027-01-01)

A jump of the mount mid-exposure leaves every star twice, each round and narrow, so neither width nor elongation sees it (2026-12-22). `Quality`
carries `doubled`: among the 40 brightest stars, at least 4 pairs share one step (3 to 75 binned pixels, equal within 1.5) and take in half of
the stars. Like the elongation limit it needs no history. A step under 3 binned pixels merges into one long star, which elongation catches.
