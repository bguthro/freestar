# Hardware H.264 encoder on the unit

Plan: `docs/superpowers/plans/2026-12-18-hardware-encoder.md`. Design: `docs/superpowers/specs/2026-12-18-hardware-encoder-design.md`.

## Task 3 spike (2026-12-18, release 0.3.1-612, Freestar boot, hand-over on, no view running, unit indoors)

`os/mpp/spike.c` (run by `os/mpp/spike.sh`) opens the encoder-only Rockchip MPP library (pinned commit in `os/mpp/pin.env`), feeds it
generated I420 pictures (8 different ones in turn, so the generator is not what is timed) and writes Annex B. It uses the video encoder
block only: no camera, no sensor. Settings: High profile, level 4.1, CABAC, CBR 6000 kbit/s, 30 fps, a key picture every 30,
SPS and PPS before every key picture.

| Size | Pictures | Rate | CPU (of one core) | Bit rate | Key pictures |
|---|---|---|---|---|---|
| 1080 x 1920 | 3000 in 31.96 s | **93.9 fps** | 11% | 7522 kbit/s | 100 (one in 30) |
| 720 x 1280 | 600 | 161.6 fps | 25% | 6284 kbit/s | 20 |
| 536 x 960 (zoom 1) | 600 | 251.1 fps | 28% | 7092 kbit/s | 20 |
| 264 x 480 (zoom 2) | 600 | 568.1 fps | 44% | 7056 kbit/s | 20 |

Gate of the plan (full size at 30 fps or better, MPP opens, DRM buffers allocate): **passed, three times over**. SoC temperature went
33.0 to 35.2 C over the 32 s full-size run.

What was seen:
- `mpp_create`, `mpp_init` (encoder, AVC), `MPP_ENC_SET_CFG`, `MPP_ENC_SET_HEADER_MODE (EACH_IDR)` and DRM buffers all worked as root;
  `/dev/mpp_service` is 0666 but the DRM allocator opens `/dev/dri/card0` (root, group video), so the daemon needs that access
  (camerad already runs as root).
- The 1080 x 1920 output decodes with ffmpeg without error: `profile=High level=41 1080x1920 yuv420p`, the same profile as stock's stream.
- NAL order per key picture: SPS (7), PPS (8), SEI (6), SEI (6), IDR (5); then slices (1). The SEI sits between the parameter sets and the
  IDR, so a reader looking for the IDR must look past more than 64 bytes (the spike did not, at first).
- Strides are 16-aligned (1080 -> 1088, 1920 -> 1920, 536 -> 544, 264 -> 272); the picture is passed with `hor_stride`/`ver_stride`.
- The library leaks buffers it reports at exit when the buffer group is dropped without putting each buffer; the daemon must put its own.

Not yet tried: the stock imager and the Freestar encoder at the same time (stock does not stream during the hand-over, so not needed
for now), a picture that is not a multiple of 16 in height (1080 is 1088 aligned; the plan uses 1080 x 1920 and 536 x 960 and
264 x 480 only), and bit-rate behaviour on a real, noisy picture (Task 5).

## Task 4 and 5: the encoder in viewd (2026-12-18, release 0.3.1-623, installed after a park, unit indoors)

- `MppEncoder` (`daemons/camera/mpp_shim.c`, cargo feature `mpp`) on the unit: the ignored test
  `the_hardware_encoder_starts_on_a_key_picture_with_sps_and_pps_and_obeys_a_key_request` passes (30 pictures at 1080 x 1920, first is a
  key picture with SPS and PPS ahead of the IDR, a key requested at picture 15 comes, a short buffer is refused).
- viewd's journal after the install: `freestar-viewd: hardware H.264 encoder (full size stream)`; `ldd` finds
  `librockchip_mpp.so.1` in `/usr/lib/freestar` (rpath).
- A scenery view started through the front, read with ffprobe on `rtsp://<unit>:4554/stream`: `codec_name=h264 profile=High width=1080
  height=1920`, the size and profile stock streams. Rate: 81 pictures in 12.07 s of stream time, **about 6.7 a second**, with viewd at about
  207% of 400% CPU, camerad 64%, SoC 42.7 C. The encoder is not the limit (it does 94 a second); the colour stage is (Task 6).
- The recording tests in `view::control` are load-flaky when run in parallel as debug builds on the Mac (they failed 2 of 3 runs on the
  commit before this work too); they pass single-threaded (`cargo test -- --test-threads=1`: 137 passed).

## Task 6: the colour stage at full size (2026-12-18, releases 623 to 625)

`colour_stage_time` (an ignored test in `colour.rs`, release build, run on the idle unit) times `haze` and `develop` on a synthetic
1920 x 1080 frame. Develop is spread over the four cores already.

| Version | 1080 x 1920 develop | 720 x 1280 develop |
|---|---|---|
| first version (release 623) | 92.9 ms (luma 39 + colour 27 per thread, stretch 6 single-threaded) | 41.0 ms |
| tiles along the sensor row, tight luma loop, tiled colour, parallel stretch | 59.1 ms | 31.3 ms |
| each sensor row weighed once for the two windows it is in | 48.7 ms | 28.4 ms |
| unscaled pictures developed in the sensor's order, turned after in tiles with the contrast folded in, mean from the luma pass (release 625) | **46.1 ms** | 29.8 ms (the old path, used only without the hardware encoder) |

