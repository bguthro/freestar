# Stage 4 imaging: plan (phase 4a in detail, 4b to 4f outlined)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Only phase 4a is task-ready; each later phase needs its own spec and plan first.

**Goal:** replace everything in the stock imager that uses the camera (viewing, stacking, calibration, exposures, recording, auto-focus, polar alignment, goto centering, and the mosaic and plan runs that drive them), proven phase by phase on the unit, then switch over in one step so no feature is ever left half on stock and half on Freestar.

**Architecture:** until the switch-over the stock imager runs exactly as today and owns the camera; Freestar's parts are built and proven beside it (offline on saved frames, or on the unit with the stock world stopped, as stage 3 was). At the switch-over `freestar-front` starts answering the whole camera-dependent method set itself and the stock imager no longer opens the camera. Built bottom-up: first a library and command that stack saved frames (no camera, provable on the owner's saved sub-frames and stock's own stacks), then the camera owner, then the methods and the 4800 image socket on top, then focus, polar alignment, goto centering and the mosaic and plan runs.

**Tech Stack:** Rust 1.94.1 (armv7), the solver crate for registration, the camera crate for frames; Python (pytest, numpy, sep) for comparisons.

**Spec:** this document is also the design for stage 4; each later phase gets a spec of its own. Evidence: `docs/validation/imager-request-surface.md` (34 stacking and viewing methods, 46 camera and recording), `imager-anatomy.md`, `camera-on-unit.md`.

## What the evidence already gives

- **A proof corpus.** `MyWorks/Unknown_sub` holds 607 saved 10 s sub-frames (1080 x 1920, Bayer GRBG, gain 80) and `MyWorks/Unknown` holds stock's own stacks of them: `Stacked_1`, `Stacked_7`, `Stacked_9` and `Stacked_588` (header `STACKCNT` 1, 7, 9, 588; `TOTALEXP` 10, 70, 90, 5880 s). A stacked file is 1080 x 1920 with **three planes** (`NAXIS3` 3, `BZERO` 32768, 16-bit), i.e. debayered RGB. Freestar can re-stack the same sub-frames and compare. The sub-frames that make up `Stacked_7` are the seven `Light_..._2118xx` to `_211945` files.
- **Registration is already solved.** `freestar-solve` gives RA, Dec and roll for a sub-frame in about 4 ms with 0 false solves on 594 frames. Two solves give the shift and rotation between frames (alt-az field rotation included), so registration needs no separate star matcher to begin with.
- **The camera path is open** (stage 3): raw SRGGB12, controls, 10 s exposures. Only one process can stream the sensor, and with the imager idle nothing holds a video node (observed 2026-12-11), so a Freestar camera owner only conflicts while the stock imager is itself viewing, stacking or running focus, polar alignment or goto-solving.
- **Stock's own list of parts** (names only): live stacking, comet and mosaic stacking, star trails, batch preprocess, an ECC stabilizer, star removal, meteor and trail detection, RTSP and AVI output. Stage 4 does not need all of them.

## Design decisions (mine; the owner can overrule)

