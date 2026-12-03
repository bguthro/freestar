# `imx462`: ZWO changes against the public driver

> Clean-room specification. Written from analysis of ZWO's shipped binary
> module(s) listed under "Sources", observation of a unit, and public
> documentation. Contains no ZWO code. Implementations must be written from
> this document, public datasheets and public GPL source only.

Status: draft. Labels: **READ**, **OBSERVED** (date), **INFERRED**, **DOC**,
**unresolved** (see [README](README.md)).

This is a **delta** spec. The baseline is the public GPL driver
`drivers/media/i2c/imx462.c` in the Firefly RV1126 v2.2.5e kernel (driver
version 00.01.00), which our kernel builds with `CONFIG_VIDEO_IMX462=m`.
Anything not listed here behaves as in that source. Register names in
*italics* are the public names used by that source or by mainline `imx290.c`
for this sensor family. Their meaning is **INFERRED** from those sources; Sony
does not publish an IMX462 datasheet.

## Sources

| build | sha256 | version |
|---|---|---|
| ZWO, S50 packages v2.6.1–v3.5.0 (unchanged), the same as the unit's stock module | `df5ddeb3e415…` | logs "driver version: 00.01.09" (READ) |
| public reference, built from v2.2.5e with `DEBUG_INFO` | (local build) | 00.01.00 |

Both builds have the same `.modinfo` (GPL v2, "Sony imx462 sensor driver", OF
alias `sony,imx462`) and DT compatible (READ). The ZWO build has 15 functions
of its own and 15 changed in size; the comparison below is by function,
register table and behaviour (READ: DWARF, symbols, data tables, Ghidra
output).

## Summary of changes

| area | public 00.01.00 | ZWO 00.01.09 |
|---|---|---|
| bus | LVDS or MIPI, from the DT endpoint | **LVDS only** (`V4L2_MBUS_CCP2`, flags `0x118`); the MIPI tables are removed |
| modes | LVDS 10-bit 1948×1110 at 60 fps; LVDS 10-bit HDR×2; plus two MIPI modes | **12-bit linear** 1920×1080 at 30 fps; 10-bit HDR×2 1920×1080 at 30 fps |
| crop | fixed crop bounds | **runtime window crop** through `set_selection` |
| link frequency menu | 111.37 MHz, 222.75 MHz | 222.75 MHz only |
| sensor clock | requests `xvclk` and sets it to 37.125 MHz | doesn't request a clock (the module has its own oscillator, INFERRED) |
| power | regulators, reset, pwdn | adds `power-gpios` (on first) and `master-gpios` |
| identity | checks chip id `0xb2` once | accepts `0xb2` or `0xf4`, with retries; also checks a **module HWID** on two GPIOs |
| long exposure | exposure ≤ frame length | **slave mode** with host-generated sync for exposures of about 3 s or more |
| quick stream | `RKMODULE_SET_QUICK_STREAM` supported | rejected (`-EINVAL`, "not quick stream.") |
| sensor offset | — | new ioctl reporting the active-area offset (left 0, top 13) |
| sysfs | `cam_s_cg` | `cam_s_cg`, plus `cam_s_pwr` and `cam_s_off` |
| black level | table default | default 30 (`0x1e`), adjustable, and restored after a test pattern |

## Device-tree binding

