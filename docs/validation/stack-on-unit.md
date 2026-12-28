# `freestar-stack` on the unit (stage 4a)

2026-12-11. Plan: `docs/superpowers/plans/2026-12-11-imaging-stage4.md`, Task 7. Binary: cross-built from commit f2e7f4f (armv7, release),
copied to `/home/pi` and run by hand, read-only on `/boot/Image/MyWorks/Unknown_sub`, output under `/home/pi/stack-test`, all removed
afterwards. The stock world was running and idle (imager parked, scope indoors). Not part of an installed release yet.

## Question

Does re-stacking the saved sub-frames with Freestar's pipeline (solve, debayer, register by the solutions, sigma-clipped mean)
reproduce stock's own stacks of the same sub-frames?

## Runs

The sub-frames of each stack were chosen by time (the N frames up to the stock stack's time stamp; `Stacked_7` is exactly the seven
frames 211825 to 211945). Comparison: `python -m imaging.compare_stacks OURS STOCK` (stars found with `sep` on the mean of the
three planes; stock's brightest 400 matched to ours within 3 px; signal to noise from a 4 px aperture on the same background model).

| stack | frames | stacked | skipped | run time | rejected pixel samples | stars ours / stock | matched | median offset | SNR ours / stock |
|---|---:|---:|---:|---:|---:|---|---:|---:|---:|
| `Stacked_7` | 7 | 7 | 0 | 14.6 s | 3.36 M of 43.5 M (7.7%) | 703 / 754 | 190 | 0.35 px | 0.87 |
| `Stacked_9` | 9 | 9 | 0 | 19.5 s | 7.09 M of 55.9 M (12.7%) | 1135 / 938 | 311 | 0.32 px | 0.56 |
| `Stacked_588` | 588 | 583 | 5 (4 `too_few_matches`, 1 `too_few_stars`) | 1046 s (1.8 s per frame) | 434 M of 3.65 G (11.9%) | 992 / 394 | 201 | 0.22 px | 0.50 |

OBSERVED. Median offsets of the matched stars are well under the 0.5 px target in all three, and the mean offset (dx, dy) is
within 0.12 px of zero: **the geometry agrees with stock's**. The run is also light: the 583-frame stack ran in about 17 minutes
with the stock world up, and the process held about 62 MB of stack state plus the frame in flight (resident size not measured; no
`time` command on the unit).

## Where it disagrees with stock

1. **Color balance.** Stock's three planes have the same median (about 1229, 1082, 1175 in the three stacks: R, G and B within a
   count of each other). Ours are raw: red/green 0.87 and blue/green 0.73 (`Stacked_7`), similar in the others. Stock applies
   a background and white balance after stacking that Freestar does not. The 5% color target is **not met** as measured.
2. **Noise.** Ours is noisier: SNR ratio 0.87, 0.56 and 0.50 against the 0.9 to 1.0 wanted ("no worse than stock's"), and the
   robust sigma of the 588 stack is 196, 225 and 80 (R, G, B) against stock's 120, 111 and 79. The gap grows with the number of
   frames, which an average of independent noise should not do.
3. **Rejection rate.** 8 to 13% of pixel samples were clipped. Gaussian noise at kappa 3 would clip about 0.3%.
4. **Frame count.** 583 stacked against stock's 588: five frames did not solve with the header position as the hint. Stock stacked
   them (INFERRED: it takes the mount position when its own solve is off, see `docs/research/imager-reuse.md`).

Per the plan, nothing was tuned to make the numbers match.

## Causes to test (HYPOTHESES, not observed)

