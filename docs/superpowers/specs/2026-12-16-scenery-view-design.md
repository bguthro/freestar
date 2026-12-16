# Scenery view under the camera hand-over: design

2026-12-16. Status: for the owner's review.

## Why

With the hand-over on, the app's Scenery mode answers 207. The owner wants every screen to work under Freestar, with stock not used as a fallback. Scenery is the first video mode, with its video recording; the planet view builds on the stream made here.

## Goals

- `iscope_start_view {"mode":"scenery"}` gives the app a live colour picture, and `iscope_stop_view` ends it.
- Auto exposure good enough from a dim room to daylight.
- The zoom setting (`rtsp_roi_index` 0 and 1) works.
- `start_auto_focuse` focuses on what the picture shows (added 2026-12-16: missed at first).
- `save_image` saves a photo the app can open.
- `start_record_avi {"raw": false}` and `stop_record_avi` save an MP4 the app can play.

## Not in this piece

Time-lapse, raw AVI (`raw: true`, answered with an error), planet and Moon modes, matching stock's picture quality, audio.

## What stock does (seen on the unit, 2026-12-16)

| | |
|---|---|
| Stream | `rtsp://<unit>:4554/stream`, H.264 High, 10 fps |
| Size | 1080x1920 at `rtsp_roi_index` 0, 536x960 at 1 (2x), 264x480 at 2 (4x): centre crops (measured 2026-12-16); 3 is refused |
| Exposure | automatic; settings `ae_bri_percent` 50, `manual_exp` false, range 30 us to 1 s. The view reported `exp_ms` 2115 indoors; its unit is not confirmed |
| Events on start | `ScopeTrack off`, `View working` (mode `scenery`), wheel to 1, then `RTSP working` (`port` 4554, `roi_index`) |
| New zoom | `RTSP cancel`, `View working`, wheel, `Setting`, `RTSP working` |
| Photo | `SaveImage working`, then `complete` with `MyWorks/Scenery_photo/<YYYY-MM-DD-HHMMSS>-Scenery.jpg`, at the stream's size, with a `_thn.jpg` beside it |
| Recording | `DiskSpace`, `AviRecord working` (`note` "mp4 record", `saved_frames` 0); on stop `AviRecord cancel` with `saved_frames`, `file_saved`, `duration_sec`, `name`. The file is `MyWorks/Scenery_video/<stamp>-Scenery.mp4` (the stream's H.264 and size, 10 fps) with a `_thn.jpg`. The app then sends `clear_app_state {"name": "AviRecord"}` |
| State query | `View` with `mode`, `exp_ms`, `manual_exp`, `timelapse`, `RTSP {state, lapse_ms, roi_index, port}`, `stage: "RTSP"` |

Not yet known: whether zoom 1 crops the centre or shrinks the whole frame; whether the app pulls RTP over TCP or UDP; whether it accepts another size.

## Approaches

**Encoder** (decided by the owner): x264 from Debian. Rockchip's hardware encoder library is under a licence dispute. See `docs/validation/video-encoder-on-unit.md`.

**Stream server:**

| Approach | Trade-off |
|---|---|
| **A. Our own small RTSP server in the view daemon, libx264 linked (recommended)** | Little code (OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN; RTP for H.264, RFC 6184). One new library in the image. We own the client quirks |
| B. GStreamer with its RTSP server | Handles transports for us, but adds many packages and a large binding to cross-build |
| C. ffmpeg feeding a separate server such as MediaMTX | Least code, two more processes and the biggest image |

A fits how the view daemon already serves the image socket, with one process owning the frames.

## Design

```
camerad --raw frames--> viewd --colour, scale--> x264 --> RTSP :4555  <-- redirect from outside :4554
                          |--> auto exposure --> camerad
                          '--> photo: JPEG into MyWorks/Scenery_photo
```

- **viewd** gains a `scenery` mode beside `star`. Switching modes stops one and starts the other; a second start of the running mode succeeds.
- **Picture:** Bayer straight to 4:2:0 in one pass, with white balance and a display curve, turned to portrait. Black level from the camera service as now.
- **Rate and size:** 10 fps, taking the newest frame and dropping the rest. 1080x1920 if the unit sustains it with encode, colour and exposure together; otherwise 720x1280. Decided by measurement before the app sees it. Zoom 1 is 536x960. Measured 2026-12-16: full size gives 6 a second, so it is 720x1280.
- **Auto exposure:** hold the mean brightness at a target, moving exposure first and gain only after exposure reaches 100 ms. Small steps each few frames so it does not pump.
- **Autofocus:** stock sweeps the focuser for about 17 s (`AutoFocus working` with its graph points, then `complete`). The stacking daemon's focus measures stars and cannot have the camera meanwhile, so the front sends the request to viewd during scenery. viewd judges contrast in the middle of the picture, sweeps 1300 to 2600 (coarse, then fine), moves through stock's `move_focuser`, and goes back where it was if nothing stands out or on `stop_auto_focuse`.
- **Camera service:** a stream takes a new exposure and gain while running, as a line from its client read between frames. Restarting the stream on each change would stutter and exercises the camera driver for nothing.
- **Recording:** the access units already encoded for the stream are written into an MP4 (the `mp4` crate), starting at a key frame. A zoom change or a view stop ends the recording and keeps the file. A full disk ends it the same way.
- **RTSP:** viewd listens on 4555; a redirect like the one for TCP 4800 (`view-redirect.sh`) sends outside 4554 there. Stock keeps its own 4554 on loopback. TCP interleaved only: the app opens no UDP socket (seen 2026-12-16). At most two clients. Nothing but the one path is served, and request lines and headers are bounded.
- **Front:** routes the scenery start to viewd, moves the wheel to 1 through stock first, tells viewd of a `set_setting` that carries `rtsp_roi_index` (stock still stores it), routes `save_image`, and reports our `View` in the state queries.

## Failure

Camera fails: `View fail` and `RTSP fail`, as the star view does. Encoder cannot start: the scenery start answers 207 and the camera is released. A slow client drops frames to the next key frame and never slows capture. No room for a photo: `SaveImage fail`.

## Testing

Unit tests first for the colour conversion (known Bayer patterns), the exposure loop (a simulated scene), the RTP packing and the RTSP exchange, and the events in the order above. On the unit: `ffprobe` through the outside port for size, rate and codec; CPU and temperature over ten minutes; a photo opened; then the owner's app, which is the only proof that it accepts our stream. Indoors first; a daylight check of the exposure needs the owner, and the scope is never pointed near the Sun.

## Order

1. Measure: zoom crop or shrink, the app's transport, and conversion plus encode speed on the unit.
2. RTSP server with a test pattern, and the app shows it. This settles the biggest unknown before any picture work.
3. Real frames with colour and a fixed exposure.
4. Auto exposure.
5. Zoom and photo.
6. Recording.

## Risks

- The app may want exactly stock's profile or size. Step 2 finds out early.
- Full size at 10 fps may not fit beside the colour work; the picture is then softer than stock's.
- H.264 is patented apart from any copyright licence.
- Images handed to others must offer the source of the GPL packages in them; the repo has no written offer yet.

## Manual exposure, gain and brightness (added 2026-12-16, asked for by the owner)

Recorded from stock: `set_setting` with `ae_bri_percent` 0 to 100 (stock sends a `Setting` event), `manual_exp` (turning it
on answers `{isp_exp_ms, isp_gain}`), `isp_exp_ms` 0.03 to 1000 and `isp_gain` 0 to 400. The front hands each, on its own,
to viewd. Brightness moves the automatic exposure target, a stop either way of the middle (our choice; stock's curve is not
known). Gain maps to the sensor as 28 + (gain - 80) / 3, the relation measured on the sky. A new view starts automatic at 50,
which is what stock reports. Not done: `get_device_state` still shows stock's stored values, not the view's.
