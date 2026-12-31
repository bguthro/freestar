# freestar-alpaca stage 2: camera, focuser, filter wheel, dew heater

**Goal:** N.I.N.A. and clients like it find a camera, focuser, filter wheel and dew heater switch on the Seestar, without fighting the app.

**Spec:** `docs/superpowers/specs/2026-12-31-alpaca-design.md` (stage 2). Executed inline; one fresh-context review at the end.

## Global constraints
- Clean room: the public ASCOM spec only. No new hardware access: `freestar-camerad`, `freestar-opticsd`, and the stock imager for the heater and
  the sensor temperature. No dependency on `freestar-camera` or `freestar-optics` (C build, x264): the socket protocols are a few lines.
- Never log request bodies or the site. TDD; `cargo test` and clippy clean per crate.
- The camera belongs to whoever is using it; the app keeps working.

## Review focus
- The app's view or stack holds the camera: `StartExposure` is refused at once, never queued behind it.
- An Alpaca exposure runs: the app's camera starts answer busy, not time out.
- Abort, disconnect or switch off during an exposure frees the camera at once and puts the wheel back.
- A second client, or a second `StartExposure`, while one runs.
- A daemon down (camerad, opticsd, stock): an Alpaca error within seconds, never a hung request or a stale image.

## Tasks
1. **camerad gives up a capture whose client left.** `daemons/camera/src/service.rs`: `serve_one` sets the device's abort (`peer_gone`) for a
   capture as for a stream. Test `a_capture_whose_client_left_is_given_up`.
2. **More than one device.** `alpaca/src/server.rs`: `Device` gains `fn kind(&self) -> (&str, &str)` (URL type, configured type) and
   `fn image(&self, req: &Request) -> Option<Vec<u8>>`; `Service::new` takes `Vec<Arc<dyn Device>>`; each configured device is listed with its
   own unique ID. `http::Request` gains `imagebytes: bool` (from `Accept`). The common members and per-client `Connected` move to
   `alpaca/src/common.rs` for the four new devices.
3. **Focuser and filter wheel** (`focuser.rs`, `wheel.rs`, `daemon.rs` = one JSON request per Unix connection). Focuser: absolute, 0 to 2600,
   `Move`, `Halt`, `IsMoving`, `Position`. Wheel: names Dark, IR cut, Light pollution; position -1 while moving.
4. **Dew heater** (`switch.rs`): one switch, 0 to 100 in steps of 1, over stock `pi_output_set2 {"heater":{"state","value"}}` and
   `pi_output_get2 "heater"` (off reads as 0).
5. **Camera** (`camera.rs`, `ICameraV3`): 1080 x 1920, 2.9 um, RGGB with BayerOffsetX 1 (GRBG), MaxADU 65520, gain 0 to 400 (stock's scale),
   exposures 30 us to 600 s, subframes, no binning. Image as `ImageBytes` (UInt16) and as JSON. The frame is turned as the FITS files are
   (`out[x][y] = sensor[1079 - x][y]`). `Light` false closes the wheel and puts it back. Busy: a `ping` to camerad unanswered in 1 s means the
   app has the camera. Abort and switch off cut the camera connection. Temperature from stock's `get_sensor_temperature`. Control socket
   `get_setting` also says `"exposing"`.
6. **The front** (`daemons/front`): before a camera-taking method (`iscope_start_view` and the stack's camera users) ask
   `freestar-alpaca`; while it exposes, answer code 268 `operation is in progress`.
7. **Docs, review, unit.** READMEs, STATUS, deferred. On the unit, after the owner's go-ahead: each device over HTTP, one exposure compared
   with a stock frame's Bayer phase, the app's view while exposing and the reverse; then PINS (the owner).