1. **One switch-over, no mixed state (owner's choice 2026-12-11).** Stock is one process that shares the camera between view, stack,
   focus, polar alignment and goto-solve; two processes cannot share one sensor, so splitting those between stock and Freestar would
   leave features that fight over it. So the camera-dependent set moves together. Until the switch-over nobody notices anything: the front
   relays as today, the stock imager owns the camera, and Freestar's pieces are tested beside it on the saved frames or with the stock
   world stopped. The switch is the front's existing method table plus its `"*"` off switch, so the way back is one setting.
2. **What "camera-dependent" means here** (from `imager-request-surface.md`, 118 methods flagged camera): camera and recording 46,
   stacking and viewing 34, focus and filter wheel 26, polar alignment 12. Of the focus and wheel methods only auto-focus needs frames;
   the rest move the focuser or the wheel (stage 5 hardware, already open drivers) and may move over in the same switch or earlier.
   **Mosaic and plan runs also drive the camera inside the stock imager** (they start views, stacks and gotos themselves), so they
   belong to the same cut-over; storing plans and object lists stays where stage 1 put it.
3. **Raw in, RGB out.** Stacking works on raw Bayer sub-frames, debayers once per frame, registers with the solver, and averages in float with sigma-clipped rejection. The output is stock's file shape (three planes, 16-bit, `STACKCNT` and `TOTALEXP`). No vendor ISP.
4. **Exact equality with stock is not the target.** The target is the same field, scale, orientation, color balance within a stated tolerance, and noise no worse than stock's for the same sub-frames; the comparison script states the numbers.
5. **Later, not now:** comet, mosaic, star-trail and meteor stacking, star removal, RTSP and AVI recording. Each goes in `docs/research/deferred.md` when phase 4a lands.

## Phases

**Stage 4 is closed (2026-12-29):** each phase has the proof in its row. What it left is in `docs/research/deferred.md`: D09 (which way the polar figures move), D39 and D87 (calibration frames from the app, a stack with a flat), D100 (app checks on the newer video path), D101 (a joined mosaic picture from the sky).

| phase | delivers | proof | size |
|---|---|---|---|
| **4a stack library and command** | `freestar-stack`: calibrate, debayer, register, stack saved sub-frames into stock's file shape | re-stack the 7, 9 and 588 sub-frames; compare with stock's three stacks; time and memory on the unit | medium, read-only on the unit |
| 4b camera owner | one process that owns the sensor and serves frames on loopback, releases it on exit | frames to two local clients in turn, with the stock world stopped; stock starts normally afterwards | medium |
| 4c live view (**built and proven on the unit 2026-12-12 except the app run**, `docs/validation/image-socket-4800.md`) | `iscope_start_view`, `iscope_stop_view`, `get_view_state`, and the 4800 frame socket with the stock app's framing | the app's live view from Freestar frames (needs the 4800 spec and an app run) | large |
| 4d live stack | `iscope_start_stack`, `stop_stack`, `get_stack_info`, `save_stack`, `clear_stack`, events, files in the album through `freestar-image-filer` | an indoor stack of a dark scene, then on sky | large, needs a night | **(built; proven indoors on the unit 2026-12-12; sky proof pending)**
| 4e calibration and exposures **(built: dark create/list/use and single exposures proven on the unit 2026-12-12; bias, flats and the calib-frame methods deferred)** | `start_create_dark`, dark library use, `start_exposure`, `start_single_expose`, bias, flats, save and export | a Freestar master dark against the stock library on this unit | medium |
| 4f recording and streams **(documented cut, 2026-12-12: AVI and RTSP stay out per the deferred list; 4z must answer their methods with a named refusal)** | `start_record_avi`, RTSP (or a documented cut) | one stream played by the app | medium |
| 4g auto-focus **(measure, fit and sweep built and host-tested 2026-12-12 in `focus.rs`; the focuser driver and the on-sky proof are open)** | `start_auto_focuse`, `stop_auto_focuse`: a sharpness measure on frames and the focuser driven through the open `eaf` driver | on sky | medium, needs a night |
| 4h polar alignment | the 12 polar-alignment methods: frames, the solver and the mount (through `freestar-guider`) | on sky | medium to large, needs a night |
| 4i goto centering and runs | solve-after-goto correction, then the mosaic and plan runs that start views, stacks and gotos | on sky, then a short plan | large |
| 4z switch-over **(done, closed 2026-12-28: `docs/validation/handover-on-unit.md`, `app-run.md`)** | the front answers the whole camera-dependent set; the stock imager stops opening the camera; the off switch returns to stock | an evening of normal use through the app, then the rollback checked | small once 4a to 4i are proven |

The outline is a draft: 4b onwards each get a spec and a plan when the phase before is proven, and the order may change with what the numbers show. **Nothing in 4b to 4i reaches a user until 4z**, so the first visible result is the switch-over; 4a is useful on its own (a command that stacks saved frames) and is the early proof that the approach works. 4g to 4i need clear nights.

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
- Color: Bayer order GRBG after stock's rotation; swapped red and blue must fail a test, not pass silently.

### Task 1: Crate, FITS in and out, debayer

**Files:** Create `daemons/imaging/{Cargo.toml,Cargo.lock,rust-toolchain.toml,.cargo/config.toml,.gitignore,src/lib.rs,src/fits.rs,src/debayer.rs,src/error.rs}`.
**Interfaces:** Produces `fits::read_raw(path) -> Result<Raw, StackError>` (`Raw { width, height, data: Vec<u16>, header: Header }`, GRBG, BZERO applied), `fits::write_rgb(path, &Rgb, &Meta)` (new file only), `debayer::bilinear_grbg(&Raw) -> Rgb` (`Rgb { width, height, planes: [Vec<f32>; 3] }`), `StackError::reason()`.
- [ ] Failing tests: a synthetic GRBG mosaic of known colors debayers to those colors in the interior; a red-blue swap changes the result; write then read round trips; an existing output path is refused; a header with `SITELAT` is not copied.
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

1. **Tolerance.** What counts as a good enough stack: same stars within 0.5 px, color ratios within 5%, noise no worse than stock's? I will use those unless told otherwise.
2. **Feature cut.** Are comet, mosaic stacking, star trails, meteor detection, star removal and AVI/RTSP recording out for now (decision 5)? Mosaic runs and plan runs stay in 4i, since they drive the camera; only the special stacking modes are cut. If recording is cut, the switch-over must still answer `start_record_avi` and the stream methods with a named refusal.
3. **Order after 4a.** 4b to 4f can be done without a night sky; 4g to 4i need clear nights. Do you want 4a to 4f first, so the sky-dependent work starts with a working imager?
