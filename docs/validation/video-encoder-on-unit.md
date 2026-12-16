# H.264 encoding on the unit (2026-12-16)

The question for scenery and planet modes: can we produce the app's video stream?

## Software: Debian's x264, four Cortex-A7 cores

Generated 4:2:0 frames (gradients, blocks, light grain, slow pan), `--tune zerolatency --threads 4`, 4 Mbit/s, encoder alone (no debayer, colour or streaming beside it). Release 0.3.1-467, SoC 43 to 45 C across the run.

| Size (portrait) | ultrafast | superfast |
|---|---|---|
| 1080x1920 | 15.9 fps | 9.8 fps |
| 720x1280 | 30.0 fps | 19.8 fps |
| 540x960 | 48.0 fps | 31.7 fps |

x264 is GPL, compatible with this repository. The binaries were run from `/tmp` and removed.

## Hardware

The vendor kernel has the encoder driver built in (`mpp_rkvenc`, `/dev/mpp_service`). The userspace library is Rockchip's MPP. Its repository was disabled on GitHub after a DMCA notice from the FFmpeg project, which says it copied LGPL code and relicensed it ([Hackaday, 2026-01-05](https://hackaday.com/2026/01/05/github-disables-rockchips-linux-mpp-repository-after-dmca-request/)); no restoration was found. It was not downloaded, built or tried. Stock's own copy of the library is not ours to ship.

## Not tested

Encoding real camera frames; the CPU cost of debayer, colour and exposure control beside the encoder; whether the app accepts a stream smaller than 1080x1920; the RTSP server.

## The app's stream transport (2026-12-16, stock, app in Scenery)

One TCP connection from the phone to port 4554 and no UDP socket for it, so the media is RTP interleaved on the RTSP connection.
Whether zoom 1 crops or shrinks is still open: it needs a scene with detail.

## The scenery stream on the unit, test pattern (release 0.3.1-475-g24e12a3, hand-over on, 2026-12-16)

`ffprobe` and `ffmpeg` on the Mac against `rtsp://<unit>:4554/stream`, over TCP:

- H.264 High, 1080x1920. 200 frames in 20 s: 10 frames a second.
- `freestar-viewd` about 38 % of one core, `freestar-camerad` about 25 % (a `ps` lifetime average), SoC 46 C.
- The frame received matches the pattern that was made (grey steps and the moving bar).

The first build reached only 6.5 frames a second: the camera service alone gave 6, whatever the exposure. Per frame it spent
65 ms copying out of the uncached capture buffer, 47 ms unpacking 12-bit pixels on one core, 41 ms turning them into bytes one
at a time and 17 ms writing. Copying and unpacking in bands on all cores, sending the samples as one block and building the
camera crate for speed gave 21.6 frames a second from the camera service alone.

Not tested yet: the app playing it.

## The scenery view with the real picture (release 0.3.1-479-g9f8f12a, 2026-12-16)

Full size (1080x1920) did not reach 10 frames a second with real frames: 6, after unpacking on all cores, converting in tiles
and encoding on a thread of its own (colour 80 to 135 ms, x264 70 to 170 ms a picture with the cores shared). So the stream is
**720x1280**, the design's fallback, and the camera service skips the sensor frames nobody asked for.

Measured at 720x1280 with the arm at the horizon indoors: 92 frames in 9.9 s (about 9.3 a second) at a 100 ms exposure,
`freestar-viewd` about 35 % and `freestar-camerad` about 14 % of one core (`ps` lifetime average), SoC 47 C. Auto exposure
settled on 100 ms. The frame was an even, neutral grey: the scope faced a plain surface, so colour and detail are **not yet
checked**.