`haze` costs 4.3 ms on top. Findings: the Cortex-A7 is in order, so long dependent chains (load, multiply, table, store) cost about
3 times what an instruction count says; removing the colour arithmetic outright saved only 8 ms of 49, so the strided memory pattern and
latency, not the arithmetic, dominated. Compiling for `cortex-a7` changed nothing measurable. Rust's NEON intrinsics for 32-bit ARM are
not stable, so NEON would mean C in the shim (not done).

The new path gives the same pixels as the first version (a frozen copy of it is in the tests: `the_developed_picture_equals_the_first_version_...`,
4 sizes x 3 white balances, bytes equal; it fails if a tap or phase is wrong, checked by breaking one). One change: the exposure's mean
brightness is over every pixel now, not every 7th (the test allows 2 levels; the cases tried were equal).

Stream on the unit, release 625, indoors, scenery view, ffprobe + ffmpeg on `rtsp://<unit>:4554/stream`: 1080 x 1920 High, **116 pictures
in 12.05 s = 9.6 a second** (6.7 before). The view settled on a 77 ms exposure in the room, which caps the camera at about 13 a second,
so this indoor figure is the room, not the colour stage; viewd 171% and camerad 71% of 400% CPU, SoC 45.8 C. The stage alone allows about
20 a second (develop 46 + haze 4 ms). Daylight shows the real number: **to be measured outdoors** (exposure of a few ms).

Not done: NEON in C, the RGA unit, a lower fixed rate. If daylight shows well under 30, the choices are NEON for luma and colour, or a
steady lower rate (never a smaller picture).

## Task 7 step 1: a recording at full size (2026-12-18, release 625, indoors)

An `start_record_avi` / `stop_record_avi` pair during a scenery view: the saved mp4 is `h264 High 1080 x 1920`, 74 pictures in 7.67 s
(9.6 a second, the same indoor rate as the stream), and ffmpeg decodes it with no error. The recorder already took its size from the
stream; nothing needed changing. The test file was deleted from the unit (the owner's own recordings were left alone).
Still to do: the owner runs the app (live view, photo, a recording, zoom) and the outdoor rate.

## Outdoors: 4x "blocky" on release 625, bitrate fix in 628 (2026-12-18, owner recordings of pine needles in wind)

- Release 625 recordings: 1x 1080 x 1920 at 9.3 a second but only 1.34 Mbit/s (asked 4.1), 4x 264 x 480 at 16 a second, 0.55 Mbit/s. The rate control had been
  told 30 pictures a second while the stream runs at 9 to 16, so each picture got a third to a half of its bits. Release 628: the encoder is told 15 a
  second and given `hardware_kbps` (full size 9.3 Mbit/s, zoomed at least 2.5). Delivered: 4x 2.68 Mbit/s, 1x 5.69 Mbit/s.
- 4x still looked "blocky" to the owner. Daylight exposure settles at 0.98 ms, so it is not exposure blur. A 4x frame of ours shows moving needles
  sheared into horizontal stair-steps and streaks; the owner's stock 4x recording of the same scene (one frame compared, not the same instant)
  shows the same shear and streaks, and is softer. Stock 4x: 0.47 Mbit/s; stock 1x: 30 a second at 2.1 Mbit/s. So the shear on fast-moving needles is
  the sensor's row-by-row readout, which stock has too, and not the encoder. Not proved with a controlled test (an x264 run of the same scene would
  settle encoder against source).

## Daylight stream rate at 1x and 4x (2026-12-18, owner's scope outdoors, release 630 to 631)

Measured with `ffmpeg -c copy` on the RTSP stream for 15 seconds, and viewd's own timing line (one per 100 pictures).

| What | 1x (1080 x 1920) | 4x (264 x 480) |
|---|---|---|
| Stream rate, release 630 | 9.4 a second (141 pictures in 15 s) | 16.3 a second (245 in 15 s) |
| Exposure | 0.8 to 0.9 ms | 1.4 ms |

Where a 1x picture's time goes (milliseconds, release 630): 44.5 waiting for and reading the frame, 63.9 colour, nothing else. The frame read is a
4 MB socket read and a byte-to-pixel pass, done on the same thread as the colour work.

Changes in release 631: the frame is read straight into the 16-bit buffer (no second copy), the scenery view reads the next frame on a thread of its own
(`client::Latest`, keeps only the newest), and the three colour passes take small chunks from one shared queue instead of equal bands.
Result: frame wait 44.5 to 2.5 ms, colour 64 to 87 ms, total 108 to 89 ms, about 11 pictures a second.

The colour stage got slower because the cores are all busy. `top -H` during the stream: 1.2% idle, 73.5% user, 21.7% system, clock at the maximum
1.512 GHz, SoC 39.6 degrees C. So the limit is CPU, not a clock, heat or the encoder. The encoder uses about 10% of one core. The same stage ran in
46 ms alone on the unit (colour benchmark), so it costs about twice that when the camera service, the reader and the RTSP server share the four cores.