The properties are those of the public driver, with these changes (READ, and
the S50 DT OBSERVED in [observations](observations-2026-12.md#imx4621a-on-i2cff540000-400-khz)):

| property | public | ZWO |
|---|---|---|
| `clocks` / `clock-names = "xvclk"` | required | **not used** (the DT still lists it) |
| `power-gpios` | — | **required**. Requested output-high at probe; probe fails without it ("Failed to get power-gpios") |
| `id0-gpios`, `id1-gpios` | — | **required**. Read once at probe (retrying up to 99 times, 3 ms apart, if busy) and released |
| `master-gpios` | — | optional. Driven 0 in master mode and 1 in slave mode |
| `xvs-gpios` | — | optional. The XVS output used in slave mode; idles high |
| `pwms` | — | **required**. The first PWM is the XHS source in slave mode |
| `reset-gpios`, `pwdn-gpios`, supplies, `rockchip,camera-module-*` | as public | the same; `pwdn` and `reset` are optional, with a warning |

**Module HWID:** HWID = 2 × `id0` + `id1`. Probe continues only when HWID is
**3** (both lines high); otherwise it logs "Module HWID error!" and fails
(READ). Which other HWID values exist on other camera modules is
**unresolved**.

## Modes (data)

`struct imx462_mode` gains a `pix_fmt` (fourcc) and a writable
`crop_reg_list` (READ, DWARF).

| # | bus format | fourcc | size | max fps | HTS | VTS | default exposure | HDR |
|---|---|---|---|---|---|---|---|---|
| 0 | `MEDIA_BUS_FMT_SRGGB12_1X12` | `RG12` | 1920×1080 | 30 | 4400 | 1125 | 2 | none |
| 1 | `MEDIA_BUS_FMT_SRGGB10_1X10` | `RG10` | 1920×1080 | 30 | 2200 | 2250 | 1139 | HDR×2 (`hdr_mode` 5), LVDS config 2 |

Mode 0 is the default.

### Register tables (data, `{register, value}`)

**Linear mode** (78 entries), against the public 60 fps LVDS table (72 entries):

| register | public | ZWO | meaning (INFERRED) |
|---|---|---|---|
| `0x3002` | 0x00 | 0x01 | *XMSTA*: master operation held off until stream start |
| `0x3005` | 0x00 | 0x01 | *ADBIT*: 12-bit A/D |
| `0x300a` | 0x3c | 0x1e | *BLKLEVEL* low byte: black level 30 |
| `0x301c`/`0x301d` | 0x98/0x08 | 0x30/0x11 | *HMAX* 2200 → 4400 (30 fps) |
| `0x3046` | 0xe0 | 0xe1 | *ODBIT*: 12-bit output |
| `0x309c` | 0x21 | 0x22 | unknown |
| `0x3129` | 0x1d | 0x00 | *ADBIT1*: 12-bit value |
| `0x317c` | 0x12 | 0x00 | *ADBIT2*: 12-bit value |
| `0x31ec` | 0x37 | 0x0e | *ADBIT3*: 12-bit value |
| `0x3007` | — | 0x40 | *WINMODE*: window cropping |
| `0x3018`/`0x3019` | — | 0x65/0x04 | *VMAX* 1125 |
| `0x305d`, `0x305f` | — | 0x00, 0x01 | *INCKSEL2/4* |
| `0x3444`/`0x3445` | — | 0x20/0x25 | *EXTCK_FREQ* (37.125 MHz) |
| `0x300e`, `0x3013` | — | 0x00, 0x00 | reserved |
| `0x3001`, `0x3009` | 0x00, 0x01 | — | *REGHOLD*, *FRSEL* removed (the frame rate comes from HMAX/VMAX; 0x3009 is managed at stream start) |

**HDR×2 mode** (81 entries), against the public table: `0x3002` 0x00 → 0x01,
`0x309c` 0x21 → 0x22, `0x300e` = 0x00 added, `0x3001` and `0x3009` removed.

**Window crop table** (ZWO only, rewritten at runtime, terminated by `0xffff`):

- `0x3018`/`0x3019`/`0x301a` = *VMAX* = crop height + 45;
- `0x3040`/`0x3041` = *WINPH* (left), `0x3042`/`0x3043` = *WINWH* (width);
- `0x303c`/`0x303d` = *WINPV* (top), `0x303e`/`0x303f` = *WINWV* (height).

The default is 0, 0, 1920, 1080, so VMAX = 1125.

## Window crop (`set_selection`)

ZWO adds `set_selection` and extends `get_selection` (READ):

- **`V4L2_SEL_TGT_CROP`** set: left ≤ 1920, top ≤ 1080, width ≤ 1920,
  height ≤ 1080; left + width ≤ 1944; top + height ≤ 1096. Otherwise
  `-EINVAL`, with messages "invalid parameter…" / "Failed to set crop". A valid
  rectangle rewrites the crop table and sets the current mode's width, height
  and VTS (height + 45).
- **`V4L2_SEL_TGT_CROP`** get: returns the stored rectangle.
- **`V4L2_SEL_TGT_CROP_BOUNDS`**: returns 0, 0 and the mode size. Public
  returns a centred 1920×1080 at top 21 (linear) or 13 (HDR).
- **Subdev open** sets the crop to 0, 0, 1920×1080 if none is set, applies it,
  and resets HFLIP, VFLIP and the test pattern to 0 and VBLANK to 2 (READ).
- The crop takes effect at the next stream start. The crop table is written
  after the mode table.

## Streaming

Evidence for this section: READ, `__imx462_start_stream`, `__imx462_stop_stream`, `imx462_hrtimer`, `run_work`, `imx462_probe` (PWM setup).

**Start**, in both modes:
1. Write the mode table, then the crop table.
2. Set *0x3009* bit 4 (HCG) from the current conversion-gain choice (read,
   modify, write).
3. Apply controls and the initial HDR exposure.

**Master mode** (`workmode` 0, the default):
1. Write `0x304b` = `0x0a` (*XVS/XHS output select*: the sensor drives sync).
2. Leave standby (`0x3000` = 0), wait 30 ms.
3. Start the master (`0x3002` = 0).

**Slave mode** (`workmode` 1):
1. Hold the master (`0x3002` = 1) and write `0x304b` = 0.
2. Leave standby and wait 30 ms.
3. Start a periodic hrtimer every `vsync_ms`.
4. Enable the PWM. This is **XHS**: period = 1 line time, inverted, about
   100 ns pulse.
5. Pulse `xvs-gpios` low for one line time (`f1h_ns`).

Each timer tick then queues a job that pulses XVS low for one line time
(READ).

**Stop**: wait 30 ms after standby. In master mode, `0x3002` = 1. In slave
mode, disable the PWM, cancel the timer and work, and leave XVS high (READ).

The line time is `f1h_ns` = 33,333,333 / VTS default, which is 29,629 ns for
mode 0. At probe, the PWM is set to period = max(`f1h_ns`, the DT period),
duty 100 ns, and briefly toggled to check it. The unit shows 29,625 ns and
83 ns, the controller's rounding (READ; OBSERVED 2026-12-02).

## Controls

| control | public | ZWO |
|---|---|---|
| `V4L2_CID_EXPOSURE` (lines) | range 2 … VTS default − 4; SHS1 = VTS − exposure − 1 | range 2 … **66,666,666**. Behaviour below |
| `V4L2_CID_ANALOGUE_GAIN` | `0x3014` | the same |
| `V4L2_CID_VBLANK` | VTS = height + vblank (halved in HDR) | the same; range 0 … 0x3FFFF − height |
| `V4L2_CID_TEST_PATTERN` | menu n: `0x308c` = ((n − 1) << 4) \| 1, black level 0; off clears bit 0 | 15 menu entries; `0x308c` = (n << 4) \| 1 (READ, `imx462_set_ctrl`; whether this off-by-one against public is real or a mis-read is **unresolved**), black level 0; off clears bit 0 and **restores the `cam_s_off` black level** |
| `V4L2_CID_HFLIP` / `VFLIP` | `0x3007` bits 0/1 | the same |
| `V4L2_CID_LINK_FREQ`, `PIXEL_RATE`, `HBLANK` | read-only | the same values for mode 0; the pixel rate is 148.5 MHz |

**Exposure** (READ). Let *L3* = 3,000,000,000 / `f1h_ns`, the number of lines
in 3 s (about 101,250 for mode 0).

- **exposure < *L3*:** master mode (`master-gpios` 0).
  - VMAX = max(current VTS, exposure + 2);
  - SHS1 = VMAX − exposure − 1;
  - writes *SHS1* (`0x3020`–`0x3022`) and *VMAX* (`0x3018`–`0x301a`).
- **exposure ≥ *L3*:** slave mode (`master-gpios` 1).
  - SHS1 = 2; VMAX is the mode default;
  - `vsync_ms` = exposure × line time, in ms. The host's XVS pulses define the
    frame, so the exposure is about the frame period.
- If streaming, a change of mode (master ↔ slave), or of the slave period,
  **stops and restarts** the stream around the register writes.

So long exposures (3 s to about 33 minutes) are timed by the SoC's hrtimer,
not by the sensor's frame counter. A replacement must keep this, or it loses
the long-exposure capability. `zwoair_imager` reports "Camera set long
exposure ctrl failed." when it fails (READ).

### Observed on the unit (2026-12-02)

Firmware 7.75. The app's continuous (preview) exposure was set to 5000 ms and
a star-mode view was started with no target (the arm stayed closed, nothing
moved), run for about 40 s, stopped, and the setting restored to 500 ms.
Meanwhile `master-gpios` (79), `xvs-gpios` (71), the `ff440010` PWM state
(`/sys/kernel/debug/pwm`) and `imx462_hrtimer` in `/proc/timer_list` were
sampled every 0.25 s. (OBSERVED)

| time from view start | master (79) | XHS PWM | `imx462_hrtimer` |
|---|---|---|---|
| idle before | 0 | requested, **not enabled** (29,625 ns, 83 ns, inverse) | absent |
| +0 s | **1** (slave) | not enabled | absent |
| +0.3 s | 1 | **enabled**, same period and duty | **armed**, period exactly **4.833000 s** (8 intervals) |
| view stopped (+40 s) | 1 | not enabled | **cancelled** |
| idle later | 0 | not enabled | absent |

This confirms, on the hardware:

- a long preview exposure switches the sensor to **slave mode**
  (`master-gpios` 1) and the SoC then times frames with the hrtimer while the
  PWM supplies XHS, as in [Streaming](#streaming);
- on stop, the PWM is disabled and the timer cancelled with XVS left high;
  `master-gpios` stays 1 until the next exposure change, which fits it being
  set by the exposure control rather than by stop.

Not confirmed: the single-line-time XVS low pulses (about 30 µs, far below the
sampling interval), and why a 5000 ms request gives a 4833 ms period
(**unresolved**: the imager's ms-to-lines conversion, or the driver's
lines-to-ms arithmetic).

Consumer notes (OBSERVED, same session): scenery view runs auto-exposure
(about 2.1 s here, so master mode) and caps manual exposure at 1 s
(`isp_range_exp_us_scenery` = 30 µs – 1 s), so it never reaches slave mode.
Star-mode continuous exposure does.

Method caution: `v4l2-ctl --get-ctrl` on the sensor subdev is **not**
read-only. Each open runs the subdev open handler, which resets HFLIP, VFLIP,
the test pattern and VBLANK ([Window crop](#window-crop-set_selection)). An earlier attempt
polled it during a view; `zwoair_imager` was restarted afterwards to re-apply
its settings. Use debugfs and `/proc/timer_list` instead.

## ioctls

The public `RKMODULE_*` set is kept, with these changes (READ):

| ioctl | number | ZWO behaviour |
|---|---|---|
| `RKMODULE_SET_QUICK_STREAM` | `0x400456CA` | **rejected**, `-EINVAL` ("not quick stream.") |
| ZWO: get sensor offset (`_IOR('V', BASE_VIDIOC_PRIVATE + 20, struct rkmodule_sensor_offset)`) | `0x800856D4` | returns `{left = 0, top = 13}` |
| `RKMODULE_GET_MODULE_INFO`, `GET/SET_HDR_CFG`, `SET_CONVERSION_GAIN`, `GET_LVDS_CFG`, `PREISP_CMD_SET_HDRAE_EXP` | as public | |

`struct rkmodule_sensor_offset { u32 left; u32 top; }` is a ZWO addition to
`rkmodule.h`, also used by ZWO's `video_rkcif` (see
[video_rkcif-zwo-delta](video_rkcif-zwo-delta.md)). The top offset of 13 lines
is presumably the sensor's optical-black / effective-pixel start (INFERRED).

## sysfs (on the I²C client device)

| attribute | mode | public | ZWO |
|---|---|---|---|
| `cam_s_cg` | write-only | 0 = LCG, 1 = HCG | the same, and kept across stream restarts (step 2 of start) |
| `cam_s_pwr` | write-only | — | sets `power-gpios` (0 = off, 1 = on); "input 0 for power-down, 1 for power-up" on a bad value |
| `cam_s_off` | write-only | — | sets the black-level offset: writes *BLKLEVEL* `0x300a` and remembers it for test-pattern off. Default 30 (READ). Its accepted range is **unresolved** (only "wrong offset" is visible) |

Consumer: `zwoair_imager` (`img_cam_mipi::SetCamOffset`) runs `sudo sh -c
'echo N > …/5-001a/cam_s_off'` (READ).

## Power sequencing

- **On:**
  1. Select the default pins.
  2. Enable 2 bulk regulators. Public has 3: `avdd`, `dovdd` and `dvdd`.
     Which one ZWO drops is **unresolved**; the S50 DT lists three supplies.
  3. Drive `power-gpios` high.
  4. Pulse reset low for 0.5–1 ms.
  5. Drive pwdn high.
  6. Wait about 0.2 ms, then 5–10 ms.

  There is no clock enable (READ).
- **Off:** pwdn low, reset low, sleep pins, regulators off, `power-gpios` low
  (READ).

## Consumers

- `zwoair_imager` (`img_cam_mipi`): V4L2 subdev controls, including exposure
  in lines with the long-exposure path; `cam_s_off`; selection (crop) through
  `/dev/v4l-subdev*` (READ, strings and decompiled callers).
- ZWO's `video_rkcif`: the sensor-offset ioctl (READ, its messages).
- `librkaiq`: the standard `RKMODULE_*` ioctls (as public; not re-analysed).

## Model variants

Only the S50 ships `imx462.ko` (READ, `drivers_index.json`). Other models use
other sensors, not compared: the S30 uses `imx662` (plus `gc2083`); the `S30P` and `S50P`
folders of the 32-bit packages up to v3.3.1 (likely pre-release Pro hardware,
INFERRED) carry `imx585`/`imx586` and `imx585`.

## Version history

The ZWO build is byte-identical across v2.6.1–v3.5.0 and matches the unit's
stock module (READ, sha256 index).

## Open questions

- HWID values for other camera modules, and what fails if a board has
  HWID ≠ 3.
- Which regulator ZWO's 2-supply list omits, and why `xvclk` isn't used
  (on-module oscillator?).
- The accepted range of `cam_s_off`.
- The meaning of `0x309c` and the reserved registers `0x300e` and `0x3013`.
- Whether HDR×2 is used by any ZWO consumer.
- Why a 5000 ms continuous exposure gives a 4833 ms slave period (OBSERVED
  2026-12-02): the imager's conversion or the driver's arithmetic.
