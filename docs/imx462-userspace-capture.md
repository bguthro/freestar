# `imx462`: vendor-free userspace capture on the Seestar S50

> Clean-room specification. Written from analysis of ZWO's shipped binary
> module(s) listed under "Sources", observation of a unit, and public
> documentation. Contains no ZWO code. Implementations must be written from
> this document, public datasheets and public GPL source only.

Status: draft. Labels: **READ**, **OBSERVED** (date), **INFERRED**, **DOC**,
**unresolved** (see [README](specs/drivers/README.md)).

This spec is a **companion** to [`imx462-zwo-delta.md`](specs/drivers/imx462-zwo-delta.md).
That document is a *delta* against the public GPL kernel module: it says what
ZWO's `imx462.ko` does differently and is the binary-grounded authority on the
sensor's internal behaviour. **This** document is a *recipe*: the device nodes,
ioctls and `{register, value}` sequences a from-scratch **userspace** program
issues, in order, to capture a raw frame on the S50 with **no ZWO program,
library or network API** — talking only to the Linux kernel. It is written so a
new implementation (the intended target is **Rust**) can be built from it alone.
Where it overlaps the delta doc (the register map, slave-mode timing, the black
level) that doc is cited and nothing here contradicts it.

No ZWO binary was disassembled for this document; its modules were analysed only
by listing symbol names and strings, and the sensor was observed by reading it
over I²C and tracing the vendor app. A working proof of concept,
[`PoC-taking-exposure-without-ZWO-libraries.py`](PoC-taking-exposure-without-ZWO-libraries.py), was built from
this and nothing else. Register names in *italics* are the mainline-`imx290.c`
names for this sensor family (**DOC**); Sony publishes no IMX462 datasheet, so
field meanings are **INFERRED** from that source.

## Sources

| build | file | sha256 | provenance |
|---|---|---|---|
| S50, firmware 4.27 (build 2427, app 2.4.0, vendor binaries 2025-03-14) | stock `imx462.ko` on the unit | — | driver logs "driver version: 00.01.09" (OBSERVED) |
| the unit, I²C reads of `i2c-5` 0x1a while the app streamed | — | — | OBSERVED 2026-12-10 (startup table, exposure/gain effects, start/stop order) |
| the unit, V4L2 trace of `zwoair_imager` + our own capture on `/dev/video1` | — | — | OBSERVED 2026-12-10 (ioctl sequence, buffer layout, pixel packing) |
| mainline Linux `drivers/media/i2c/imx290.c` | — | — | DOC (register names, field meanings for the imx290/462 family) |

Platform: Rockchip RV1126, kernel 4.19.111 armv7l, Raspbian 10 (buster) armhf.
The stock kernel driver is used **as-is** for the V4L2 path; the vendor-free
choices are *which* nodes and registers to drive and the direct-I²C
exposure/gain path. Deeper binary findings (LVDS sync codes, `cam_s_off`,
slave-mode arithmetic, power sequencing) are in
[`imx462-zwo-delta.md`](specs/drivers/imx462-zwo-delta.md).

## Purpose and hardware

The IMX462 is the S50's imaging sensor. A userspace driver captures raw Bayer
frames from it through the kernel's V4L2 interface and sets exposure and gain
either through the sensor sub-device or by writing the sensor's registers over
I²C. (OBSERVED unless noted; the device-tree view is in
[CAMERA_SPEC.md](CAMERA_SPEC.md) §1.)

| item | value |
|---|---|
| SoC / board | Rockchip RV1126, "ZWO SeeStar Board V0.1", 4× Cortex-A7 (the camera is on-board, not USB) |
| sensor | Sony IMX462 on **I²C bus 5, address 0x1a** (controller `ff540000`); an unused `imx385` node shares the address with no driver bound |
| pixel link | 12-bit over **4-channel sub-LVDS** (reg `0x3046` = 0xe1), **not** MIPI CSI-2; endpoint bus-type CCP2; Rockchip `rkcif-lvds-subdev` |
| input clock | 37.125 MHz (reg `0x3444`/`0x3445` = 0x20/0x25) |
| line time | *HMAX* 4400 ÷ 148.5 MHz = **29.63 µs** (reg `0x301c`) |
| sensor GPIOs (gpio2 global) | xvs 71, pwdn 76, master 79, reset 80, power 90; id0/id1 66/67 |
| die temperature | a **separate** chip on **I²C bus 5, address 0x48** — not the IMX462 |

