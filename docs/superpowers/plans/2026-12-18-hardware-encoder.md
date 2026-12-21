# Hardware H.264 Encoder Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (the owner has not asked for subagents). Steps use checkbox (`- [ ]`) syntax.

**Goal:** the scenery stream and recordings at 1080 x 1920 and as close to 30 fps as the colour stage allows, encoded by the SoC's hardware encoder through Rockchip's MPP built encoder-only, with x264 at 720 x 1280 as the fallback.

**Architecture:** a pinned MPP source is fetched, checked and cross-built in the OS build container (no decoder compiled), installed in the image with its licence texts; a small C shim over MPP (like `x264_shim.c`) sits behind the `Encoder` trait in `daemons/camera/src/view/encode.rs` as `MppEncoder`; viewd tries it first and falls back to `X264`. The colour stage is measured, then made fast enough in the cheapest order.

**Tech Stack:** C (MPP, shim), CMake in the Docker build image, Rust 1.94.1 (`daemons/camera`), shell, Python (repo wiring tests in `tools/tests/`).

**Spec:** `docs/superpowers/specs/2026-12-18-hardware-encoder-design.md` (approved 2026-12-18).

## Global Constraints

- No ZWO binary or library, at build or at run time (nothing from `/run/freestar/stock-p6`). No MPP source, build output or captured frames committed; only `os/mpp/pin.env`, scripts and the shim.
- Nothing under `mpp/codec/dec/` except `dec/common` (the shared helper, not named in the notice, linked by the codec core) is compiled or shipped: the 12 files the DMCA notice names are all there. H.264 encoding only.
- If the pinned MPP cannot be fetched or built, the image still builds and viewd runs on x264 as today.
- `os/build.sh`: no apostrophes in comments. Release from a clean tree, `out/p3i/zImage`, built in the background; standing approval covers park, install and reopen to the horizon.
- Rust: `cargo test` and `cargo clippy --all-targets -- -D warnings` clean in `daemons/camera` (the Mac build has no `mpp` feature); Python: `uv run pytest` in `tools/`.
- Report measured frame rates and temperatures as measured; do not promise 30 fps.

## Review Focus

- MPP opens but the DRM buffer allocator fails on this 4.19 kernel: the spike must say so and stop (Task 3 gate), not fall through to a guess.
- A decoder object slips into the build: Task 1's check fails the build on any object path under `codec/dec/` other than `dec/common/`.
- The hardware encoder fails mid-stream (device busy, packet error): viewd must end the view cleanly with the existing encoder-failure path, not hang the stream.
- The first picture after a (re)start: it must be a key picture with SPS and PPS, or a late-joining app cannot play it.
- Stream size changes at zoom: zoom crops stay at stock's sizes (536 x 960, 264 x 480); only zoom 0 grows.

---

### Task 1: Fetch, check and build MPP, encoder only

**Files:**
- Create: `os/mpp/pin.env` (`MPP_REPO`, `MPP_COMMIT`, `MPP_SHA256` of the tarball), `os/mpp/build-mpp.sh`, `os/mpp/check-objects.sh`
- Modify: `os/Dockerfile` (add `cmake make libdrm-dev:armhf`, run the build into `/opt/mpp-armhf`), `.gitignore` if `out/mpp` is not covered
- Test: `tools/tests/test_mpp_build.py`

**Interfaces:**
- Produces: `/opt/mpp-armhf/{include/rockchip/*.h,lib/librockchip_mpp.so*}` in the build image, `/opt/mpp-armhf/objects.txt` (every compiled object path), and `os/mpp/check-objects.sh FILE` exiting non-zero if any line contains `codec/dec/`.

- [ ] **Step 1: Write the failing test** `tools/tests/test_mpp_build.py`: `check-objects.sh` passes on a list of `mpp/codec/enc/h264/h264e_api.c.o` style paths and fails (non-zero, message names the path) on one containing `mpp/codec/dec/h265/h265d_ps.c.o`; `pin.env` has a 40-hex commit and a 64-hex sha. (Built 2026-12-18: 172 objects, only `dec/common` under `codec/dec/`; the library is ARMv7 hard-float and needs only libc and libm; no libdrm.)
- [ ] **Step 2: Run it** (`cd tools && uv run pytest tests/test_mpp_build.py`); Expected: FAIL (files missing).
- [ ] **Step 3: Write `check-objects.sh` and `pin.env`.** The commit is the current head of `develop` at <https://github.com/HermanChen/mpp>; record its SHA-256 from the downloaded tarball (`curl -L .../tar.gz/<commit>`).
- [ ] **Step 4: Write `build-mpp.sh`**: download the tarball with the pinned hash check, cross-compile with `arm-linux-gnueabihf-gcc` via CMake. The decoders must not be in the build: first read the pinned tree's `mpp/codec/CMakeLists.txt` and `mpp/CMakeLists.txt` for the option that turns the decoder sources off (names are in the source, not assumed); if none exists, patch the source list in the build script (a sed on the unpacked tree, in the script, not committed). Write `objects.txt` from the build tree and run `check-objects.sh` on it.
- [ ] **Step 5: Wire into the Dockerfile**, build the image (`docker build os/`), and read `objects.txt` yourself. Expected: no `codec/dec`; `librockchip_mpp.so` is ELF 32-bit ARM hard-float (`file`).
- [ ] **Step 6: Run the test; commit** (`os: build Rockchip MPP encoder-only in the image build container`).

