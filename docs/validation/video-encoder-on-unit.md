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

## Autofocus in the scenery view (releases 481 and 483, 2026-12-16)

The app sends `start_auto_focuse` with no parameters. Stock answers 0, then `AutoFocus` `working` and `start`, `FocuserMove`
events, repeated `working` with the graph points, and `complete` after about 17 s. It moves upward by going 80 to 120 steps
past and coming back, so every position is reached from above.

Under the hand-over viewd now does this, moving the focuser through stock's `move_focuser` (which replies before the motor
has arrived). Release 481 took a completely blurred view to a sharp one, but ended at 1880 to 1900 where a slow manual sweep
peaked at 1920: it scored pictures made before the focuser arrived. Release 483 waits by the clock after each move
(0.8 s plus 1.5 ms a step). Two runs both ended at 1920, the slow sweep's peak being 1900 to 1920. A sweep takes about 29 s.

Through a test client over the app's signed session, indoors looking out. Not yet tried from the app.

## Colour beside stock, and autofocus that homes in (release 485, 2026-12-16)

Beside stock on the same view, release 483 had a grey veil: darkest tones at 90 of 255 (stock 37) and a sixth of stock's
colour saturation. The black pedestal was right (a 30 us exposure reads 480); the veil is light in the raw frame, which
stock takes off. 485 subtracts each colour's haze level, raises saturation by 1.4 and aims exposure at a mean of 75.

| Same view | Darkest, middle, brightest luma (1, 50, 99 %) | Saturation |
|---|---|---|
| stock | 37, 76, 126 | 0.117 |
| 485 | 36, 82, 119 | 0.096 |

Stock still has a little more contrast and brighter greens.

Autofocus now steps from where the focuser is: from 1920, 11 s and 8 points; from 1700, 17 s and 15; from 2150, 14 s and
10; from 1400, where the climb finds no slope and it searches the whole travel, 31 s and 25. All ended at 1920 to 1940.

## Zoom, photo and recording (release 490, 2026-12-16)

Stock's zoom is three center crops: `rtsp_roi_index` 0 (1080x1920), 1 (536x960) and 2 (264x480); 3 is refused. Stock
refuses the setting unless its own view runs, so the front hands a lone `rtsp_roi_index` to viewd. The first build (489)
refused zoom, photo and record with 207: the methods were not in the front's route file.

On 490, over the app's signed session from a test client: the stream changed to 536x960, 264x480 and back; `save_image`
wrote a 1080x1920 JPEG and a 296x532 thumbnail in 0.7 s; a 10 s recording gave an MP4 of 81 pictures, 9.39 s, 720x1280,
which decodes without error. viewd about 54 % and camerad 25 % of one core (lifetime average), 42 C. Not yet tried from
the app.

**Open:** in that session the leftmost 65 pixels of 1080 (the last 66 sensor rows) stood off from the rest, in the stream
and the photo. A fresh view did not show it. Raw frames at 20 ms, single and streamed, had no step, and a flat frame
develops flat at every size, so the cause is not known. Later the whole picture turned purple in one long-running view; deferred (`docs/research/deferred.md`).

## Manual exposure, gain and brightness (releases 494 and 495, 2026-12-16)

Through the front from a test client: brightness 0, 100 and 50 gave mean picture levels of about 39, 146 and 71; manual
exposure 1 ms was nearly black and 1 s nearly white; gain 0 to 400 ran from black to visible. At 1 s the stream is one
picture a second; on 495 a player that does not probe gets its first in about 3 s. Very dim manual pictures had a purple
tint (red equal to blue, green low). Not yet tried from the app.

## DESCRIBE after a zoom in a very dark scene (2026-12-17, release 0.3.1-554)

A `DESCRIBE` waited 2 s for the encoder's first key unit and answered 503 after that. Timed on the unit with the wheel closed (a black
scene), a scenery view and a client that asks every 0.3 s, as the app does:

| Exposure | `DESCRIBE` answered 200 after |
|---|---|
| automatic (the black scene) | 0.04 s at the start; 0.02 to 0.19 s after each zoom change |
| manual 1000 ms (the longest) | 0.03 s at the start; 0.02 and 0.07 s after two zoom changes (the old stream's parameters, answered before it restarted); **1.88 s** after the third |

So after a restart the first key unit comes a whole exposure later, and at the longest exposure that is within 0.12 s of the old limit; a
slightly slower restart would have been a 503, which makes a player give up. The wait is now 6 s (three of the longest frames), with
a host test where the first unit arrives 2.5 s late. Not repeated on the unit after the change (the fix needs a release); the wheel was
reopened and the arm was left parked.

## A photo no longer stops the stream, release 0.3.1-558 (2026-12-17)

A photo (develop at the sensor size, JPEG, write, thumbnail) ran in the stream loop: its `SaveImage` took 730 ms on release 554 and the
picture stood still that long. It now runs on a thread of its own. On the unit, scenery view at a 50 ms manual exposure, RTSP over TCP,
three photos: about 22 pictures in each 2.5 s window around the photo, longest gap between pictures 0.16 to 0.17 s against a typical
0.10 to 0.11 s. The DESCRIBE wait of 6 s was also seen: 1.89 s after a zoom change at a 1000 ms exposure, answered 200. The test
photos (3 and their thumbnails) were removed by name; the arm is parked and the wheel open.
