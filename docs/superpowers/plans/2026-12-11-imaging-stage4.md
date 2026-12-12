# Stage 4 imaging: plan (phase 4a in detail, 4b to 4f outlined)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Only phase 4a is task-ready; each later phase needs its own spec and plan first.

**Goal:** replace the stock imager's viewing, stacking and calibration with Freestar code, one phase at a time, each phase proven on the unit before the next.

**Architecture:** the stock imager stays for everything not yet replaced, behind `freestar-front`, which answers the replaced methods itself and relays the rest. Imaging is built bottom-up: first a library and command that stack saved frames (no camera, no front, provable on the owner's saved sub-frames and stock's own stacks), then a camera lease, then the methods and the 4800 image socket on top.

**Tech Stack:** Rust 1.94.1 (armv7), the solver crate for registration, the camera crate for frames; Python (pytest, numpy, sep) for comparisons.

**Spec:** this document is also the design for stage 4; each later phase gets a spec of its own. Evidence: `docs/validation/imager-request-surface.md` (34 stacking and viewing methods, 46 camera and recording), `imager-anatomy.md`, `camera-on-unit.md`.

## What the evidence already gives

- **A proof corpus.** `MyWorks/Unknown_sub` holds 607 saved 10 s sub-frames (1080 x 1920, Bayer GRBG, gain 80) and `MyWorks/Unknown` holds stock's own stacks of them: `Stacked_1`, `Stacked_7`, `Stacked_9` and `Stacked_588` (header `STACKCNT` 1, 7, 9, 588; `TOTALEXP` 10, 70, 90, 5880 s). A stacked file is 1080 x 1920 with **three planes** (`NAXIS3` 3, `BZERO` 32768, 16-bit), i.e. debayered RGB. Freestar can re-stack the same sub-frames and compare. The sub-frames that make up `Stacked_7` are the seven `Light_..._2118xx` to `_211945` files.
- **Registration is already solved.** `freestar-solve` gives RA, Dec and roll for a sub-frame in about 4 ms with 0 false solves on 594 frames. Two solves give the shift and rotation between frames (alt-az field rotation included), so registration needs no separate star matcher to begin with.
- **The camera path is open** (stage 3): raw SRGGB12, controls, 10 s exposures. Only one process can stream the sensor, and with the imager idle nothing holds a video node (observed 2026-12-11), so a Freestar camera owner only conflicts while the stock imager is itself viewing, stacking or running focus, polar alignment or goto-solving.
- **Stock's own list of parts** (names only): live stacking, comet and mosaic stacking, star trails, batch preprocess, an ECC stabiliser, star removal, meteor and trail detection, RTSP and AVI output. Stage 4 does not need all of them.

## Design decisions (mine; the owner can overrule)