- The clip is the cause of 2 and 3: with a running mean and variance the first samples of a pixel set a tight spread, so ordinary
  later samples are clipped, and a bright star pixel that moves a little between frames is clipped on the frames that matter. A
  two-pass or a fixed-noise-floor clip (a spread from the sensor's own noise, not from three samples) would fix this.
- Stock's lower background noise may come from a background-gradient subtraction as well as a better average, since the robust
  sigma here includes the sky gradient; `compare_stacks` does not remove one.
- 1 is a per-channel offset and gain; the stock values to match are in its stacks' medians.
- 4 is a fallback ladder (header, then last good solve, then neighbors), already in `docs/research/deferred.md`.

## Not done

Color of a lit scene by eye; a stack on sky with no stock stack to compare with; resident memory on the unit.

## After the fix (same day, commit c1c9e07)

The clip now uses a floor measured from the first two frames (robust sigma of their difference) and starts at the fourth sample, with kappa
3.5, and the channel medians are made equal. Same sub-frames, same unit, the comparison tool unchanged (OBSERVED):

| stack | stacked | rejected samples | matched | median offset | SNR ours / stock | channel medians ours / stock |
|---|---:|---:|---:|---:|---:|---|
| `Stacked_7` | 7 | 0.03% | 176 | 0.24 px | 1.13 | 1149 each / 1228 to 1229 |
| `Stacked_9` | 9 | 0.27% | 329 | 0.26 px | 0.99 | 994 each / 1082 to 1083 |
| `Stacked_588` | 583 | 1.1% | 243 | 0.16 px | 0.78 | 1431 each / 1175 |

Color balance now matches in form (equal medians), rejection is a few tenths of a percent for short stacks, and short stacks are as clean
as stock's. The 583-frame stack is still noisier than stock's (robust sigma 288, 268, 113 against 120, 111, 79) and brighter in the
background (1431 against 1175), which is the sky gradient: stock probably subtracts a background model and we do not. The five frames that
did not solve from the header hint remain skipped. Not tuned further.


## Gradient subtraction, crop and the rotation-aware comparison (2026-12-12)

The Double Cluster field, was stacked on the unit with the new build: the 40 stock sub-frames of
`DoubleCluster_sub`, `--hint` at the cluster, against stock's own 36-frame stack of the same night. The reference frames differ and the field
rotated, so the plain comparison matches only 23 stars (offset 1.7 px, meaningless). The aligned comparison finds the rigid fit between them:

| | ours with gradient | ours without | stock |
|---|---|---|---|
| frames | 40 | 40 | 36 |
| rotation to stock's frame | 3.88 degrees | 3.88 | |
| stars matched after the fit | 159 | 155 | |
| residual after the fit, median | 0.17 px | 0.18 px | |
| plane sigma (R, G, B) | 8.9, 10.4, 8.9 | 8.9, 10.4, 8.9 | 8.9, 8.9, 8.9 |
| plane medians | 699, 699, 699 | 699, 699, 699 | 704, 701, 708 |
| star SNR ratio, ours / stock | 0.51 | 0.54 | |

The background noise now equals stock's (the 583-frame set before had 2 to 3 times stock's sigma). Registration is within 0.2 px. The star SNR is
about half of stock's, with or without the gradient step (the gradient made no difference on this field, which has little gradient), so it is not the
background: it is the star flux (blurring from the bilinear resampling and debayer, or the aperture), still to be found. `--crop` wrote a 3 MB
file (smaller shape, as designed) that the comparison does not compare.


## The star signal-to-noise gap, traced (2026-12-12)

The 0.51 above was a measuring artifact, not a stacking fault. Findings on the Double Cluster set (stock's 36-frame stack as the reference, the stars
matched after the rigid fit):

