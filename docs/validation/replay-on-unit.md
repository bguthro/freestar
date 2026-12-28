# The live stack on saved sky frames (2026-12-27, indoors, build 1004)

`tools/unit/replay_camera.py` stands in for `freestar-camerad`: it serves saved sub-frames, turned back to the sensor's orientation, to a
second `freestar-stackd` with its own camera socket, control socket and album. The real services are not touched.

    python3 replay_camera.py /tmp/replaytest/cam.sock --period 12 FRAME.fit ...
    sudo /usr/lib/freestar/freestar-stackd --camera /tmp/replaytest/cam.sock --control /tmp/replaytest/stack.sock --album /boot/Image/replaytest

Root, as the service runs: as `pi` astrometry.net cannot run and every frame with no tile is dropped. `iscope_start_stack` takes `ra_dec`
in degrees. Frames: 12 of M 42 (10 s, IR-cut, 2026-12-19), no dark, hinted with M 42's catalog position.

| Run | Seen |
|---|---|
| default tiles (none covers this field) | 9 of 9 frames stacked, solved by astrometry.net; the stack, its `.jpg`, thumbnail and 9 sub-frames written; the stack header carries `CTYPE`, `CRVAL`, `CRPIX` and `CD` cards |
| `--tiles` an empty folder (a unit with no solver tiles) | 9 of 9 stacked (D88) |
| identity registration, without and with the hot-pixel map | at the 106 mapped pixels the excess over the neighbors in the stack: median 34 without, 14 with; 90th percentile 183 and 35. None above 1000 either way, against a map made from warmer darks |
| six frames, then three smeared into 12-pixel trails | 6 stacked, the 3 trailed ones dropped `poor_quality` |

What this does not show: a live sensor and mount (timing, drift, dithering), and real trailing (wind, a tracking slip), which may not look
like the smear.