1. **Replace by interception, not by fork.** `freestar-front` already answers some methods and relays the rest. Stage 4 adds the viewing, exposure and stacking methods to the ones it answers (the list in each phase's spec) and keeps relaying everything else, so the stock imager never sees them and never opens the camera for them. Rollback is the front's existing `"*"` off switch.
2. **One owner of the sensor at a time.** The Freestar camera owner (phase 4b) takes a lease; methods that still go to the stock imager and need the camera (auto-focus, polar alignment, goto-solve) are refused by the front with a named error while the lease is held, instead of fighting over the nodes. The cost is that those features pause during a Freestar view or stack.
3. **Raw in, RGB out.** Stacking works on raw Bayer sub-frames, debayers once per frame, registers with the solver, and averages in float with sigma-clipped rejection. The output is stock's file shape (three planes, 16-bit, `STACKCNT` and `TOTALEXP`). No vendor ISP.
4. **Exact equality with stock is not the target.** The target is the same field, scale, orientation, colour balance within a stated tolerance, and noise no worse than stock's for the same sub-frames; the comparison script states the numbers.
5. **Later, not now:** comet, mosaic, star-trail and meteor stacking, star removal, RTSP and AVI recording. Each goes in `docs/research/deferred.md` when phase 4a lands.

## Phases

| phase | delivers | proof | size |
|---|---|---|---|
| **4a stack library and command** | `freestar-stack`: calibrate, debayer, register, stack saved sub-frames into stock's file shape | re-stack the 7 and 9 and 588 sub-frames; compare with stock's three stacks; time and memory on the unit | medium, read-only on the unit |
| 4b camera lease daemon | one owner of the sensor serving frames on loopback, with arbitration and release on exit | frames to two local clients in turn; refusal while held; the stock imager still starts afterwards | medium |
| 4c live view | `iscope_start_view`, `iscope_stop_view`, `get_view_state`, and the 4800 frame socket with the stock app's framing | the app's live view from Freestar frames (needs the spec for 4800 and an app run) | large |
| 4d live stack | `iscope_start_stack`, `stop_stack`, `get_stack_info`, `save_stack`, `clear_stack`, events, files in the album through `freestar-image-filer` | an indoor stack of a dark scene, then on sky | large, needs a night |
| 4e calibration | `start_create_dark`, dark library use, `get_dark_files`, bias and flats | a Freestar master dark against the stock library on this unit | medium |
| 4f the rest | batch stack, exposures (`start_exposure`, `start_single_expose`), save and export | per method | medium |

The outline is a draft: 4b to 4f each get a spec and a plan when 4a is proven, and the order may change with what the 4a numbers show.

## Phase 4a plan

New crate `daemons/imaging` (library `freestar_imaging`, binary `freestar-stack`), kept out of the other crates' workspaces like the solver and camera. It depends on `daemons/solver` by path (reading frames, solving, `Solved`) and takes no camera dependency.

## Global Constraints (4a)

- Reads frames from any directory; **never writes under `/boot/Image/MyWorks`** (as `freestar-solve`). Output goes to `--out`, created if it is a plain path, never overwriting.
- Output FITS: 1080 x 1920 x 3 planes, `BITPIX` 16, `BZERO` 32768, `NAXIS3` 3, `BAYERPAT` removed, `STACKCNT` and `TOTALEXP` (seconds) set, `EXPTIME` per sub-frame, `GAIN`, `IMAGETYP` `Light`, `CREATOR` `Freestar stack`. No `SITELAT`, `SITELONG`, position or time cards copied from the inputs.
- One JSON line per stack on stdout, with named failure reasons as in the other commands; never frame data in logs.
- Memory: at most 3 float planes of 1080 x 1920 resident plus the frame in flight (about 40 MB), so it fits the unit with the stock world running.
- Fixtures: synthetic frames built in the tests; the owner's frames are read only from a path given by `FREESTAR_IMAGING_FIXTURES` and never committed. Commit trailers and direct-to-main as before.

## Review Focus (4a)

- A sub-frame that does not solve is skipped and counted, not stacked unregistered; the JSON says how many were used and how many were skipped and why.
- Frames of different size, gain or exposure are refused, not mixed; a single frame is a valid stack of one.
- A satellite trail, hot pixel or cosmic-ray hit in one frame must not show in the stack when 5 or more frames are stacked (rejection), and must not darken the pixels around it.
- Field rotation: frames minutes apart rotate by tenths of a degree; registration must carry rotation, not only shift.
- Colour: Bayer order GRBG after stock's rotation; swapped red and blue must fail a test, not pass silently.

### Task 1: Crate, FITS in and out, debayer

**Files:** Create `daemons/imaging/{Cargo.toml,Cargo.lock,rust-toolchain.toml,.cargo/config.toml,.gitignore,src/lib.rs,src/fits.rs,src/debayer.rs,src/error.rs}`.
**Interfaces:** Produces `fits::read_raw(path) -> Result<Raw, StackError>` (`Raw { width, height, data: Vec<u16>, header: Header }`, GRBG, BZERO applied), `fits::write_rgb(path, &Rgb, &Meta)` (new file only), `debayer::bilinear_grbg(&Raw) -> Rgb` (`Rgb { width, height, planes: [Vec<f32>; 3] }`), `StackError::reason()`.
- [ ] Failing tests: a synthetic GRBG mosaic of known colours debayers to those colours in the interior; a red-blue swap changes the result; write then read round trips; an existing output path is refused; a header with `SITELAT` is not copied.
- [ ] Implement; `cargo test`, clippy clean. Commit.

### Task 2: Calibration

**Interfaces:** `calibrate::subtract(&mut Raw, dark: &Raw)` (clamped at 0, sizes must match, else `size_mismatch`), `calibrate::master(frames: &[Raw]) -> Raw` (median).
- [ ] Failing tests: subtracting a dark of equal level gives 0; a size mismatch is refused; the median master ignores one outlier frame.
- [ ] Implement, commit.

### Task 3: Registration from solutions, and warp

**Interfaces:** `register::Transform` (2 x 3 affine in pixels), `register::between(reference: &Solved, other: &Solved, width, height) -> Transform` (from RA, Dec, roll and scale on the tangent plane), `register::warp(&Rgb, &Transform) -> Rgb` (bilinear, outside is marked missing).
- [ ] Failing tests: identical solutions give the identity; a 10 px shift and a 0.3 degree roll in the solution gives a transform that moves a synthetic star to the right place within 0.1 px; warp of an image by T then T-inverse returns the interior.
- [ ] Implement, commit.

### Task 4: The stacker

**Interfaces:** `stack::Stacker::new(width, height, kappa: f32)`, `add(&mut self, &Rgb)`, `finish(self) -> (Rgb, Counts)`; a running mean with per-pixel sigma-clipped rejection from the third frame on, missing pixels not counted.
- [ ] Failing tests: the mean of N equal frames is the frame; one frame in seven with a planted bright pixel does not show in the result; a pixel missing in some frames is the mean of the rest; memory is the three planes plus counts, checked by the type, not a timer.
- [ ] Implement, commit.

### Task 5: `freestar-stack`

**Interfaces:** `freestar-stack --out DIR [--dark FILE] [--tiles DIR] [--kappa F] FRAME...` writes `Stacked_<n>_<name>.fit` and prints `{"ok":true,"file","stacked":n,"skipped":[{"file","reason"}],"t_ms"}`; reasons include `size_mismatch`, `no_hint`, `no_tile`, `too_few_stars`, `no_match`.
- [ ] Failing tests (cli): no frames and no `--out` are usage errors; an unsolvable frame is skipped and listed; frames of two sizes are refused; nothing is created for a bad argument.
- [ ] Implement with the solver for registration; commit.

### Task 6: Comparison script

**Files:** `tools/imaging/compare_stacks.py`, `tools/tests/test_imaging_tools.py`.
**Interfaces:** `compare(ours, stock) -> dict`: shapes, per-plane median and robust noise, red-to-green and blue-to-green ratios, star count (sep) and the median offset of matched stars in pixels, and an SNR ratio on the brightest 50 stars.
- [ ] Failing tests with synthetic stacks (equal files compare to zero offset and ratio 1; a shifted copy shows the shift; a different shape is reported). Implement, commit.

### Task 7: Wiring, docs and the run on the unit

- [ ] `os/build.sh` builds and installs `freestar-stack` like the solver; wiring test; README; deferred rows for the items in decision 5.
- [ ] On the unit (read-only on the frames, output under `/home/pi`): stack the 7 sub-frames of `Stacked_7`, the 9 of `Stacked_9`, then the 588 of `Stacked_588`; record time, peak memory and the skipped list; compare each with stock's stack and write `docs/validation/stack-on-unit.md` (OBSERVED only). If a comparison disagrees, say so and stop; do not tune until it matches.
- [ ] Deploy as defined in memory ("deploy" means build, install and test on the scope) only when the owner asks.

## Open questions for the owner

1. **Interception order.** Is it acceptable that, from phase 4c on, auto-focus, polar alignment and goto-solve (still stock) pause while a Freestar view or stack holds the sensor?
2. **Tolerance.** What counts as a good enough stack: same stars within 0.5 px, colour ratios within 5%, noise no worse than stock's? I will use those unless told otherwise.
3. **Feature cut.** Are comet, mosaic, trails, star removal and recording out for now (decision 5)?
