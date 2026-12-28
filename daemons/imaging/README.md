# freestar-imaging: freestar-stack, freestar-stackd, freestar-focus, freestar-mosaic

This crate has three binaries: the command `freestar-stack` (below), the live stack service `freestar-stackd` and the focuser command
`freestar-focus` (both after it).

## freestar-stack

Stage 4a of the imaging takeover (`docs/superpowers/plans/2026-12-11-imaging-stage4.md`): stack saved Seestar sub-frames into
stock's file shape. A command, not a service; nothing starts it.

    freestar-stack --out DIR [--dark FILE] [--flat FILE [--bias FILE]] [--tiles DIR] [--hint RA,DEC] [--kappa F] [--no-gradient] [--crop] [--progress] [--debayer bilinear|mhc] [--hot FILE] [--trails|--streaks] FRAME...

For each frame: read it (16-bit, `BZERO` 32768, Bayer `GRBG`), solve it with `freestar-solve`'s library (the tiles in
`/boot/Image/freestar/solver/` by default), subtract the dark if one is given, divide by the flat if one is given (`--flat`, a master flat made into a gain map with the `--bias` master subtracted first; a flat of another size refuses the run, and `--bias` without `--flat` is a usage error), debayer (bilinear), warp it onto the first
solved frame from the two solutions (center, roll, scale; no separate star matcher), and add it to a running mean with
per-pixel sigma clipping (`--kappa`, default 3.5; from the fourth sample of a pixel on, with the spread never below the frame noise measured from the first two frames; at the fourth sample the brightest of the four is taken out again if the other three disown it, so a satellite or plane in the first frames does not stay), then scales red and blue so the three channel medians (the sky) are equal, as stock's stacks are (the stars' red and blue are multiplied with them, and the sharpening multiplies each plane's light above its sky by what it did to the luminance, so a star keeps its color out to its wings, and only within 8 px of light that stands 6 spreads above the sky, so the sky's noise away from every star is left as the stack made it; no pixel is left with less than four tenths of its light above the sky, what that puts back being taken off the gain of the cores within 8 px of it, in proportion to what each was given, so a star with a halo wider than the kernel has no dark ring inside it; a sky within 2 noise widths of zero is shifted instead, mixing into the scale up to 6, and the scale is held to 5 with a shift making up the rest; `docs/validation/stack-color.md`), and subtracts the background gradient (a quadratic surface fitted to the block medians of 64 px, each channel's median kept; a block that sits above the surface, a cluster or a nebula, is left out of the fit, so an object's glow a few hundred pixels wide stays in the picture, where the earlier model, the block medians joined bilinearly, took it out with the sky; `--no-gradient` leaves it).

`--debayer mhc` uses the Malvar-He-Cutler filters: sharper cores but more noise; bilinear (the default) gave the better signal-to-noise on the unit's test set.

`--trails` makes a star trails picture instead: the brightest value of every pixel on the raw mosaic (after the dark and flat), color-balanced
and gradient-subtracted. Nothing is solved or registered. Stars trail as far as they moved on the sensor: a tracked session gives the
squiggles of its dithering and drift; long trails need frames taken with tracking off.

`--streaks` makes the registered stack with what the clip takes out put back: a pixel whose brightest sample stands more than 5 spreads above
the stacked value in two or more colors shows that sample (satellites, planes, meteors). Smeared frames are left out, by the live stack's
quality gate. A record of the brightest samples takes 12 MB more.

