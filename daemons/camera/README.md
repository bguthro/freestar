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
| `--gain N` | `ANALOGUE_GAIN`, 0 to 240 |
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
