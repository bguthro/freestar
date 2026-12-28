# Bias and flat frames on a unit (2026-12-24)

OBSERVED on a Seestar S50 (not the maintainer's unit), indoors, release `0.3.1-924` (the bias and flat commit `28ec1cf` plus that
unit's own release key), installed as a signed package with `freestar install` and confirmed. Hand-over off. The stock world was
stopped by `freestar-camerad`'s own claim; `freestar-stackd` was started by hand with an empty test tile index (this unit has no
solver tiles, and the daemon does not start without an index) and driven on its control socket, so nothing else took its events.
The wheel was moved through the stock imager before the camera daemons started. Design:
`docs/superpowers/specs/2026-12-24-calib-frames-design.md`.

## Stock's own answer

| request (stock imager, loopback 4700) | answer |
|---|---|
| `get_calib_frame`, no params | code 0; `simulate` false; `dark`, `bias` and `flat` each `{"frame_name": "", "enable": false, "frame_size": [0, 0]}` |

This is the shape the spec card gives (READ there, now seen). The unit holds no stock bias or flat file that a search of its
settings folder and album found.

## Wheel closed (position 0)

| step | seen |
|---|---|
| `get_calib_frame` before anything is made | bias and flat empty, `enable` false, `[0, 0]` |
| `start_create_calib_frame {"type": "bias", "customer_library": true}` | code 0; the reply's event is `CreateCalibFrame working` with `exp_us` 1000, `type` `bias` |
| a second start while it runs | 268 `operation is in progress` |
| its events | nine `working` (each `adu` 469), then `complete` at 1837 ms, `adu` 469 |
| the file | `calibration/bias.fit`, 4150080 bytes; `get_calib_frame "bias"` gives it, `enable` true, `[1080, 1920]` |
| `{"type": "flat", "exp_us": 10000}` (no light) | `fail` after 329 ms: `adu` 469, `type` `flat_IR`, code 204 `out of limit`; no file |
| the automatic kind, `{"customer_library": true}` (no light) | `fail` after 6786 ms (the trial exposures ran out), code 204, no custom members; no file |
| a run of 2 s frames, then `stop_func {"name": "CreateCalibFrame"}` | code 0; `cancel` at 3677 ms with no `code`; no file changed; `get_job_state` not working |

## Wheel open (position 1, IR-cut), a light panel over the aperture

| step | seen |
|---|---|
| the automatic kind | nine `working` events with no custom members, `complete` at 1993 ms; `calibration/flat_IR.fit` written. The first trial (10 ms) was inside the window |
| `{"type": "flat"}` | `complete` at 2001 ms: `exp_us` 10000, `adu` 12080, `type` `flat_IR` |
| `get_calib_frame` | bias and flat both named, `enable` true, `[1080, 1920]` |
| `iscope_start_stack` | `get_stack_state` carries `"flat": "flat_IR.fit"` (and `dark` null: no dark at that exposure) |
| `set_calib_frame {"type": "flat", "name": "", "enable": false}` | code 0; `get_calib_frame "flat"` then `enable` false |
| `set_calib_frame ["flat", "flat_IR.fit", 1]` | code 0; `calib.json` reads `{"dark":true,"bias":true,"flat":true}` |

The two masters, read on a workstation (never committed; their headers carry no site keys):

| measure | value |
|---|---|
| bias | mean 469.6, standard deviation 8.6 |
| flat | mean 12062 at 10 ms; site medians after the bias: 13952 and 13888 (the two green sites, (0,0) and (1,1)), 7248 (red), 11280 (blue) |
| gain map | 1st to 99th percentile 0.962 to 1.038; minimum 0.914; no pixel under the 0.2 floor |
| radial fall-off | mean gain 1.002 inside 0.2 of the half-diagonal, 0.998 beyond 0.8; corners 0.996 to 0.998 |

The two green sites agree to 0.5%, which is what GRBG after the rotation predicts. The field is flat to about half a percent, so on
this unit the flat mostly corrects pixel-scale structure.

## Saved sub-frames stacked with the flat

`freestar-stack --flat ... --bias ...`, built for a workstation, on 42 of the unit's saved 10 s sub-frames of one field (every
fourteenth of a night's 1740, taken through the LP filter), against the tile built for that field. No gradient removal, no sharpening.

| run | seen |
|---|---|
| without the flat | 42 of 42 solved and stacked, 4.2 s |
| with the flat and the bias | 42 of 42, 4.3 s |
| the two pictures | flat over plain, pixel by pixel: 0.995 to 1.005 (1st to 99th percentile), at a background of 374 where one count is 0.27%; pixel noise the same (3.15, 4.19, 3.15 in red, green, blue); the background's fall from center to edge the same (0.5% in red) |

So on this unit the flat changes a stack by about half a percent at most, as its own evenness predicted: nothing to see in a
picture. Two limits of this run: the flat was made through the IR-cut filter and the frames through the LP filter, and the saved
sub-frames are not raw. Their background (median 304) is below the sensor's own pedestal (469 in the bias, 489 in stock's 10 s
master dark), so stock had subtracted a dark before it saved them; a first run that also gave `--dark` stock's master came out
black, every background pixel clamped at 0.

