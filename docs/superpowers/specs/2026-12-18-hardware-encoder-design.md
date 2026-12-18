# Hardware H.264 encoder for the scenery stream and recordings: design

Date: 2026-12-18. Status: awaiting the owner's approval.

## Why

The app's scenery view and the recordings are stock's 1080 x 1920 at 30 fps (measured with `ffprobe` on stock, 2026-12-18). Ours are 720 x 1280 at 10 fps or less, recordings
included. The owner calls this a parity gap (it is on `docs/research/deferred.md`). Two things limit us, and the encoder is only one of them:

| Stage | Today | Needed for 1080 x 1920 at 30 fps |
|---|---|---|
| H.264 encode | x264 on the four A7 cores: 15.9 fps at full size, alone (`validation/video-encoder-on-unit.md`) | the SoC's hardware encoder |
| Colour (debayer, white balance, curve, to 4:2:0) | 80 to 135 ms a picture at full size on the CPU, about 7 fps | 33 ms a picture, shared with everything else |

## Goals

- The live stream, and recordings, at 1080 x 1920 and as near 30 fps as the colour stage allows; the number reached is measured and written down, not promised.
- The hardware encoder behind the existing `Encoder` trait in `daemons/camera/src/view`, with x264 at 720 x 1280 as the automatic fallback when the encoder cannot be opened.
- Open source only, built into the Freestar image; nothing from ZWO.

## Non-goals and anti-goals

- No decoder, no H.265, no VP9, no AV1. Only H.264 encoding.
- No ZWO binary, no stock copy of the library on its partition (`/run/freestar/stock-p6`), at build or at run time.
- No change to the picture's look, the zoom crops or the 4800 raw view in this work.
- Not a failure to be avoided at all costs but one to report plainly: if the colour stage cannot reach 30 fps, the stream runs at the rate it can reach, at full size, and the gap is logged.

## The library and the licence (the owner's decision: build Rockchip's MPP ourselves)

- Rockchip MPP is Apache-2.0. Its GitHub repository (`rockchip-linux/mpp`) was disabled in December 2025 after an FFmpeg contributor's DMCA notice
  ([the notice](https://github.com/github/dmca/blob/master/2025/12/2025-12-18-ffmpeg.md); [coverage](https://linuxiac.com/github-takes-down-rockchip-mpp-repository-after-ffmpeg-copyright-claim/)).
- The notice names 12 files, all decoders: `mpp/codec/dec/av1/*` (4), `mpp/codec/dec/h265/*` (3: `h265d_codec.h`, `h265d_parser.c`, `h265d_ps.c`), `mpp/codec/dec/vp9/*` (5), "and possibly others". Its complaint
  is removed copyright notices, false authorship and relicensing of FFmpeg LGPL code.
- **Our position:** we build the library with every decoder left out (nothing under `mpp/codec/dec/` is compiled or shipped, except `mpp/codec/dec/common`, the shared helper the codec core links, which the notice does not name) and with H.264 encoding only. The notice names no encoder file. That is not a legal opinion
  and "possibly others" stays open: the build records which files went into the binary, and the image carries the library's licence texts.
- The source is not committed to this repository. A script fetches a pinned commit of the public `develop` repository at <https://github.com/HermanChen/mpp> (4,623 commits; it holds a `LICENSES` directory and
  a `debian` packaging directory), checks its hash and builds it under `out/`. If the pin cannot be fetched, the image builds without the library and the fallback runs.

## What is already on the unit

- Kernel 4.19.111 has the encoder driver built in: `/dev/mpp_service` (mode 0666). `/dev/rga` (2D accelerator, root only) and `/dev/dri` exist.
- There is no `/dev/ion` and no `/dev/dma_heap`; MPP's DRM buffer allocator is the likely path. This is the first thing the spike proves.
- The library is not in our image. Debian trixie has no package of it.

## Approaches (the owner chose 2)

1. Our own thin userspace driver for `mpp_service`. Cleanest and largest; not chosen.
2. **Build MPP from the public community repository, encoder only.** Chosen.
3. Load stock's copy at run time. Not chosen (a dependency on ZWO's binary).
4. Stay on x264 at a lower rate. Not parity.

## Plan in four stages (each ends on the unit with numbers)

1. **Build and spike.** `os/` fetch-and-build script for MPP (encoder only, armv7 hard-float, Debian trixie toolchain as the rest of the image), installed in the image. A small test program encodes a generated
   1080 x 1920 NV12 pattern through MPP at full speed: frames a second, CPU use, a decodable stream (`ffprobe`/`ffmpeg`). Gate: if MPP cannot be opened or cannot encode 1080 x 1920 at 30 fps, stop and report.
2. **Encoder behind the trait.** A Rust binding (a thin FFI layer over the few MPP calls: init, config, put frame, get packet) as `MppEncoder`; viewd chooses it when it opens, else x264. Packets in Annex B
   as the RTP packetiser and MP4 writer already take them. Tests with a fake; the real one on the unit.
3. **The colour stage at full size.** Measure first where the 80 to 135 ms goes; then the cheapest wins in order: NEON or restructured loops, the hardware 2D unit for any conversion it can do, then fewer pictures (a lower
   rate) rather than a smaller size. Output: the frame rate reached at 1080 x 1920, auto-exposure and white balance unchanged.
4. **Recordings and stream together.** Switch the stream size and the recorder to full size, keep zoom crops as they are (they are already stock's sizes), run the app against it (the owner), update `STATUS.md`, `deferred.md`
   and the validation note.

## Risks and what the builder decides

- The DRM allocator may not work on this kernel: then the spike says so, and the next step is a decision with the owner.
- MPP's build may pull in decoder files by default: the build script selects sources explicitly; a check lists the compiled object files and fails if any is under `codec/dec/`.
- CPU budget: viewd plus camerad at 30 fps full size may heat the SoC or starve the guider; stage 3 and 4 measure temperature and the other daemons' latency.
- Rate control, GOP length and bitrate: start from stock's stream (read from its SPS and the observed bitrate with `ffprobe`), settle in stage 1.
- The app must accept the stream: it already takes stock's 1080 x 1920 at 30 fps, so this should be the same as stock.

## Approval

Nothing is built until the owner approves this design. Then the plan goes in `docs/superpowers/plans/2026-12-18-hardware-encoder.md`.
