# Stage 3, camera capture: design

Date 2026-12-11. Owner: bguthro. Status: for the owner's approval; nothing is built.

## Intent

Freestar needs its own way to take raw frames from the S50's IMX462 sensor, so that stage 4 (live view, stacking, calibration) does not depend
on the stock imager. Stage 3 delivers the capture itself and proves it on the scope: dark frames taken indoors by Freestar are compared with
dark frames taken by stock.

## Goals

- A Rust library that opens the sensor sub-device and a raw capture node, sets exposure, gain and vertical blanking, streams raw frames and
  hands them back as 16-bit Bayer (12-bit data shifted left by 4, as stock saves them).
- A command, `freestar-capture`, that takes one frame or a series and writes FITS files like stock's (same size, orientation and header
  cards that matter to the solver and to stacking).
- A comparison script, `tools/camera/compare_darks.py`, that reports mean, standard deviation, black level and hot-pixel count of Freestar
  darks against stock darks from the unit's dark library.
- Bring-up answers recorded in the docs: which raw node (`video0` or `video1`), buffer count, control ranges, the first-frame discard, and
  how long an exposure the sensor controls reach without extra help.

## Non-goals

- No vendor ISP (`rkisp`, `rkispp`), no RKAIQ, no MPP encoder. So no colour live view and no auto-exposure in this stage.
- No daemon, no port, no change to `freestar-front` or the 4700 method table.
- No stacking, no calibration, no solving of live frames (stage 4 and the night tests).
- No kernel module load or unload, and no change to the kernel or the camera services. The command only opens device nodes.

## Anti-goals (a failure even if the tool works)

- Hanging the camera stack or the unit. The first runs are short and the owner is present.
- Leaving the stock world stopped. Every run restarts it and checks that stock answers on 4700.
- Any ZWO binary, script or capture in the repo, or the observing site in a test fixture.

## Constraints

- Under a Freestar boot only. Only one process can stream the sensor, and the stock supervisor restarts the imager within 2 s, so a run
  first stops `freestar-stock-world` and starts it again afterwards.
- No strace or camera trace outside an owner-approved window. Indoors, scope parked, no slews.
- Clean room: the register and control facts come from `docs/CAMERA_SPEC.md`, the open `imx462` and `rkcif` drivers, and the trace in
  `docs/validation/imager-camera-path.md`. Decompiled output is read for names, counts and tables only.
- Cross-built for armv7 like the other daemons; no new image dependencies.

## Approaches

1. **Library plus command now, daemon in stage 4 (chosen).** The bring-up unknowns are many; a command that exits releases the camera every
   time; an auto-started daemon would fight the stock imager for the sensor. The solver went the same way and its daemon was a thin wrapper.
2. **Daemon first.** One long-lived owner of the camera, which is the eventual shape, but it makes every bring-up mistake harder to recover
   from and has no client until stage 4.
3. **Port the Python proof of concept (`seestar_capture.py`).** Quick, but Python is not in Freestar's image, and the proof of concept
   stops the vendor app by freezing its supervisor, which Freestar does with systemd instead.

## Design

New crate `daemons/camera` (library `freestar_camera`, binary `freestar-capture`), kept out of the other daemons' workspace the way the
solver is.

- `v4l2`: the few ioctls needed (`QUERYCAP`, `S_FMT`, `REQBUFS`, `QUERYBUF`, `QBUF`, `DQBUF`, `STREAMON`, `STREAMOFF`, `G_SELECTION`, and
  sub-device `S_CTRL`/`QUERYCTRL`), through `libc`, with the structs declared locally.
- `sensor`: exposure in microseconds to lines (`lines = exposure_us / 29.63`, the real line time, not the board file's 29.0), gain 0 to
  240 through `ANALOGUE_GAIN`, `VBLANK`, and the high-conversion-gain private ioctl once the bring-up shows its payload. Route 1 only (the
  driver's controls). Direct I2C registers (route 2) are deferred.
- `capture`: open the node, request 3 or 4 mmap buffers (bring-up decides), stream, discard the first buffer, return frames; always stream
  off and release buffers on drop and on a signal.
- `fits`: a writer for 16-bit frames, header cards modelled on stock's saved frames (size 1080 wide by 1920 tall, `BZERO` 32768,
  `EXPTIME`, gain, `BAYERPAT`, pixel size and focal length so the solver derives the scale). No `SITELAT`, `SITELONG`, `RA` or `DEC`.
- CLI: `freestar-capture --node /dev/video1 --subdev /dev/v4l-subdev2 --exposure-us N --gain N [--count N] --out DIR`; output is one JSON
  line per frame (path, mean, timing). Errors are named reasons, as in `freestar-solve`.

## Proof on the unit (owner present)

1. Stop `freestar-stock-world`; confirm the imager is gone and the nodes are free (`fuser`).
2. Identify the raw node by trying `video0` then `video1`; one frame at 10 ms and gain 0.
3. The first comparison is a bias frame (the shortest exposure the sensor allows) against stock's `bias.fit` in `/home/pi/.ZWO/DarkLibrary`.
   The library's master darks are 10, 20 and 30 s, so comparing darks needs exposures past the 3 s master-mode limit; that step waits for
   the bring-up answer on long exposures and is not assumed. Short darks up to 2 s are compared with each other for stability.
4. Start `freestar-stock-world`; confirm `test_connection` on 4700 and the five Freestar services.

Stock frames are 1080 wide by 1920 tall and the sensor delivers 1920 by 1080, so the writer rotates 90 degrees clockwise, which turns the
sensor's RGGB into stock's `BAYERPAT` GRBG; the proof checks that against a stock frame. Stock's `BIAS` card reads 466.

Exposures past about 3 s may need slave mode; whether the driver does it from the controls alone is a bring-up question, not assumed.

## Testing off the unit

Unit tests for exposure and gain arithmetic, the 12-bit unpack, the FITS writer (read back through the solver's reader), argument
parsing and every named error; the V4L2 layer behind a trait with a fake that returns scripted frames.

## Left to the builder

The ioctl struct layouts (from the kernel headers in the 4.19 tree), buffer count, whether `EXPBUF`/dma-buf is worth it for stage 4
(not for stage 3), and the comparison's thresholds, which come from the stock darks.

## Deferred

The camera daemon (stage 4); direct I2C control; exposures past the master-mode limit; star-mode and long-exposure capture; the ISP.