On the running stock kernel a userspace driver does **not** touch the GPIOs,
regulators or clock — the kernel driver owns power sequencing (documented in the
delta doc's [Power sequencing](specs/drivers/imx462-zwo-delta.md#power-sequencing) for anyone
replacing the kernel module too).

### Media pipeline

```
media0 rkcif: m00_f_imx462 (/dev/v4l-subdev2)
  -> rockchip-mipi-dphy-rx -> rkcif-lvds-subdev -> /dev/video0..3
media1 rkisp, media2 rkispp: ISP / YUV post-processing (not used)
```

Stay on the **raw** path; it needs none of Rockchip's closed tuning library
(`librkaiq`).

## Userspace interface

### Device nodes

| node | role |
|---|---|
| `/dev/video1` | raw frames (`stream_cif_mipi_id1`): SRGGB12, 1920×1080, 30 fps |
| `/dev/v4l-subdev2` | sensor controls (exposure, gain, HCG) |
| `/dev/i2c-5` | the sensor at 0x1a (direct register path); the temp chip at 0x48 |

**Find the sub-device by name, not number** (node numbers are not stable across
boots): iterate `/sys/class/video4linux/v4l-subdev*`, read each `name`, pick the
one containing `imx462`.

> **Caution (OBSERVED):** opening the sensor sub-device runs the driver's
> subdev-open handler, which resets HFLIP, VFLIP, the test pattern and VBLANK to
> defaults (READ, delta doc). Opening it is therefore **not** read-only. Open it
> once, keep the fd for the whole capture, and set exposure/gain *after* opening.

### V4L2 capture (`/dev/video1`)

The node is **multi-planar**: use `V4L2_BUF_TYPE_VIDEO_CAPTURE_MPLANE`
(type value **9**), the `_mplane` format/buffer structures with one plane, and
`V4L2_MEMORY_MMAP` (value 1). The call order a capture issues (OBSERVED,
identical to the vendor app):