- **Stock is not linear on bright stars.** On the *same sub-frames*, stock's flux for a star against ours (aperture sum, radius 4): 0.88 for stars of
  flux 300 to 1000, 0.86 for 1000 to 3000, 0.78 for 3000 to 10000, 0.57 for 10000 to 30000, 0.26 above 30000. The curve is the same for one
  un-warped frame, for 12 frames and for 40, so it is not the warp, the averaging or the clip (raising kappa to 20 changed nothing). Stock's bright
  stars come out several times brighter than a linear debayer and mean gives (log-log slope 0.78); the cause (a tone curve, sharpening or a
  deconvolution in stock's stack step) is not known. The old comparison took the 50 brightest stars, so it measured that.
- **On mid-brightness stars the stacks agree.** `compare_stacks` now takes the signal-to-noise on stock-flux 300 to 5000 stars with unsaturated
  peaks. 40 of our frames against stock's 36: **0.92**, with the flux of those stars at 0.81 of stock's and our background noise lower (luma rms
  4.5 against 5.1). Per frame, the same.
- **Debayer.** A Malvar-He-Cutler debayer (`--debayer mhc`) sharpens the cores (half-light radius 1.53 px against 1.82 for bilinear, flux inside
  2 px up from 0.59 to 0.71) but raises the noise, and the signal-to-noise on mid stars falls from 0.54 to 0.35 (12 frames). Bilinear stays the default.
- **Left:** our stars are about 20% fainter in aperture flux than stock's (blur from the bilinear debayer and warp). Not worth a bicubic warp
  until a stack is shown to lack depth; recorded in the deferred list.

## The live stack on the unit (stage 4d)

`freestar-stackd` run on the unit (cross-built, with `freestar-camerad`, stock world stopped, wheel closed, album redirected to
a scratch directory, `--album`): a 2 s exposure, `register: identity` (no solve, since the scene is dark), a 32 s run.

- `iscope_start_stack` returned 0; `get_stack_state` counted 2, 6, 9, 12, 15 frames at 7 to 34 s (a 2 s exposure plus the
  0.5 s camera open and the stacking, about 2.2 s a frame); 0 dropped.
- `save_stack` mid-run wrote `MyWorks/IndoorDark/Stacked_15_IndoorDark_2.0s_IRCUT_<stamp>.fit`; `iscope_stop_stack` wrote the
  16-frame one and its `cancel` event carried the file name. `get_stack_info` went from 0 by 0 to 1080 by 1920.
- The stack FITS: `NAXIS3` 3, `STACKCNT` 16, `EXPTIME` 2, `TOTALEXP` 32, `CREATOR` Freestar stack, no site keys. Plane medians
  470, robust sigma 2.97 against 16.8 for one raw frame (16 frames, 1/sqrt(16) gives 4.2; the debayer smooths more).
- The sub-frames (`MyWorks/IndoorDark_sub/Light_..._2.0s_IRCUT_<stamp>.fit`, GRBG, 4,150,080 bytes) are all there, 16.
- The 18 events polled were `working` (start), one per frame, then `cancel`.

Not yet run: a stack with real solving on sky (needs a clear night), the app showing the stack.

## The dark library on the unit (stage 4e)

`freestar-stackd` with a scratch album, wheel closed, stock world stopped: `start_create_dark {exposure_ms 10000, count 5}`.

- Five 10 s frames, 9.8 s apart (49.7 s in all); `DarkLibrary` events went `working` with the frame count 0 to 5, then `complete` naming
  `darklibrary/10s/MasterDark_5_10.0s_40.5C_<stamp>.fit`. `get_dark_files` showed a stock master copied into the scratch library
  (read and counted, so the stock file name and layout parse) and then two.
- Our master against stock's 5 x 10 s master from 2026-12-11 (17.4 C): median 480 against 476 (before the black-level fix it was 89
  counts off); 99.9th percentile 512 against 518. Robust sigma 0 against 10.4: ours is a per-pixel median of five, which snaps to
  the sensor's coarse levels, and stock's is probably a mean. Not a problem for subtraction; noted for later.
- A stack started at 10 s picked our master (the nearer by the temperature in the file name, which on this unit is the SoC's
  thermal zone, 40 C, not the sensor's 17 C; see deferred) and reported its name in `get_stack_state`.
- The header carries the sensor gain (2), not stock's 80, as the sub-frames do; the front maps this at 4z.

## The focus measure (stage 4g, first part)

`freestar_imaging::focus`: `measure(frame)` (median half-flux diameter of up to 40 extracted stars, on the 2 x 2 binned plane, in sensor
pixels), `best_position(samples)` (least-squares parabola, vertex must lie inside the swept range) and `sweep(focuser, grab, start, end, step,
stopped)` over a `Focuser` trait (position, move_to), which puts the focuser back where it was on any failure (no minimum, no stars, stopped).
Tests use synthetic Gaussian star fields (size grows with defocus; the sweep finds a planted best position within a quarter step).
On four real Double Cluster sub-frames from 2026-12-11, 20 minutes apart, it measured 39 stars each and a half-flux diameter of
4.82, 4.86, 4.59 and 4.62 pixels: stable, as one night's focus should be. Not done: the real focuser (`/dev/eaf-misc`: STEP, DIR and ENABLE
channels, position tracking, limits and homing are all userspace, `docs/specs/drivers/eaf.md`), the stock `start_auto_focuse` method and its
`AutoFocus` events, and the on-sky V-curve.

## The stacked picture on 4800 (release 0.3.1-503-gfc1fe4d, 2026-12-16)

Indoors with the arm closed, under the hand-over: a three-frame stack of 1 s with identity registration and no dark, driven on stackd's
socket, then `get_stacked_img` from a test client on the LAN.

- The reply was an image message (id 23, 1080 by 1920) of 12,441,714 bytes. Python's `zipfile` opened it, the CRC matched, and `raw_data`
  was 12,441,600 bytes (width x height x 3 u16). Channel means about 506 (dark frames).
- From the last sub-frame saved to the picture written: 2.54 s, which covers adding the frame and building the picture. Whether a long
  stack loses frames to it was not measured.
- `clear_stack` removed the picture. The test files were removed.