Both write `Trails_` or `Streaks_<n>_<first frame>.fit` with a `.jpg` and `_thn.jpg` beside it (`docs/validation/stack-on-unit.md`; run on a
host on a unit's frames, not yet on the unit). Sub-frames Freestar saved carry no position: give `--hint RA,DEC` (not needed for `--trails`).
`--hot FILE` fills the pixels of the unit's hot-pixel map (`/boot/Image/calibration/hpc.bin`) in frames given no `--dark`.

`--crop` trims the edges where the frames do not overlap (a pixel must be in half the frames, an edge row or column 98% such pixels), so the output is smaller than 1080 x 1920; without it the shape is stock's.

Output: `DIR/Stacked_<n>_<first frame's name>.fit`, 1080 x 1920 x 3 planes, 16-bit, `BZERO` 32768, `STACKCNT`, `TOTALEXP`,
`EXPTIME`, `GAIN`, `IMAGETYP` `Light`. No position, time or site card is written. One JSON line on stdout:

    {"ok":true,"file":"...","stacked":7,"rejected_px":123,"skipped":[{"file":"...","reason":"no_match"}],"t_ms":9000}

A frame that cannot be read (`bad_fits`), is not GRBG (`not_grbg`) or does not solve (the solver's reason) is skipped and
named, never stacked unregistered. Frames of a different size, exposure or gain, or a dark of another size, refuse the run
(`size_mismatch`). With `--progress` a line per frame goes to stderr as the run reads it (`freestar-stack: frame 37 of 580, 36 solved`: a 580-frame stack takes about half an hour on the unit); stdout stays the one JSON line. Failures print `{"ok":false,"reason":...}` and exit 1; a usage error or an unreadable tile index exits 2.
An existing output file is never overwritten (`exists`). It never writes under `/boot/Image/MyWorks`.

Memory: a mean, a squared-deviation sum and a count for each of three planes (about 62 MB at 1080 x 1920; 12 MB more until the eighth frame, for the early peaks) plus the frame in
flight.

Compare with stock's own stack of the same sub-frames: `python -m imaging.compare_stacks OURS.fit STOCK.fit` (in `tools/`).

## freestar-stackd (stage 4d)

`freestar-stackd [--album DIR] [--tiles DIR] [--camera SOCKET] [--control SOCKET] [--metrics ADDR] [--otlp URL]` is the live stack: the service With `--otlp` each stacked frame is one trace: `frame`, with `capture`, `stack` (the star search and the add; `solve` inside it), `save_sub` (the sub-frame file) and `preview` (the picture the app shows) under it. The preview is made before the frame's events, unless making it and the rest of the frame take longer than the exposure: then it is made behind the stack, frames that arrive meanwhile get none of their own, and the app is served the one before (the last frame of a continuous capture and of a stack whose camera failed is still drawn). A start (or `prepare_stack`) that names no `exposure_ms`, as the app's does, takes stock's `exp_ms.stack_l`, else 10 s.
behind the app's record button and the stacks of view plans and mosaics. It takes frames from `freestar-camerad`, solves each one
(`freestar-solve`'s library, with stock's astrometry.net as the fallback for a sky with no tile; a unit with no `tiles.json` at all starts, says so once, and solves every frame that way, while an index that is there but cannot be read is still exit 2; a camera open that fails is logged with its reason, since the reply only says 207), registers it onto the first frame from the two
poses (then moved by the median offset of the frame's stars from the first frame's, when at least 5 match within 4 pixels), and grows the stack. Before the solve each frame is judged by its star count, star width and star roundness against the frames stacked so far
(`freestar-solver`'s `frame_quality`; `gate.rs`): after 5 frames, one with under half the median star count, or a median star width or elongation over 1.3 times the
median, is dropped as `poor_quality` (`frame_errcode` 263, counted in `dropped_frame`) and never stacked (each stacked frame is binned and searched for stars once, for 100 at most: the gate takes all of them, the solver and the registration the brightest 60); the width figure was tuned on the sky (good frames of one field vary by about 5 percent, 200 steps of defocus widen the stars 1.4 to 1.5 times), the elongation figure has not been seen against real trailing. A frame whose solved center falls outside the first frame is dropped as `off_target` (the scope has left the field). Each frame's sky level is shifted to the first frame's before it is added, so a sky that brightens leaves no step where only some frames cover (seen on the sky 2026-12-26). It saves each sub-frame as `MyWorks/<target>_sub/Light_<target>_<exposure>s_<filter>_<stamp>.fit` and the stack as
`MyWorks/<target>/Stacked_<n>_<target>_<exposure>s_<filter>_<first stamp>.fit`, as stock does, with a `.jpg` and a `_thn.jpg` beside it (the image filer's stretch;
`_thn.jpg` follows its `thumbnails` setting). Which sub-frames are saved follows the app's two stack flags, read from stock's `get_setting` when a stack starts:
a frame that stacked is saved if `save_discrete_ok_frame` or `save_discrete_frame` is on, one that did not (poor quality, no solve, not GRBG) only if
`save_discrete_frame` is on; flags that cannot be read keep every frame. It answers on a Unix socket (default
`/run/freestar/stack.sock`): `iscope_start_stack`, `iscope_stop_stack`, `get_stack_state` (it names the stack's `target_name`), `save_stack`, `solve_frame` (one frame, for the
front's goto and polar alignment: `{ra, dec, roll}` of date; a `wide` solve searches the whole sky), `find_disc` (where the Moon's bright disc is in the frame the view daemon saved, for the
front's Moon centering: `{found, cx, cy, area, touches_edge, width, height}`; the frame is used up; `disc.rs`), `start_auto_focuse`, `mount_moving` `{moving}` (the front around a
dither step: a frame whose exposure overlaps the move is left out, neither stacked, saved nor counted), the dark-library methods and `poll_events` (the events since the last
poll, which the front passes to the app; while a frame is being added to the stack, a few seconds on the unit, `get_stack_state` answers as of just before it and `poll_events` answers empty, so neither waits; a poll whose client has already hung up is not answered, and events a reply could not deliver are kept for the next poll). A dark run whose master reads more than 32 DN apart between the four color sites, or above 16384 on any of them, has seen light: it ends in `DarkLibrary fail` with `light_in_dark` and writes nothing. A dark, exposure or focus run cuts its camera connection when it ends (before its last event), and a stop cuts it at once; the camera service serves one client at a time, so a connection left open would hold the next client back for tens of seconds. Bias and flat frames (`calib.rs`, design `docs/superpowers/specs/2026-12-24-calib-frames-design.md`; made and loaded by a stack on a unit, and run through the front, `docs/validation/calib-frames-on-unit.md`; not yet run from the app): `start_create_calib_frame` makes a bias (`type` `"bias"`, 1 ms unless `exp_us` is given; the camera must be dark) or a flat for the filter in place (any other `type`, or none, the app's automatic kind; the camera must see an even light, and without an `exp_us` trial frames find an exposure whose mean is inside the window). Nine frames, each with its mean ADU inside `adu_min` to `adu_max` (flat 10000 to 40000, bias 0 to 4096; a custom window outside 0 to 60000 is 204), else the run ends in `CreateCalibFrame fail` 204 `out of limit`; the median is written as `<album>/calibration/bias.fit`, `flat_IR.fit` or `flat_LP.fit`, in place of the one before, and switched on whatever its flag was. A bias whose four color sites read apart as a lit dark's do (the dark run's check), or a flat no gain map can be made of, is 204 too and writes nothing. With a `type` the events carry `exp_us`, `adu` and `type`. `stop_func` named `CreateCalibFrame` cancels it, and no other job; `wide_cam` true is 210; a second run is 268. A stack start, a resumed one too, loads the dark and the flat of its filter and divides every frame by the flat after the dark (each Bayer site normalized by its own median; a gain under 0.2 leaves the pixel alone), and `get_stack_state` names it in `flat`. The flat needs a bias or a dark: the pedestal comes off the flat (by the bias, else the dark) and off the frame (by the dark, else the bias), and with neither master the flat is left out, since dividing the pedestal would brighten the corners; a flat that cannot be made into a gain map is logged and left out; saved sub-frames stay raw. `get_calib_frame` reports the three frames (or one by a string or `[string]` selector: 105 for another shape, 209 for an unknown type), `set_calib_frame {type, name, enable}` (or the array form) switches the dark, bias or flat on or off for the stacks to come (flags in `calibration/calib.json`, all on by default; the name is not used, since our files have fixed names; enabling a frame that does not exist is 207, a working stack 259), and `restore_factory_calib_frame` removes the bias and flats and answers `{"value": 1}` (there are no factory frames; 524 while a job works). `start_create_hpc` (the hot-pixel map, `hpc.rs`; seen on a unit, `docs/validation/calib-frames-on-unit.md`, the filling-in on replayed frames, `replay-on-unit.md`): five 10 s darks (the camera must be dark; the front closes the wheel), and every pixel of their median more than 500 DN above its neighbors of the same color goes into `<album>/calibration/hpc.bin`. A stack with no dark then fills those pixels from the neighbors before it solves and adds a frame (saved sub-frames stay raw); a stack with a dark needs no map, the dark takes them off. The run sends `CreateHPC` `working`, then `complete` with `hpc_num`, `fail` 207 (a lit sensor is `light_in_dark`, and nothing is written) or `cancel` (`stop_func` named `CreateHPC`). A start may carry `until` (unix seconds): the stack then ends itself at that time, saved and reported as a stop is (a plan sends it, D90). A second `iscope_start_stack` while a stack runs is refused with 259 `stack is already running`, the spec's code; a second dark or focus run is 268 `operation is in progress` (stock's answer to a second dark, seen); a stack start while a dark or focus run has the camera is 203. The front maps stock's method names onto these while the camera hand-over is on. Run on stars on the
unit: 35 of 35 frames solved and stacked (2026-12-12), and a 75-minute stack through the front took 458 of 459 frames with none dropped
(2026-12-18). Evidence: `docs/validation/stack-on-unit.md`, `docs/validation/night-2026-12-18.md`.

The saved files carry stock's cards where Freestar has a source for them. A sub-frame has `FILTER` (`IRCUT` or `LP`), `OBJECT`, `INSTRUME`, `EXPOSURE`,
`GAIN` and the optics; a stack adds the plate solution of its reference frame (`CTYPE`, `CRVAL`, `CRPIX`, the `CD` matrix, no SIP terms).
Never written: the site, `RA`, `DEC` and `DATE-OBS`.

## freestar-focus

`freestar-focus status | move POSITION` reads or moves the focuser through the open `eaf` driver (0 to 2600; stock's imager must be stopped). The
star auto-focus sweep itself runs inside `freestar-stackd` (`start_auto_focuse`): it reaches every position from above, drops the 5 frames the camera may have queued before the move (a failed read ends the run with `fail`, `camera`), takes the focus measure at
each and moves to the best fit (a position with fewer than 5 measurable stars is skipped, and it fails with 279 when fewer than 3 positions measure); seen on stars 2026-12-18 (a dense field in 19 s). Evidence: `docs/validation/focuser-on-unit.md`.

Events: every `Stack`, `Exposure`, `DarkLibrary`, `CreateCalibFrame`, `CreateHPC` and `AutoFocus` event the stack daemon sends comes from a constructor in `daemons/events` (`stack.rs`), checked on the host against the spec's schemas; the daemon adds none by hand.

## freestar-mosaic

`freestar-mosaic ALBUM NAME` (`src/mosaic.rs`) joins the newest stack of each `ALBUM/MyWorks/NAME_tile_*` folder into one picture,
`MyWorks/NAME_mosaic/Stacked_<frames>_NAME_mosaic_<exposure>s_<filter>_<stamp>.fit` with its `.jpg` and `_thn.jpg`, and prints that name. Each tile's pose comes from its
stack's WCS cards (a file with none is skipped); the canvas is north up at the tiles' scale, its tangent point at the middle of their footprints, binned by a whole number
above 10 million pixels. Each tile's per-plane median is first shifted to the first tile's (haze lifts one tile above its neighbor and would show as a step at the seam). Every canvas pixel is the weighted mean of the tiles that reach it (bilinear, weight rising over 60 pixels from a tile's edge, a warp's empty border not counted); a pixel no tile reaches is 0.
Before a tile is placed its stars are matched to those already on the canvas and its pose is moved and turned to fit (a solve from astrometry.net is only good to about a degree of roll); a tile that shares too few stars keeps its pose.
`freestar-stackd` does the same on the method `compose_mosaic {name}` (answered at once, made on a thread of its own, the result in the journal; a name with a slash is refused), which the front calls when a mosaic plan ends. Tiles are read one at a time (a pass over the headers sizes the canvas), and a tile more than 5 degrees from the middle one is left out; tiles of an earlier run of the same name within 5 degrees are still joined (known limit).