## The hot-pixel map (2026-12-27, indoors)

`start_create_hpc` sent to the front twice, scope parked, no view: the wheel went to 0 (`WheelMove`), `CreateHPC working`, then
`complete` after 50 s (five 10 s darks) with `hpc_num` 107 on the second run; the first run's map held 99 pixels. The wheel was back at 1
after each. The map is `<album>/calibration/hpc.bin`. A stack filling the mapped pixels was seen on replayed frames (`replay-on-unit.md`). Not seen: how many of the pixels the two runs
share (the second map replaced the first).

## The cut-off at two temperatures (2026-12-28, indoors)

Five 10 s darks at the stack gain from the camera service, wheel closed, after an idle night; then 15 minutes of streaming and
five more. The sensor temperature stock reports rose only from 25.7 to 26.0 C (it may not be read at the die), but the hot pixels
were about 1.55 times as bright in the second set. Level about 480 and 496, noise about 12 DN in the median of five.

| Pixels over their neighbors by more than | 250 | 500 | 750 | 1000 | 2000 |
|---|---|---|---|---|---|
| cool | 741 | 202 | 160 | 112 | 78 |
| warm | 980 | 575 | 207 | 179 | 93 |

A cool map at 1000 missed 71 of the 179 pixels over 1000 when warm; at 500 it missed none. The cut-off is now 500
(`hpc.rs`; host-tested, the unit still runs 1000 until the next release). One room, one night, a small temperature step: not seen
across seasons.

## Through the front (2026-12-27, indoors, build 1004)

Over the network, wheel closed by `set_wheel_position [0]`: a bias run ended `complete` (1 ms, mean 466); a run with `customer_library`
only (the automatic kind, a flat) ended `fail` 204 `out of limit` in the dark, as it should; `get_calib_frame` named the bias;
`set_calib_frame` switched it off and on; enabling the absent flat was 207; `restore_factory_calib_frame` removed the bias.

## Not seen, and open

- **No live stack with a flat.** With no tiles no frame solved, so the stack daemon only showed that the flat is loaded and named;
  saved frames were stacked with it afterwards (above). A unit whose flat is less even, where the change can be seen, is not seen.
- **A stack start refused 207 three times** out of about fourteen starts that followed a flat run by a second or so (the camera
  open failed; the daemon does not log why). A calibration run in the same state opened the camera, and twelve further rounds did
  not repeat it. Explained later the same day, and not this change's doing: the sensor refuses the first control write of a
  stream that starts a moment after another has stopped, and the camera service gave up at once. A flat run that takes its trial
  frame only happens to end at the right moment. The fix is in the camera service, in a change of its own.
- **Through the front and the app:** not run (the hand-over needs the solver tiles this unit lacks). The 524 refusal in a view
  and the routing are host-tested only.
- **`dark` `enable`:** this build answered `true` with no dark in use, where stock answers `false`; corrected after the run
  (host-tested).
- **`flat_LP`**, a flat that needs its exposure changed (the panel was inside the window at the first trial), and
  `restore_factory_calib_frame` were not run on the unit.
- **Changes made after this run, in review, host-tested only:** the flat is used only with a bias or a dark (the pedestal comes off
  the flat by the bias, else the dark, and off the frame by the dark, else the bias); a stack start reads the calibration again on
  a resume; a bias that has seen light and a flat no gain map can be made of are refused with 204; a new master is switched on;
  the calibration stop cancels no other job. The stack of the run above had the flat and no dark, which is the case the review
  found wrong (the pedestal was divided too); with the change the bias comes off those frames first. That was not run again on a unit.

After the run the stock world was started again, `test_connection` answered, the wheel read 1, and the test stack folder
(59 sub-frames of the panel) was removed. The bias and the flat were left in `calibration/`.

## Hot-pixel map in a stack that has a dark (2026-12-28, D97; build 0.3.1-1015-g3918d36)

Scope indoors, filter wheel closed, so every frame is a dark frame; no arm movement. A second `freestar-stackd` on a temporary album (one dark master,
with or without the unit's 200-pixel `hpc.bin`), 4 frames of 10 s each, `register: identity`; the saved stacks compared at the mapped positions.
Without the map is what a stack with a dark did before D97.

| Master | Map | Mapped pixels over 500 DN above their surroundings | Median at them | Pits over 200 DN | Frame max |
|---|---|---|---|---|---|
| 6.3 C | no | 199 of 200 | +2000 | 0 | 65535 |
| 6.3 C | yes | 0 of 200 | -2 | 0 | 1234 |
| 28.0 C | yes | 0 of 200 | -2 | 0 | 761 |

With the cool master and the map, 481 faint spots over 500 DN remain elsewhere (median peak 627, top 1234); with the warm master, 3. They are warm
pixels neither the map nor a cool master holds (likely under the cut-off at the temperature the map was made; not checked). The stack picks the master
nearest in temperature, so a unit with a warm master uses it then, and a dithered stack's sigma clip takes such pixels out.