**Not proven:** the app showing it (stock's header fields for this message are not known, and the app may expect a deflated zip), a star
field, and the DBE switch on a real sky.

**Asking stock for its header indoors (2026-12-17, release 561, hand-over off): not possible.** With the wheel closed and a star view
running, `iscope_start_stack {restart: true}` ran 80 s and `get_stacked_img` on 4800 answered `there is no image now` (header
`03c3 0002 0050`, payload 21 bytes, code 0) every 10 s: a dark scene has no stars, so stock stacks nothing, as in
`continuous-capture-on-stock.md`. Stock's real stacked-picture header and compression can only be read on a clear night, with a stock
stack that has stars. The unit was put back (view stopped, wheel open, hand-over on, arm parked); nothing was saved.

## Stock's stack is sharper than ours, not only brighter on bright stars (2026-12-17, host analysis)

The same Double Cluster night as above: our `freestar-stack` of the 40 sub-frames (run on the unit, `--no-gradient`, scratch output removed
after) against stock's 36-frame stack, ours resampled into stock's frame by the rigid fit (3.88 degrees, 155 stars, 0.18 px residual).
Background removed from both. Results on isolated stars (no neighbor within 13 px):

| | star half-flux diameter (median, px) |
|---|---|
| one of our sub-frames, stacked alone | 4.8 (noisy) |
| ours, 40 frames | 3.82 |
| stock, 36 frames | 2.63 |

- **Stock's stars are about 30% narrower**, with the same aperture flux (stock / ours: 1.0 to 1.1 for stars of flux up to about 2000, radius 10), but
  a peak 2.6 to 2.8 times higher. Averaging more frames does not narrow ours, so this is not seeing: stock **sharpens** (a deconvolution or
  unsharp step in its stack stage) and keeps the flux. Our debayer and warp add blur; the warp here is bilinear.
- **Above flux 5000 stock gains on top of that**: flux 1.33 times ours at about 5700, 1.8 to 2.0 at about 29000, and its brightest cores are
  clipped at 64830 where ours reach 40000 to 64000. So there is also a nonlinear lift on bright stars, as noted on 2026-12-12; part of what that
  note measured as a tone curve is the sharpening, which raises the peaks that the small apertures are sensitive to.
- Pixel by pixel, a single curve from our value to stock's is a poor fit (median log spread 0.37 on star pixels), and blurring either image
  to match does not tighten it (0.40 at best): the relation is not a point curve, which fits a sharpening filter and not a tone curve.
- **Not decided:** whether to match it. Faint-star signal-to-noise is already at stock's (0.92 on mid stars), so this is a look, not depth: our
  stars would look softer next to stock's in the app. A deconvolution step is a design question (kernel, noise amplification, a
  switch to turn it off); it goes to the owner, with the measurements above, before any code. Data and scripts were scratch, not committed.

## The sharpening step, checked on the unit (2026-12-17)

`freestar-stack` cross-built for the unit and run there on the same 40 Double Cluster frames (hint at the cluster, `--no-gradient`), once with
`--no-sharpen` and once with the step. Star width is the median half-flux diameter of isolated stars at the same positions (px):

| | luma | red | green | blue |
|---|---|---|---|---|
| ours without the step | 3.82 | 4.10 | 3.56 | 4.13 |
| ours with it (luminance, sigma 1.2 px, 7 iterations) | **2.67** | 2.76 | 2.68 | 2.66 |
| stock | 2.63 | 3.12 | 2.66 | 3.20 |

Cost on the unit: about 6 to 8 s on top of the stack's own 75 s. Registration, rejection and counts are unchanged.

Three things the first tries got wrong, kept here so they are not repeated:
- **A clip at the background flattened it.** The first version worked on `(v - background).max(0)`; the background's spread fell from about 6
  to 0 and half the background became a flat floor. The host spike had called that "lower noise". It now works on the signal plus a pedestal of 5
  background spreads, and a test pins that the background's spread is kept (it rises by about 1.5 times, as deconvolution does: stock's own
  background spread is 5.4 against ours at 5.9 before and 8.9 after, per pixel, so ours is a little grainier than stock's).
- **Sharpening each plane alone gave bright stars magenta cores and blue rims** (red and blue stars are wider after a bilinear debayer, so
  they gained more). The luminance is deconvolved and the same change is added to all three planes; cores are white again and an orange star stays orange.
- **`freestar-stack` sharpened twice** (it runs through the live stack's finish, which sharpens) and `--no-sharpen` skipped only the second
  pass. The switch is on `LiveStack` now, and a test pins that it works.

What is left against stock: stock's peaks are still 1.8 to 2 times ours at the same flux, and above flux 5000 its flux is 1.3 times ours (the
bright-star lift); our faint stars look a little weaker next to stock's in the side-by-side (our picture is also resampled for that view).

## Bayer drizzle tried and not taken (2026-12-23, host analysis)