### Task 2: Install the library and its licences in the image

**Files:**
- Modify: `os/build.sh` (copy `librockchip_mpp.so*` and the library's licence texts and a `NOTICE` into the root; list the compiled objects as `/usr/share/doc/freestar-mpp/objects.txt`), `os/packages.txt` (the runtime package for libdrm, `libdrm2`), `os/README.md` (one paragraph)
- Test: `tools/tests/test_mpp_build.py` (extend: `build.sh` mentions the library, the notice and has no apostrophe in the lines added)

**Interfaces:**
- Consumes: Task 1's `/opt/mpp-armhf`. Produces: `/usr/lib/librockchip_mpp.so.*` and `/usr/share/doc/freestar-mpp/` on the unit.

- [ ] **Step 1: Extend the test** (build.sh copies the library, writes the notice, comments have no apostrophe); watch it fail.
- [ ] **Step 2: Edit `os/build.sh`.** If the pin could not be built, skip the copy and print one line; the rest of the build is unchanged.
- [ ] **Step 3: Run the tests; read `os/check-reproducible.sh`** and confirm the added copy keeps timestamps from `SOURCE_DATE_EPOCH`. Commit.

### Task 3: The spike on the unit (gate)

**Files:**
- Create: `os/mpp/spike.c` (kept in the repo as a probe), `os/mpp/spike.sh` (build with the cross compiler against `/opt/mpp-armhf`, copy to the unit, run, remove)
- Modify: `docs/validation/` new `hardware-encoder-on-unit.md`

**Interfaces:**
- `spike WIDTH HEIGHT FRAMES KBPS OUT.h264`: opens MPP for AVC encoding, feeds generated I420 gradient frames with a moving bar, writes Annex B to OUT, prints fps, CPU time and the device temperature. Exit code 2 when MPP cannot open or the buffer allocator fails, with the failing call named.

- [ ] **Step 1: Write `spike.c`** over MPP's public API in the pinned headers (`rk_mpi.h`: create and init a context as an encoder for `MPP_VIDEO_CodingAVC`, an encoder config for size, input format `MPP_FMT_YUV420P`, constant-bitrate rate control and a one-second GOP, a DRM buffer group, put frame, get packet). Confirm every name against the headers in the pinned tree before use.
- [ ] **Step 2: Build and install the library on the unit for the test only** (`scp` the `.so` to `/tmp`, `LD_LIBRARY_PATH`), run it at 1080 x 1920 for 300 frames **with the hand-over on and the camera idle** (an owner-approved window is not needed: no camera access).
- [ ] **Step 3: Decode the output** (`ffprobe -show_streams`, `ffmpeg -v error -i out.h264 -f null -`) on the Mac; expected: H.264, 1080x1920, zero decode errors.
- [ ] **Step 4: Gate.** Write the frames a second, CPU use and temperature into `hardware-encoder-on-unit.md`. If it cannot open, cannot allocate buffers or encodes under 30 fps, stop and report to the owner with the numbers; do not continue to Task 4.
- [ ] **Step 5: Also run 720 x 1280 and 536 x 960** (the fallback and zoom sizes) for the same table. Commit.

### Task 4: `MppEncoder` behind the trait

**Files:**
- Create: `daemons/camera/mpp_shim.c` (`fs_mpp_open(width,height,fps,kbps) -> *void`, `fs_mpp_encode(h, i420, pts_ms, key, **out, *is_key) -> int bytes`, `fs_mpp_close(h)`: the x264 shim's shape), 
- Modify: `daemons/camera/build.rs` (compile `mpp_shim.c` and link `rockchip_mpp` only with cargo feature `mpp`; the search path from `FREESTAR_MPP_DIR`), `daemons/camera/Cargo.toml` (feature `mpp`, off by default), `daemons/camera/src/view/encode.rs` (`MppEncoder::new(width, height, fps, kbps) -> Result<MppEncoder, EncodeError>` and `impl Encoder`), `os/build.sh` (camera build gets `--features mpp` and `FREESTAR_MPP_DIR=/opt/mpp-armhf` when Task 1 produced it)
- Test: `daemons/camera/src/view/encode.rs` tests; the real encoder is checked on the unit

**Interfaces:**
- Consumes: the shim above. Produces: `MppEncoder: Encoder` returning `AccessUnit { data (Annex B, SPS and PPS before every key picture), key, pts_ms }`.

- [ ] **Step 1: Failing test** (host, no library): in `encode.rs`, `a_wrong_sized_picture_is_refused_by_every_encoder_through_one_check` calls `check_size` with the sizes `MppEncoder` will use (1080 x 1920, 536 x 960, 264 x 480) and a short buffer; and `MppEncoder` is asserted `Send` with a compile-time check. Watch it fail to compile, then add `MppEncoder` (behind `#[cfg(all(target_os = "linux", feature = "mpp"))]`) so the Mac build still compiles the test.
- [ ] **Step 2: Implement the shim and `MppEncoder`**; SPS and PPS are requested with every key picture (the MPP header-mode setting for "each IDR"; confirm the name in the headers).
- [ ] **Step 3: On the unit** (a cross-built `viewd` with the feature is Task 5): run the spike's output through `freestar-viewd`'s RTP packetiser is not needed; here, add a `#[test] #[ignore]` that encodes 30 generated frames and checks a key picture first and SPS and PPS present, run with `--ignored` on the unit.
- [ ] **Step 4: `cargo test` and clippy (no feature) clean; build once with `--features mpp` in the container.** Commit.

### Task 5: viewd chooses the encoder and the stream size

**Files:**
- Modify: `daemons/camera/src/bin/viewd.rs` (the `encoders` closure: try `MppEncoder` at the asked size and 30 fps first, else `X264`), `daemons/camera/src/view/control.rs` (zoom 0 size and the picture period follow the encoder that opened: 1080 x 1920 and about 33 ms with MPP, 720 x 1280 and 90 ms without; zoom crops unchanged; `FOCUS_CENTER` and the photo size are already full size)
- Test: `daemons/camera/src/view/control.rs` tests with a fake encoder factory

**Interfaces:**
- Consumes: `MppEncoder`, `X264`. Produces: `stream_size(roi)` and the period depend on a `hd: bool` the opener reports.

- [ ] **Step 1: Failing tests:** `a_hardware_encoder_that_opens_gives_a_full_size_stream_at_zoom_0` and `one_that_does_not_open_falls_back_to_720_x_1280_at_90_ms` (fake factory); zoom 1 and 2 keep 536 x 960 and 264 x 480 either way.
- [ ] **Step 2: Implement; run the suite and clippy.** Commit.
- [ ] **Step 3: Build a release in the background (`os/build.sh out/p2 out/os`), package with `out/p3i/zImage`, park, install, reopen to the horizon.**
- [ ] **Step 4: On the unit with the app's scenery view open:** `ffprobe` on `rtsp://<unit>:4554/stream`: expected 1080x1920 H.264; measure frames a second. This is the number the colour stage then has to lift (expected well under 30 until Task 6).

### Task 6: The colour stage at full size

**Files:**
- Modify: `daemons/camera/src/view/colour.rs`, `control.rs` as the measurement dictates; `docs/validation/hardware-encoder-on-unit.md`
- Test: `colour.rs` tests (outputs must not change: every existing test stays green, plus a golden-pixel test for any rewritten loop)

- [ ] **Step 1: Measure** per stage on the unit at 1080 x 1920 (capture copy, unpack, luma and chroma, encode, write), with the existing logging or a timing build; write the table.
- [ ] **Step 2: Apply wins in this order, re-measuring after each, stopping when 30 fps is reached or the list is exhausted:** (a) loop restructuring and NEON for the luma pass; (b) the chroma pass at half resolution only where it is not already; (c) the hardware 2D unit (`/dev/rga`, root only) for any conversion it can do, if the daemon can run with the access; (d) a lower picture rate (never a smaller picture): the highest steady rate the stage holds.
- [ ] **Step 3:** each change test-first: the new loop equals the old on the existing tests and a golden-pixel test of a coloured mosaic. Commit each.
- [ ] **Step 4: Record the rate reached, CPU use of viewd and camerad, SoC temperature, and the guider's request latency under load** (`freestar-guider` traces in the owner's Tempo are available).

### Task 7: Recordings at full size, the app, the docs

**Files:**
- Modify: `daemons/camera/src/view/record.rs` (it takes its size and rate from the stream; confirm and test), `docs/STATUS.md`, `docs/research/deferred.md` (close the SD row, add what remains), `docs/validation/hardware-encoder-on-unit.md`
- Test: `record.rs` tests (a recording made with the full-size fake encoder has full-size samples)

- [ ] **Step 1:** test and implement the recorder following the stream size; on the unit `ffprobe` a recording: 1080 x 1920, its frame rate and duration, decodes without error.
- [ ] **Step 2: The owner runs the app** against the new stream (live view, photo, a recording, zoom) and reports; fix what it shows.
- [ ] **Step 3: Update `STATUS.md` (installed release, the encoder line) and `deferred.md`; commit and push.**
