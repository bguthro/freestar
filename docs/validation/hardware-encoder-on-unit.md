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