81 dithered 10 s Double Cluster sub-frames of 2026-12-22 (match residual 0.19 px, field moved 379 by 134 px), dark subtracted, per-color sky
removed, plain mean, throwaway numpy code. Each raw pixel placed in its own color on the reference grid (drop size 0.4, 0.7, 1.0) against today's
bilinear debayer and bilinear warp; a cubic warp beside them. Mid-brightness stars:

| | half-flux diameter, bright stars (px) | empty-aperture noise | signal to noise |
|---|---|---|---|
| bilinear (today) | 4.98 | 215 | 474 |
| cubic warp | 4.88 | 219 | 469 |
| drizzle 0.7 | 4.61 | 235 | 445 |

Drizzle 0.4 and 1.0 came out within 2% of 0.7. At 12 and 40 frames drizzle lost more signal to noise (about 12% and 7%). Stars about 7% narrower
for about 10% more noise, hard to tell apart on screen, and it would change the live stack's core. Not taken. Most of our star width is not the
debayer or the warp.

## A trail in the first frames (2026-12-23, D32)

No pixel was clipped before its fourth sample, so a satellite or plane in one of the first four stayed in the mean (host test: 3951 where 1001
was due after 20 frames). At the fourth sample the brightest of the four is now tested against the other three and taken out. On the unit,
`freestar-stack` on the same 85 sub-frames, no dark: 2,257,891 samples clipped before, 2,401,076 after (0.027% of all samples more; about 2% of
pixel-channels lose one early sample), 176 to 185 s. What the extra ones are was not looked at (hot pixels moved by dithering are likely; no
dark was given), and the two pictures were not compared. Not caught: two outliers on one pixel among its first four.

The peaks were then made 16-bit and freed after the eighth frame (release 890): 12 MB for the first 8 frames, nothing after. Same frames:
2,386,566 clipped (14,510 fewer than with the peaks kept, 128,675 more than without the rule), 191 s (one run each, so the times say little).

## Flats measured and not taken (release 890, 2026-12-23, D32)

A phone's white screen behind paper against the front, arm at the horizon, 24 frames of 0.27 to 0.34 s at gain 28, then 24 more with the phone
turned half a turn (the geometric mean of the two cancels a linear unevenness of the screen; the two differed by -0.7% to +0.8%). Black level
removed. Against the center, brightness at 0.9 to 1.0 of the half diagonal is 0.994, and the four corners 0.991 to 0.997. No pixel is more than
1% below its surroundings (deepest 0.4%), so no dust shadow. A flat would correct under 1%: not built.

## Old darks against high conversion gain (release 890, 2026-12-23, D39)

The 10 s library masters (gain 80 stock) were taken before high conversion gain. A new median of 5 frames of 10 s at our gain 28, wheel closed,
scope covered, 28.6 C: median 480 and the same on all four color sites, as the 25 to 28 C masters read. After subtracting the 28.3 C master
(turned to the saved frames orientation) the residual is 23.5 DN against 104.3 DN for the new frame alone, and 67% of the master's hot pixels
are hot in the new frame. So the masters stay usable. Without the cover, in daylight, wheel closed and arm closed, the same capture read about
2000 with a color pattern: a dark taken indoors in daylight can be silently bad.

Release 897 refuses such a dark (color sites more than 32 DN apart, or any above 16384). Seen on the unit: a dark run with the filter wheel
left open in daylight ended `DarkLibrary fail`, `light_in_dark`, and no master was written; a run that read 480 on all four sites completed (its
test master was removed). Not measured: the lowest light level it catches.

## Star trails and the streak picture (2026-12-28, D31)

`freestar-stack --trails` and `--streaks` on the 463 saved 10 s sub-frames of one M 42 session, run on a host on the unit's frames, tiles and
hot-pixel map. On the unit (release 1013), 40 of those frames: trails 10 s, streaks 126 s (39 stacked), peak memory 251 MB, so a whole session
takes about 25 minutes.

- **Trails:** all 463 used. The stars draw the path of the dithering and drift, a squiggle each, not a clean arc. A satellite track shows.
- **Streaks:** 442 stacked, 21 left out as `poor_quality`, in short runs about every 60 frames (the dither moves). Six satellite tracks, over
  a clean sky. The brightest has a gap where its frames were among the 21.

Three faults showed only on these frames and are fixed. The map is of the sensor's frame and was applied to the turned sub-frame unturned
(turned clockwise it holds all 69 of the frames' pixels over 1000 DN, the other way none). Frames smeared by a move painted their stars back.
Single warm pixels and noise painted speckle and dotted lines: a pixel is now painted only if it stands out in two colors.
