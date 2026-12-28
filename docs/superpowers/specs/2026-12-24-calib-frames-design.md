# Bias and flat frames (stage 4e): design

Closes the bias and flat part of D39. Until now `freestar-stackd` made and used dark masters only; the four calibration-frame
methods went to the stock imager, which has no camera under the hand-over.

## Evidence

- The method and event shapes are the seestar-spec cards (`start_create_calib_frame`, `get_calib_frame`, `set_calib_frame`,
  `restore_factory_calib_frame`, event `CreateCalibFrame`), all READ from static analysis, none observed on a unit.
- Stock keeps one bias and one flat per filter under fixed names (`bias`, `flat_IR`, `flat_LP`, the event's `type` values); the
  stored selection that `get_calib_frame` reports is separate from what it loads.
- The app sends `start_create_calib_frame` with `{"customer_library": true}` only (the automatic kind) and
  `restore_factory_calib_frame` with no params (spec notes). No app run of either has been recorded here.

## What is built

**Library (`freestar_imaging`).**

- `calibrate::flat_gain(flat, bias) -> Flat`: the bias (if any) is subtracted from the master flat, then each of the four Bayer
  sites is divided by its own median. The map corrects vignetting and dust and leaves the color balance alone. A site whose
  median is 0 is `flat_too_dark`.
- `calibrate::divide(frame, &Flat)`: each pixel divided by its gain, rounded, clamped to 16 bits. A gain under 0.2 (a dead pixel,
  a hard shadow) leaves the pixel as it is, so nothing is amplified fivefold or more.
- `LiveStack::set_flat`: applied to every frame after the dark, before the debayer. A flat of another size refuses the frame, as
  a dark does.
- `calib`: the files, `<album>/calibration/bias.fit`, `flat_IR.fit`, `flat_LP.fit` (a new master replaces the old one, by a
  rename), and `calib.json` with the three enable flags (`dark`, `bias`, `flat`; all true when the file is absent).

**`freestar-stackd`.**

- `start_create_calib_frame`: `type` `"bias"` makes a bias, any other string a flat for the filter in place, no `type` the
  automatic kind, which here is a flat with automatic exposure. `exp_us` missing or negative chooses the exposure: 1 ms for a
  bias; for a flat, trial frames from 10 ms until the mean is inside the window (at most 6, between 200 us and 5 s). Nine frames,
  each checked against the ADU window (`adu_min`, `adu_max`; flat 10000 to 40000, bias 0 to 4096; a custom window must satisfy
  0 <= min <= max <= 60000 or the reply is 204). The master is the median. Events `CreateCalibFrame`: `working` per frame, then
  `complete`, `fail` (204 `out of limit` for a frame outside the window, 207 otherwise) or `cancel`; with a `type` in the request
  they carry `exp_us`, `adu` and `type`. `wide_cam` true is 210; a `customer_library` that is not a boolean or integer is 106.
  A second run is 268; another job holding the camera is 203.
- `stop_func {"name": "CreateCalibFrame"}` cancels it.
- `get_calib_frame` (all three, or one by a string or `[string]` selector; 105 and 209 as the spec). `frame_name` is our fixed
  file for bias and flat (the flat of the filter in place) and the dark of the last stack; `frame_size` is read from the file.
- `set_calib_frame {type, name, enable}` (or the array form) stores the enable flag. The name is not used: Freestar's files have
  fixed names. Enabling a bias or flat that does not exist is 207; a working stack is 259.
- `restore_factory_calib_frame`: Freestar has no factory frames, so it removes the bias and flats and answers `{"value": 1}`
  (no flat left); 524 while a job works.
- A stack start loads the flat for its filter, if `flat` is enabled and the file reads, with the bias if `bias` is enabled and
  there is one; `get_stack_state` carries `flat` beside `dark`. A disabled `dark` starts the stack without one.

**`freestar-stack`.** `--flat FILE [--bias FILE]` divides saved sub-frames by a master flat, as the live stack does.

**`freestar-front`.** The four methods join `stack-routes.json`; `stop_func` named `CreateCalibFrame` goes to the stack daemon;
`start_create_calib_frame` is refused 524 while a view works and takes the camera from an idle view, both as a dark run does.

## Decisions

1. **One library, fixed names.** `customer_library` is accepted and ignored: there is no factory library to keep apart.
2. **The flat is normalized per Bayer site**, so a tinted panel does not change the picture's color.
3. **The bias is used only to make the gain map.** A light frame's bias is already in its dark.
4. **A flat is on by default once it exists.** `set_calib_frame flat ... false` turns it off; `restore_factory_calib_frame` removes it.
5. **Saved sub-frames stay raw**, as with darks; only the stack is calibrated.

## Not built (deferred)

- The automatic kind as a sequence run by the front (close the wheel, bias, open it, flat). Here the wheel is the caller's.
- `start_exposure` frame types.

## The hot-pixel map (added 2026-12-27)

Stock's `start_create_hpc` closes the wheel, makes a correction and puts the wheel back; what its correction is, is not known. Ours: the
pixels of the median of five 10 s darks that stand more than 1000 DN above their four neighbors of the same color, kept in
`calibration/hpc.bin` on the sensor's own frame. A stack with no dark fills them from those neighbors; with a dark there is nothing to
fill. The front runs the wheel, as for a dark. The threshold is to be checked against a unit's darks.

## Proof

Host tests (synthetic vignette removed from a stack; the job, its window refusal and the methods against a fake camera). On the
unit: a bias with the wheel closed, a flat against a light panel, a stack that names the flat, and the refusals; recorded in
`docs/validation/calib-frames-on-unit.md`.
