# freestar-capture on the unit

OBSERVED 2026-12-11 on the scope (Freestar boot, release 0.3.1-242, kernel 4.19.111), indoors and parked, owner at the scope's side of the
conversation. `freestar-stock-world` was stopped for the runs and started again afterwards; nothing was loaded or unloaded and no trace was
taken. The binary ran from `/home/pi/camera-test`, which was removed afterwards.

## What was run

1. `systemctl stop freestar-stock-world`: no `zwoair_*` process left, and nothing held `/dev/video*`, `/dev/v4l-subdev*` or `/dev/media*`.
2. `freestar-capture` on `/dev/video1` and `/dev/video0`, bias (1 ms, gain 0): **both nodes stream** the same sensor and give a valid frame.
   So the node question needs no trace for Freestar's own capture; which node stock uses stays untraced (not needed).
3. A series of five bias frames; darks at 100 ms, 500 ms and 2 s (gain 80, two frames each); one 10 s dark (gain 80).
4. `systemctl start freestar-stock-world`: the imager is back, the five Freestar services are active, `test_connection` is answered on
   127.0.0.1:4700 and on the LAN address. The test directory was removed.

## What the driver gave (bring-up answers)

- `S_FMT` on the multi-planar capture node with SRGGB12 at 1920 by 1080 is accepted as asked: one plane, **`bytesperline` 3072, `sizeimage`
  3,317,760**. 3072 is 1920 x 12 / 8 = 2880 rounded up to 256: the driver is in its **compact memory mode** (two 12-bit pixels in three
  bytes), which `rc.local`'s `echo 1 1 1 0 > .../compact_test` selects (the unit reads `1 1 1 0`). `docs/CAMERA_SPEC.md` describes 16-bit words;
  that is the other mode. The capture decodes both (a stride below 3840 is compact), shifting the 12-bit value left by 4 as stock saves it.
- Buffers: 3 mmap buffers work. The first frame after `STREAMON` is dropped.
- Sub-device controls on `/dev/v4l-subdev2` (`m00_f_imx462 5-001a`): `EXPOSURE` (0x00980911), `VBLANK` (0x009e0901) and `ANALOGUE_GAIN`
  (**0x009e0903**, the image-source class; the camera-class number first tried is refused with `EINVAL`) are accepted. The driver chooses
  master or slave mode from the exposure value itself, so **a 10 s exposure works with the same controls**.
- Timing: a 2 s frame took about 2 s per frame; 10 s took about 11.6 s for two buffers (the first is dropped); five 1 ms frames 4 s.

## Comparison with stock (`/home/pi/.ZWO/DarkLibrary`)

Method: `tools/camera/compare_darks.py`; the stock files were copied to the session scratchpad and are not in the repo.

| check | Freestar | stock | reading |
|---|---|---|---|
| shape, Bayer pattern | 1080 x 1920, `GRBG` | 1080 x 1920, `GRBG` | same |
| bias level (single frame) | median 464, mean 470.3 | 467, 466.9 (a master) | within 3.5 counts of 65,535 |
| bias noise, robust sigma | 23.7 (one frame), 4.74 (five stacked) | 4.45 (master) | the stack matches the master |
| pixel pattern against stock's bias | correlation 0.066 | | flipped or rotated by 180: 0.001; so the clockwise rotation is the right one |
| 10 s dark level, gain 80 | median 416, one frame | 505 (a 2019 master) | **not matched** |

The 10 s dark does not agree in level (89 counts lower), and its noise is that of a single frame with dark current. The stock file is a
master from 2019, its sensor temperature and the offset applied when it was made are unknown, so this is not a fault found; it needs
stock darks taken on this unit, or a stack of ours, before it says anything.

## Installed

Release `0.3.1-253-g753692a` (deployed 2026-12-11, self-confirmed) carries `/usr/lib/freestar/freestar-capture`. With the stock world stopped, the installed
binary took two bias frames (mean 470.3 and 470.4, the same as the test build); the stock world was started again and `test_connection`
is answered on 4700 with all six Freestar and stock units active. The solver was not changed in this release and was not re-run.

## Stage 4b: the camera service and the black level (2026-12-12, release 0.3.1-270-g386471f)

`freestar-camerad` (a command, like `freestar-capture`) ran on the unit with the stock world stopped and the wheel closed. Two clients in turn on
the real sensor were answered (each a 10 ms frame at gain 0: median 464, robust sigma 23.7; 3.3 s for both). The camera is opened for each
request and released after it. The stock world was started again afterwards.

**Black level against gain.** Sweeping `ANALOGUE_GAIN` with the wheel closed (10 ms, median of a frame): the median is 464 up to gain 30 and then
falls: 448 at 40, 416 at 60, 352 at 80, 208 at 100, then 16 (the floor) from 120. The fall is the same for any `cam_s_off` setting (the driver's
black level, 16 counts a unit, default 30), so raising `cam_s_off` by the fall holds the pedestal. Measured fall in black-level units, with
`cam_s_off` at 200: 35: 1, 50: 2, 60: 3, 70: 5, 80: 7, 90: 11, 100: 16, 110: 23, 120: 33, 130: 47, 140: 67, 150: 95. Above 150 the correction fails
(at 160 the median stays near 1000 whatever the setting; from 170 it is at the floor): the sensor is in another regime and the camera service
reports `black_ok: false` there.

`sensor::black_offset_for_gain` holds that table; the camera writes it to `cam_s_off` before each capture and puts 30 back when it is released.
With it, the median reads 464 at gains 0, 30, 60, 80, 100, 120, 140 and 150 (448 at one of two frames at 80). Noise rises with gain as expected
(robust sigma 71 at 60, 237 at 100, 451 at 120, 664 at 140). `cam_s_off` is write-only, so the restore to 30 was not read back; the next
capture at gain 0 and the stock world's start were normal.

**Not found:** the stock gain table. Only stock 80 is mapped (to our gain 2); other stock values are refused as `unmapped_gain`.

## Not done

Exposures past 10 s; gain above 80; a stack of many darks against a stock master; a lit (star) frame, to check the Bayer order by eye;
`FREESTAR_CAPTURE_DEBUG` was added to print the driver's format answer and the failing ioctl or control; a signal during a capture.