1. `VIDIOC_G_FMT` (type 9) — confirm `pixelformat` == `RG12`
   (`V4L2_PIX_FMT_SRGGB12`, fourcc `0x32314752`), width 1920, height 1080. Read
   `bytesperline` (**3072** on this unit) and `sizeimage` from the returned
   `v4l2_pix_format_mplane`; do not assume them. Do **not** issue `S_FMT`: the
   stock mode is already correct, and a fresh `S_FMT` re-enters the sensor
   mode-select logic described in the delta doc's
   [Format negotiation](specs/drivers/imx462-zwo-delta.md#format-negotiation-set_fmtget_fmt).
2. `VIDIOC_REQBUFS` — count 3, type 9, memory 1.
3. Per buffer: `VIDIOC_QUERYBUF` (one plane), then `mmap` the plane at its
   `m.planes[0].m.mem_offset`, length `m.planes[0].length`.
4. `VIDIOC_QBUF` each buffer.
5. `VIDIOC_STREAMON` (argument: the buffer type, 9).
6. `VIDIOC_DQBUF` to collect frames; `poll` the fd with a timeout of about
   `2 × exposure + 5 s`. **Discard the first dequeued frame** and keep a later
   one. When exposure/gain is changed by direct I²C mid-stream (below), discard
   **three** frames begun under the old settings.
7. `VIDIOC_STREAMOFF` (type 9).
8. `VIDIOC_REQBUFS` count 0 to release.

The frame's monotonic `timestamp` gives the inter-frame period, useful to verify
the achieved exposure.

### ioctls

Encoding is the standard Linux `_IOC(dir, type, nr, size)` with `type` = `'V'`
(**DOC**, `videodev2.h`); `dir` is 0 none / 1 write / 2 read / 3 read-write. The
ones a capture needs:

| name | number / nr | dir | arg | semantics |
|---|---|---|---|---|
| `VIDIOC_G_FMT` | nr 4 | RW | `v4l2_format` (mplane) | report current format |
| `VIDIOC_REQBUFS` | nr 8 | RW | `v4l2_requestbuffers` | allocate/free buffers |
| `VIDIOC_QUERYBUF` | nr 9 | RW | `v4l2_buffer` (+plane) | get mmap offset/length |
| `VIDIOC_QBUF` | nr 15 | RW | `v4l2_buffer` | enqueue a buffer |
| `VIDIOC_DQBUF` | nr 17 | RW | `v4l2_buffer` | dequeue a filled buffer |
| `VIDIOC_STREAMON` | nr 18 | W | `int` (= 9) | start streaming |
| `VIDIOC_STREAMOFF` | nr 19 | W | `int` (= 9) | stop streaming |
| `VIDIOC_S_CTRL` | nr 28 | RW | `v4l2_control` | set exposure / gain control |
| `SET_CONVERSION_GAIN` (ZWO private) | `_IOW('V', 0xC6, u32)` | W | `u32` | 0 = low conversion gain, 1 = high. Consumer: `zwoair_imager` (OBSERVED) |

Standard controls used on the sub-device: `V4L2_CID_EXPOSURE` (`0x00980911`,
value in sensor lines) and `V4L2_CID_ANALOGUE_GAIN` (`0x009E0903`, 0 … 240). The
HCG toggle has no standard CID; it is the private ioctl above, or I²C bit 4 of
`0x3009`.

### Sensor register access over I²C (`i2c-5`, 0x1a)

A **16-bit** register address, big-endian, precedes the data. Multi-byte sensor
fields (*VMAX*, *SHS1*, *HMAX*) are **little-endian** in register order (low byte
at the lowest address). Transactions:

- **read:** one write of 2 bytes (`reg_hi`, `reg_lo`) then a read of *n* bytes —
  two messages under `I2C_RDWR` (`0x0707`): `{addr, flags 0, len 2}` then
  `{addr, flags I2C_M_RD, len n}`.
- **write:** one message `{addr, flags 0, len 2+n}` carrying `reg_hi`, `reg_lo`
  and the data.

## Behaviour

### Pixel format and unpacking

- **1920×1080, Bayer order RGGB** (the app's saved orientation is GRBG — a flip,
  not a different sensor order).
- **Packed 12-bit:** two pixels occupy three consecutive bytes, low bits first.
  Each row is `bytesperline` (3072) bytes; only the first `width × 3 ÷ 2` = 2880
  carry pixels, the remainder is padding. For a byte triple `(b0, b1, b2)` the
  two 12-bit pixels are: the first = `b0` in bits 0–7 with the low nibble of
  `b1` in bits 8–11; the second = the high nibble of `b1` in bits 0–3 with `b2`
  in bits 4–11. Values span 0 … 4095.
- **Black level ≈ 30** (reg `0x300a` = 30; the app also writes offset 30 to
  `cam_s_off` at open — delta doc's
  [sysfs section](specs/drivers/imx462-zwo-delta.md#sysfs-on-the-ic-client-device)).

> **unresolved:** an earlier note described the data as "12-bit shifted left by 4
> in a 16-bit container." The working capture and the `bytesperline` of 3072
> show the raw node delivers **packed** 12-bit as above. Treat packed as
> authoritative and read `bytesperline` at runtime rather than assuming a
> container width.

### Exposure (direct-I²C path)

With the sensor in standby, convert the requested exposure to sensor lines and
set *SHS1* and *VMAX* (OBSERVED; consistent with the delta doc's
[Exposure](specs/drivers/imx462-zwo-delta.md#exposure)):

| quantity | register(s) | relation |
|---|---|---|
| exposure lines | — | `lines = floor(exposure_us / 29.63)` (use the **true** 29.63 µs; see accuracy note) |
| *VMAX* | `0x3018`–`0x301a` (LE, 18-bit) | `VMAX = max(1125, lines + 2)` |
| *SHS1* | `0x3020`–`0x3022` (LE, 20-bit) | `SHS1 = VMAX − lines − 1` |

Apply as one group with a register hold: set *REGHOLD* `0x3001` = 1, write the
fields, then `0x3001` = 0 (OBSERVED). Worked points (OBSERVED):

| exposure | lines | VMAX | SHS1 |
|---|---|---|---|
| 10 000 µs | 333 | 1125 | 791 |
| 500 000 µs | 16 666 | 16 668 | 1 |
| 2 000 000 µs | 66 666 | 66 668 | 1 |

### Gain (direct-I²C path)

| quantity | register | rule |
|---|---|---|
| analogue gain | *GAIN* `0x3014` | 0.3 dB per step (40 = 12 dB); range 0 … 240 |
| high conversion gain | bit 4 of *FRSEL/HCG* `0x3009` | read-modify-write |

The vendor maps an **API gain** 0 … 300 onto these (OBSERVED, swept
0/10/…/79/80/200):

| API gain | HCG (`0x3009` bit 4) | `0x3014` |
|---|---|---|
| 0 … 79 | off | `floor(API / 3)` |
| 80 … up | on | `floor((API − 80) / 3)` |

Crossing 79 → 80 turns HCG on and drops analogue gain by ~7.8 dB. A from-scratch
driver may expose `0x3014` and the HCG bit directly with its own scale; the table
is only needed for byte-compatibility with the vendor app.

### Exposure modes (master vs slave)

| | master (self-timed) | slave (host-timed) |
|---|---|---|
| when | exposure **< 3.000 s** (≤ 101 251 lines) | exposure **≥ 3.000 s** (≥ 101 252 lines) |
| *XMSTA* `0x3002` while streaming | 0 (sensor self-times) | 1 (timing from outside) |
| *VMAX* / *SHS1* | `lines+2` / computed | **1080 / 2** (fixed; length not in registers) |
| `0x304b` (*XVS/XHS* output) | `0x0a` (outputs on) | `0x00` (outputs off) |
| frame length set by | the sensor | the SoC: a PWM supplies line sync (XHS, `ff440010`) and GPIO-71 + an hrtimer supply frame sync (XVS) |

The boundary is exactly 101 251 × 29.63 µs = 3.000 s (OBSERVED). On the stock
kernel, use the driver's `V4L2_CID_EXPOSURE` control for slave-mode exposures —
it sets up the PWM/hrtimer; reproducing slave timing from scratch means driving
XVS (GPIO-71) and the `ff440010` PWM yourself, per the delta doc's
[Streaming](specs/drivers/imx462-zwo-delta.md#streaming). Direct-I²C exposure is practical up
to ~3 s (master); master mode reaches ~7.7 s before *VMAX*'s 18 bits overflow.

**Accuracy note (OBSERVED):** the vendor board file uses a 29.0 µs line time, so
stock runs ~1.2 % short on short (master) exposures and ~3.3 % short on long
(slave) ones. The true **29.63 µs** avoids the master-mode error. For
byte-compatible long-exposure timing with `zwoair_imager`, instead reproduce its
truncated factor — delta doc's
[Effective slave exposure](specs/drivers/imx462-zwo-delta.md#exposure).

### Start / stop and the startup table

At every stream start the sensor returns to chip defaults (power cycle or reset),
then the setup table is written in standby. A from-scratch driver that writes it
after reset reaches the same state. **Order** (OBSERVED to a few ms): reset →
wait ~35 ms → table from `0x3007` → window size (`0x303e`, `0x3042`) → exposure
(*SHS1* `0x3020`, *VMAX* `0x3018`), gain, HCG → `0x304b` = 0x0a (master only) →
*STANDBY* `0x3000` = 0 → wait ~35 ms → *XMSTA* `0x3002` = 0. To stop: both
`0x3000` and `0x3002` back to 1, wait ~35 ms.

On the stock kernel, STREAMON/STREAMOFF perform this, so a V4L2 userspace driver
does not write these registers itself; they are listed for a driver that also
replaces the kernel module. `0x3017`, `0x3072`, `0x3073` also change while
streaming — likely status, not identified (**unresolved**).

**Full startup table.** The complete set of registers in 0x3000–0x34ff that
differ from the chip default at exposure 0.5 s, gain 0 (OBSERVED; a register
equal to its default is invisible to this method and harmless after reset). All
single-byte values.

| reg | default | S50 | reg | default | S50 | reg | default | S50 |
|---|---|---|---|---|---|---|---|---|
| `0x3007` | 0x00 | **0x40** | `0x300a` | 0xf0 | **0x1e** | `0x300e` | 0x01 | **0x00** |
| `0x300f` | 0x01 | **0x00** | `0x3010` | 0x01 | **0x21** | `0x3011` | 0x00 | **0x02** |
| `0x3012` | 0xf0 | **0x64** | `0x3016` | 0x08 | **0x09** | `0x3018` | 0x65 | **0x1c** |
| `0x3019` | 0x04 | **0x41** | `0x3020` | 0x00 | **0x01** | `0x303e` | 0x49 | **0x38** |
| `0x3042` | 0x9c | **0x80** | `0x3046` | 0x01 | **0xe1** | `0x304b` | 0x00 | **0x0a** |
| `0x305c` | 0x0c | **0x18** | `0x305e` | 0x10 | **0x20** | `0x3070` | 0x01 | **0x02** |
| `0x3071` | 0x00 | **0x11** | `0x309b` | 0x00 | **0x10** | `0x309c` | 0x20 | **0x22** |
| `0x30a2` | 0x00 | **0x02** | `0x30a6` | 0x10 | **0x20** | `0x30a8` | 0x10 | **0x20** |
| `0x30aa` | 0x10 | **0x20** | `0x30ac` | 0x10 | **0x20** | `0x30b0` | 0x41 | **0x43** |
| `0x3119` | 0x92 | **0x9e** | `0x311c` | 0x12 | **0x1e** | `0x311e` | 0x05 | **0x08** |
| `0x3128` | 0x07 | **0x05** | `0x313d` | 0x80 | **0x83** | `0x3150` | 0x02 | **0x03** |
| `0x315e` | 0x1b | **0x1a** | `0x3164` | 0x1b | **0x1a** | `0x317c` | 0x17 | **0x00** |
| `0x317e` | 0x17 | **0x00** | `0x3257` | 0x00 | **0x03** | `0x3264` | 0x08 | **0x1a** |
| `0x3265` | 0xe0 | **0xb0** | `0x3266` | 0x19 | **0x02** | `0x326b` | 0x00 | **0x10** |
| `0x3274` | 0x9f | **0x1b** | `0x3275` | 0x31 | **0xa0** | `0x3276` | 0x1a | **0x02** |
| `0x32b8` | 0x01 | **0x50** | `0x32b9` | 0x00 | **0x10** | `0x32ba` | 0x05 | **0x00** |
| `0x32bb` | 0x00 | **0x04** | `0x32c8` | 0x01 | **0x50** | `0x32c9` | 0x00 | **0x10** |
| `0x32ca` | 0x05 | **0x00** | `0x32cb` | 0x00 | **0x04** | `0x332c` | 0xd1 | **0xd3** |
| `0x332d` | 0xf0 | **0x10** | `0x332e` | 0x0c | **0x0d** | `0x3358` | 0xff | **0x06** |
| `0x3359` | 0xf3 | **0xe1** | `0x335a` | 0x3f | **0x11** | `0x3360` | 0xe0 | **0x1e** |
| `0x3361` | 0xc0 | **0x61** | `0x3362` | 0x0d | **0x10** | `0x33b0` | 0x03 | **0x50** |
| `0x33b2` | 0x00 | **0x1a** | `0x33b3` | 0x00 | **0x04** | `0x3444` | 0x40 | **0x20** |
| `0x3445` | 0x4a | **0x25** | `0x3480` | 0x92 | **0x49** | | | |

`0x3018`–`0x3022` hold exposure/*VMAX*/*SHS1* and change with the exposure (the
values above are for 0.5 s). The meaning-bearing registers:

| reg | value | meaning (DOC/INFERRED) |
|---|---|---|
| `0x3005` | 0x01 | *ADBIT*: 12-bit A/D (equals default here, so absent from the diff table but required) |
| `0x3007` | 0x40 | *WINMODE*: window-crop mode, no flip |
| `0x3009` | 0x02 | *FRSEL*: 30 fps band; **bit 4 = HCG** |
| `0x300a` | 30 (0x1e) | *BLKLEVEL*: black level |
| `0x301c`/`0x301d` | 4400 | *HMAX* → 29.63 µs line |
| `0x303a` | 12 | *WINWV_OB* |
| `0x303c`/`0x3040` | 0 / 0 | *WINPV* / *WINPH* (window position) |
| `0x303e` / `0x3042` | 1080 / 1920 | *WINWV* / *WINWH* (window height / width) |
| `0x3046` | 0xe1 | output: 4-channel sub-LVDS, 12-bit |
| `0x305c`–`0x305f` | 18 00 20 01 | *INCKSEL*: clock setup |
| `0x3444`/`0x3445` | 0x20/0x25 | *EXTCK_FREQ*: 37.125 MHz input |

**Limits (OBSERVED method):** registers equal to their default are invisible and
harmless after reset; write order is known only to a few ms (and should not
matter inside standby); the supply/clock/reset power-up is not covered here (see
the delta doc); range outside 0x3000–0x34ff was not read.

### Die temperature (optional)

Separate chip, **I²C bus 5 address 0x48** (an LM75-class device; not the
IMX462): read a 16-bit word from register 0x00, byte-swap, multiply by 0.0625 to
get °C.

## Consumers

- `zwoair_imager` (`img_cam_mipi`): the stock consumer of this path — V4L2
  sub-device controls (exposure in lines, the long-exposure path), the private
  conversion-gain ioctl, `cam_s_off`, and selection/crop through `/dev/v4l-subdev*`
  (OBSERVED; strings and callers). Our reference program replaces it.
- Reference (ours): [`PoC-taking-exposure-without-ZWO-libraries.py`](PoC-taking-exposure-without-ZWO-libraries.py)
  — one IMX462 frame via V4L2 + I²C / sub-device, no ZWO stack, saved as FITS +
  PNG. It freezes `zwoair_daemon.s`, asks `zwoair_imager` to exit, captures,
  restarts the app, and makes no persistent change. `--control driver` uses the
  sub-device controls; `--control i2c` writes the registers directly (≤ 3 s).

### Rust implementation notes

Guidance only (Matt's request: note crates "where helpful, keep it language-spec
not code"). The ioctl/register contract above is the authority.

| need | crate | note |
|---|---|---|
| V4L2 capture, mmap, standard ioctls | `v4l` / `v4l2r` | both support the multi-planar API, dequeue/enqueue and mmap |
| the private `SET_CONVERSION_GAIN` ioctl | `nix` (`ioctl_write_ptr!`) or `libc::ioctl` | not in the V4L2 crates; encode `_IOW('V', 0xC6, u32)` — or drive HCG over I²C and skip it |
| 16-bit-address register access | `i2cdev` / `i2c-linux` (`I2C_RDWR`) | use the transfer/rdwr API for write-then-read, not the SMBus byte helpers |
| Bayer / 12-bit unpack | `ndarray` or hand-rolled | per-triple bit layout above; keep values `u16` |
| FITS output | `fitrs` / `astro-fits` | 16-bit, `BZERO 32768`, `BAYERPAT 'RGGB'` |

## Model variants

Only the S50 ships `imx462` (READ, delta doc, `drivers_index.json`). The S30 uses
`imx662` (plus a GalaxyCore part, likely GC2083, unconfirmed); the S30P/S50P
folders of the 32-bit packages up to v3.3.1 carry `imx585`/`imx586`. None of
those sensors has been surveyed for this userspace path; the V4L2 + I²C approach
should carry over, but the register map and line timing will differ.

## Version history

Observed against firmware 4.27 / `imx462.ko` 00.01.09. The delta doc notes ZWO's
module is byte-identical across packages v2.6.1–v3.5.0, so this path is expected
stable across those; not re-verified per version here (**unresolved**).

## Open questions

- HCG switch behaviour and the analogue-gain steps between API 0 and 80
  (threshold confirmed at 80; the 0–80 sub-steps only spot-checked).
- The exact exposure line at which the driver leaves master mode (observed at
  3.000 s = 101 252 lines; the strict `≥` boundary line not re-derived).
- Sensor power-up register **order** (dumps show end state, not sequence) and the
  supply/clock/reset pin sequence — see the delta doc's
  [Power sequencing](specs/drivers/imx462-zwo-delta.md#power-sequencing).
- Gain 80 → 200 raised hot pixels ~2.9× versus the expected 4× (a measurement
  question, not a register one).
- `0x3017`, `0x3072`, `0x3073` (change while streaming; likely status).
- The retired "16-bit container" pixel claim — packed 12-bit is confirmed by the
  working capture; noted here so a reader of the earlier draft knows which holds.
