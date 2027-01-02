# freestar-capture

Raw frames from the Seestar S50's IMX462 through the open `imx462` and `rkcif` drivers: no vendor ISP, no RKAIQ, no ZWO code.
Stage 3 of the imager takeover (`docs/superpowers/specs/2026-12-11-camera-design.md`).

**Run it only with the stock world stopped.** One process can stream the sensor, and the stock supervisor restarts the imager within two
seconds, so stop `freestar-stock-world` first and start it again afterwards. It is a command, not a service: nothing starts it.

    freestar-capture --out DIR --exposure-us N --gain N [--count N] [--type bias|dark|light] [--node PATH] [--subdev PATH]

| option | meaning |
|---|---|
| `--out DIR` | where the FITS files go (created if missing; a path with `..` is refused; an existing file is never overwritten) |
| `--exposure-us N` | exposure in microseconds, 1 to 600,000,000; converted to sensor lines at 29.63 µs per line |
| `--gain N` | 0 to 240, in the sensor's 0.3 dB steps; from 28 the sensor runs in high conversion gain (`sensor::conversion_for`), as stock does |
| `--count N` | frames to keep, 1 to 64 (default 1); the first frame the sensor delivers is dropped |
| `--type` | `bias`, `dark` (default) or `light`; goes in `IMAGETYP` and the file name |
| `--node`, `--subdev` | the raw capture node (default `/dev/video1`) and the sensor sub-device (default `/dev/v4l-subdev2`) |

Frames are written as `<type>_<exposure>us_g<gain>_<n>.fit`: 16-bit, 1080 wide by 1920 tall (the sensor frame rotated 90 degrees
clockwise, so its RGGB becomes stock's `BAYERPAT` GRBG), `BZERO` 32768, 12-bit data shifted left by 4 as stock saves it. The driver delivers either 16-bit words or its compact packed mode (two pixels in three bytes, the unit's setting); both are decoded. The header has
the geometry, pixel size, focal length, exposure, gain and image type, and never a position, time or site card.

Output is one JSON line per frame on stdout:

- Written: `{"ok":true,"file","exposure_us","gain","mean","t_capture_ms"}` (`t_capture_ms` covers the whole run).
- Failed: `{"ok":false,"reason"}` and exit 1.

| `reason` | Meaning |
|---|---|
| `bad_exposure`, `bad_gain`, `bad_count` | an argument is missing, not a number or out of range; nothing was opened or created |
| `no_node` | the capture node or the sub-device cannot be opened |
| `bad_format` | the driver did not give SRGGB12 at 1920 by 1080, or a frame was the wrong size |
| `capture_failed` | a V4L2 call failed, the wait for a frame timed out, or SIGINT/SIGTERM arrived; the stream is stopped either way |
| `write_failed` | the output path or file could not be written |
| `exists` | the file is already there |

`tools/camera/compare_darks.py` compares one of its frames with a stock frame (mean, black level, noise, hot pixels).

`FREESTAR_CAPTURE_DEBUG=1` prints the driver's format answer and the failing ioctl or control to stderr.

Build and test: `cargo test` in this directory; the V4L2 layer is Linux-only, and its armv7 struct sizes and ioctl numbers are checked by
a unit test that runs on the unit's architecture (under qemu in the build image). The real camera is exercised only on the unit
(`docs/validation/camera-on-unit.md`).


## freestar-camerad and freestar-viewd (stage 4b, 4c)