CPU pinning is not the next step: it moves work between cores but there is no idle core to move it to. The remaining levers, in order of size:
the colour stage's inner loops in C with NEON (the Cortex-A7 is in-order, so lookup-and-store loops cost about 3 times their instruction count); the
system time (22%, socket copies of 4 MB frames and the encoder's cache flushes); and asking whether stock's ISP can hand us debayered pictures.

## NEON colour stage, camerad copy and send (2026-12-18, releases 633 to 636, scope outdoors in daylight, 1x)

| Release | What changed | 1x stream | Per picture in viewd | Camerad per frame |
|---|---|---|---|---|
| 630 | | 9.4 a second | 108 ms (frame 44, colour 64) | |
| 631 | frame read overlaps the colour work, shared work queues | about 11 | 89 ms (frame 2.5, colour 87) | |
| 633 | colour stage in C with NEON (`colour_neon.c`) | 13.4 | 74 ms (frame 17, colour 57) | |
| 634 | camerad sends the frame's own bytes, logs its split | 14.2 | 70 ms | copy 45 ms, send 24 ms |
| 635 | camerad sends on its own thread | 13.2 | 76 ms (everything stretches under load) | copy 58, send 38 |
| 636 | camerad copies the driver buffer 128 bytes at a time (`vldm`), 2 threads | **16.7** (336 pictures in 20 s) | 59 ms (frame 5, colour 54) | copy 31 ms, sensor wait 11, send 35 |

- Colour stage alone on the idle unit: develop 46 to **25.0 ms** (haze 4.3 ms on top). The NEON kernels give the same pixels as the first
  version (the frozen reference test, now with two odd-size windows so the plain-C tails are covered; the contrast stretch is integer maths,
  floor((6 d + 2) / 5), checked against the float table for every brightness and mean). The kernels also run on the Mac's arm64 NEON, so the
  suite tests them there; the unit ran the copy test on its own armv7 path.
- Unpacking compact 12-bit costs 10.6 ms on ordinary memory; the rest of camerad's 45 ms was reading the driver's uncached buffer. Copy threads
  (before the `vldm` change): 4 threads 57 ms, 2 threads 67 ms (but a faster stream, 15 against 12.8 a second), 1 thread 90 ms.
  After `vldm`: 4 and 2 threads both 31 ms.
- Left: the cores are still full. `top` during the stream shows 39.5% system time: the kernel copies each 4 MB frame into the socket and out
  again (8 MB a frame), and fresh 4 MB buffers fault in on both sides. A shared-memory frame hand-off between camerad and viewd would remove
  most of it. Viewd's colour stage takes 54 ms in the stream against 25 ms alone, because of that and the camera daemon. CPU pinning is not
  the answer while no core is idle.

## Shared-memory frame hand-off (2026-12-18, release 639, scope outdoors in daylight, 1x)

Design: `docs/superpowers/specs/2026-12-18-camera-shm-handoff-design.md`. Camerad unpacks the driver's buffer straight into one of 4 places in a
tmpfs file and tells viewd the place; viewd reads the frame in place and gives the place back when the frame is dropped.

| | 636 (socket) | 639 (shared memory) |
|---|---|---|
| 1x stream | 16.7 a second | **23.0** (460 pictures in 20 s) |
| viewd, a picture | 59 ms (frame 5, colour 54) | 43.6 ms (frame 4, colour 39) |
| camerad, a frame | copy 31 ms, sensor wait 11, send 35 | copy 19.5 ms, sensor wait 17.8 |

- `/dev/shm` is empty when the view stops (the file goes with the stream), and the owner's app opened a live view on the new release and got
  a stream (a frame file was in `/dev/shm` while it ran). One frame from the stream looks right: colour, orientation, exposure.
- Found on the way: the imaging crate (stackd) also builds on the camera crate's `RawFrame`; the first build of release 637/638 failed there
  because only the camera crate had been tested. Check `daemons/imaging` whenever the camera crate's public types change.
- Still open: 23 a second against stock's 30. Viewd's colour stage takes 39 ms in the stream against 25 ms alone, so the cores are still
  shared with camerad (the uncached copy), the encoder and the RTSP server.

## Code review of the encoder work (2026-12-18, `/code-review high`, release 642)

Fixed, each with a test that failed first: the Dockerfile fallback now deletes a library whose decoder check failed (it would have shipped); a client
that stops reading ends the stream after 10 s instead of wedging camerad (a regression from release 635); the frame ring is reserved with
`posix_fallocate` and camerad sweeps `freestar-frames-*` at start; the fast colour path needs even picture sizes (odd ones panicked a worker);
viewd falls back to x264 at the same size when the hardware encoder will not open. Deferred (`deferred.md`): the encoder shim's late packet
after a 200 ms timeout, and the control lock in `Control::cut`. The NEON kernels were checked and nothing was found.
On the unit, release 642: 1x streams at 22.9 pictures a second (457 in 20 s), `/dev/shm` is empty after the view stops.
