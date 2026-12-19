# Moon view as a video (design, 2026-12-18)

## What was found

The first cut of Moon mode (2026-12-17, `2026-12-17-moon-mode-design.md`) left one question open: does stock's `solar_sys` view send 4800 raw frames or RTSP video? On the Moon, 2026-12-18, hand-over off:
`get_view_state` showed `mode solar_sys`, `stage RTSP`, an `RTSP` entry `working` on port 4554 with `roi_index` 0, `manual_exp` false (auto exposure) and `exp_ms` set; ffprobe of the stream: H.264 High, 1080 x 1920, 30 fps. No 4800 frames flow.
Our first cut ran the star view's raw 4800 frames at `SOLAR_START`; measured on the Moon that was 2.6 to 3.8 frames a second whatever the exposure (the period was never set), and 10 ms clipped the disc (6 percent of the frame at 65504).

## Decision

The Moon view is the scenery view with different words:

- `viewd` opens `solar_sys` like `scenery`: shared-memory stream, `set_period`, the colour develop and the hardware encoder, the RTSP server, photo and recording.
- `state.rs` reports `mode solar_sys` in the start, the cancel and the state; `stage RTSP`; `target_type`, `planet_correction` false and `scan_planet_tip` true. The first event is `View working solar_sys` (with `exp_ms` and `port` 4700), the second `RTSP working`.
- Exposure: held at `SOLAR_START` (3 ms, lowest gain) and not auto-exposed unless the app sets manual; auto exposure on a bright disc would be driven by the black sky around it. (Stock's own `manual_exp` is false; how stock holds the exposure on a disc is not known, so this is ours.)
- Moon exposure ladder measured (71 percent Moon, 27 degrees, our view, lowest gain, partial disc in frame): 10 ms clips 6 percent of the frame; 5 ms clips 0.9 percent (lit mean 34.5k); 2 ms max 51k (lit mean 13.5k); 1 ms max 15k; 0.5 ms dark. 3 ms start.

## Tests

`view::state`: a solar_sys view is a video view reporting its mode in start, cancel and state; the working state carries the Moon fields. `view::control`: a solar_sys start answers 0, opens the source in that mode and streams video (events `View working solar_sys`, `RTSP working`, state `stage RTSP`, `target_type moon`); the exposure holds on a black frame until the app changes it (watched failing with the guard removed: auto exposure drove it up).

## Not done

Tracking the Moon (the mount does not track in this view; the Moon drifts at about 0.25 degrees a minute near the horizon, so the disc leaves the 0.7 x 1.3 degree field in minutes); planets; photo and recording seen in the app; the exposure hold on a real disc.
