# freestar-stack

Stage 4a of the imaging takeover (`docs/superpowers/plans/2026-12-11-imaging-stage4.md`): stack saved Seestar sub-frames into
stock's file shape. A command, not a service; nothing starts it.

    freestar-stack --out DIR [--dark FILE] [--tiles DIR] [--hint RA,DEC] [--kappa F] [--no-gradient] [--crop] [--debayer bilinear|mhc] FRAME...

For each frame: read it (16-bit, `BZERO` 32768, Bayer `GRBG`), solve it with `freestar-solve`'s library (the tiles in
`/boot/Image/freestar/solver/` by default), subtract the dark if one is given, debayer (bilinear), warp it onto the first
solved frame from the two solutions (centre, roll, scale; no separate star matcher), and add it to a running mean with
per-pixel sigma clipping (`--kappa`, default 3.5; from the fourth sample of a pixel on, with the spread never below the frame noise measured from the first two frames), then makes the three channel medians equal, as stock's stacks are, and subtracts the background gradient (block medians of 64 px, bilinear, each channel's median kept; `--no-gradient` leaves it).

`--debayer mhc` uses the Malvar-He-Cutler filters: sharper cores but more noise; bilinear (the default) gave the better signal-to-noise on the unit's test set.

`--crop` trims the edges where the frames do not overlap (a pixel must be in half the frames, an edge row or column 98% such pixels), so the output is smaller than 1080 x 1920; without it the shape is stock's.

Output: `DIR/Stacked_<n>_<first frame's name>.fit`, 1080 x 1920 x 3 planes, 16-bit, `BZERO` 32768, `STACKCNT`, `TOTALEXP`,
`EXPTIME`, `GAIN`, `IMAGETYP` `Light`. No position, time or site card is written. One JSON line on stdout:

    {"ok":true,"file":"...","stacked":7,"rejected_px":123,"skipped":[{"file":"...","reason":"no_match"}],"t_ms":9000}

A frame that cannot be read (`bad_fits`), is not GRBG (`not_grbg`) or does not solve (the solver's reason) is skipped and
named, never stacked unregistered. Frames of a different size, exposure or gain, or a dark of another size, refuse the run
(`size_mismatch`). Failures print `{"ok":false,"reason":...}` and exit 1; a usage error or an unreadable tile index exits 2.
An existing output file is never overwritten (`exists`). It never writes under `/boot/Image/MyWorks`.

Memory: a mean, a squared-deviation sum and a count for each of three planes (about 62 MB at 1080 x 1920) plus the frame in
flight.

Compare with stock's own stack of the same sub-frames: `python -m imaging.compare_stacks OURS.fit STOCK.fit` (in `tools/`).