`freestar-camerad [--socket PATH] [--node PATH] [--subdev PATH]` serves requests on a Unix socket (default `/run/freestar/camera.sock`, mode 0660),
one client at a time: `{"cmd":"ping"}`, `{"cmd":"capture","exposure_us","gain"|"stock_gain","count"}` (a capture whose client hangs up is given up; with `"ack":true` a `{"begun":true}` line comes first, when the request is taken up; 1 to 8 frames; `stock_gain` is stock's 0 to 400, as `gain / 3` below 80 and `28 + (gain - 80) / 3` from 80; a reply line, then the
frames as 16-bit little-endian words) and `{"cmd":"stream","exposure_us","gain"}` (a start whose control write the sensor refuses, as it does for a moment after another stream has stopped, writes the controls again, up to five times 200 ms apart, before it answers `capture_failed`; `capture` and the restart below do the same; a `set` line that takes the exposure to about 3 s or more restarts the sensor's stream around the change, or no frame comes; a header line with `frame_bytes`, then frames back to back
until the client leaves). From gain 28 it uses the sensor's high conversion gain (same signal, about half the read noise). Before each capture or stream it sets the sensor's black level for the gain (`sensor::black_offset_for_gain`, measured
to gain 150) and puts it back at the end. Run it with the stock world stopped, or with the camera hand-over on (stock then runs without the camera).

`freestar-viewd [--listen ADDR:PORT] [--camera SOCKET] [--control SOCKET]` is the live view: stock's 4800 frame protocol on the TCP address (default
`127.0.0.1:4810`; with the hand-over on, outside port 4800 is redirected to it and loopback 4800 stays stock's; a request with no `id`, or one that is no whole number, gets stock's error text; `get_stacked_img` answers with the stack as a zip marked as the app reads it, six bytes a pixel in a zip (image type 5, data type 3), and `get_current_img` with the frame last sent to the stream (none once the view has stopped or failed); with nothing to send `get_stacked_img` is an ok text, as stock was recorded, and `get_current_img` an error text) and `iscope_start_view`, `iscope_stop_view` (a `stage` string stops that stage alone, as the spec says, and the view runs none, so it is answered and the view goes on; with no stage, or one that is no string, the whole view stops); a stop of a running view carries stock's `Setting` event (the stack look, read from stock's settings) between its two `View` cancels and `get_view_state` on a Unix control socket
(default `/run/freestar/view.sock`: one JSON line `{"id","method","params"}` in, one reply line out, with the events the call caused under A view running when the service went (a crash or a restart) is started again once, from its mode noted in `/run/freestar/view.resume`; `iscope_stop_view` takes the note away (D49; seen on the unit with a client on the view socket, not yet with the app).
`events`; every event comes from a constructor in `daemons/events`, checked against the spec's schemas). It streams 0.5 s star-view frames (stock gain 80, our sensor gain 28), turned to stock's 1080 x 1920 orientation. The framing is in
`docs/validation/image-socket-4800.md`. Both daemons ship as systemd units (`freestar-camerad.service`, `freestar-viewd.service`).

### How frames move: sockets and shared memory

The star view and captures send frames through the socket, as above: they make few frames, and the cost does not matter. The scenery view
(and the Moon view, which is the same stream) makes 23 or more pictures a second, and a 4 MB frame through a socket is copied twice and
faults in a fresh buffer each side, which filled all four cores. So a `stream` request may carry `"shm": true`: camerad then unpacks each frame
straight from the driver's buffer into one of 4 places in a tmpfs file (`/dev/shm`, `FREESTAR_SHM_DIR`), and sends only `{"slot":N}` on the
socket. The client maps the file read-only, reads the frame in place, and gives the place back with `{"cmd":"release","slot":N}`; a slow client
is skipped to the newest frame, never given a backlog. Without the flag, or when the file cannot be made, the socket carries the frames as before.
Code: `src/shm.rs`, `client::Stream::open_shared` and `client::Latest`; design `docs/superpowers/specs/2026-12-18-camera-shm-handoff-design.md`.

### The scenery picture: NEON color and the hardware encoder

The scenery view turns the Bayer frame into color with the C loops in `color_neon.c` (`src/view/color.rs` calls them): NEON, eight pixels
at a time, where the target has it (the unit, and Apple silicon for the tests), plain C elsewhere. A plain Rust version of the stage is kept in the
tests (`reference_develop_window`) and the loops are checked against it. The picture is then
encoded to H.264 by the SoC's hardware encoder (Rockchip MPP, `mpp_shim.c`, behind the `mpp` feature; 1080 x 1920 High profile), or by x264
(`x264_shim.c`, 720 x 1280) when the encoder cannot start. Design and measurements: `docs/validation/hardware-encoder-on-unit.md`.
