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

The analysis artefacts are in
`<firmware>/v3.5.0/drivers_decompiled/iscope/S50/imx462/`: `dwarf.json`,
`symbols.txt` and `ghidra/imx462.ko/`. The LVDS, test-pattern, `cam_s_off` and
exposure findings (2026-12-04) were also checked against the module's own
disassembly and `.data`/`.rodata` bytes. The module itself is
`<firmware>/v3.5.0/iscope/others/S50/imx462.ko`. Addresses written
"`.text`+0x…" are offsets into its `.text` section (objdump). Ghidra's file
names use image addresses, which are `.text` offset + 0x10228 for this module
(for example `set_fmt` is `.text`+0x77c, Ghidra 0x109a4).

## Summary of changes

| area | public 00.01.00 | ZWO 00.01.09 |
|---|---|---|
| bus | LVDS or MIPI, from the DT endpoint | **LVDS only** (`V4L2_MBUS_CCP2`, flags `0x118`); the MIPI tables are removed |
| modes | LVDS 10-bit 1948×1110 at 60 fps; LVDS 10-bit HDR×2; plus two MIPI modes | **12-bit linear** 1920×1080 at 30 fps; 10-bit HDR×2 1920×1080 at 30 fps |
| crop | fixed crop bounds | **runtime window crop** through `set_selection` |
| `set_fmt` mode choice | nearest size among all modes | only modes whose **fourcc** equals the request's `code`; mode 0 when none matches. See [Format negotiation](#format-negotiation-set_fmtget_fmt) |
| `get_fmt` (ACTIVE) | the current mode's size | always **1920×1080**, even after a crop |
| link frequency menu | 111.37 MHz, 222.75 MHz | 222.75 MHz only |
| sensor clock | requests `xvclk` and sets it to 37.125 MHz | doesn't request a clock (the module has its own oscillator, INFERRED) |
| power | regulators, reset, pwdn | adds `power-gpios` (on first) and `master-gpios` |
| identity | checks chip id `0xb2` once | accepts `0xb2` or `0xf4`, with retries; also checks a **module HWID** on two GPIOs |
| long exposure | exposure ≤ frame length | **slave mode** with host-generated sync for exposures of about 3 s or more |
| quick stream | `RKMODULE_SET_QUICK_STREAM` supported | rejected (`-EINVAL`, "not quick stream.") |
| sensor offset | — | new ioctl reporting the active-area offset (left 0, top 13) |
| sysfs | `cam_s_cg` | `cam_s_cg`, plus `cam_s_pwr` and `cam_s_off` |
| black level | table default | the mode table loads 30 (`0x1e`, linear) or 60 (HDR×2), then a normal stream start rewrites it from `cam_s_off` (0–511, low 8 bits written; 30 after probe). Also restored after a test pattern |
| test pattern | pattern n − 1; toggles `0x300e` | pattern n; never writes `0x300e` |
| LVDS sync codes | 10-bit linear codes | 12-bit linear codes (mode 0); HDR codes unchanged |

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

Mode 0 is the default. Both modes point to the **same** writable crop table
(READ, `.data` relocations of `lvds_supported_modes`). `pix_fmt` is read only
by `set_fmt` ([Format negotiation](#format-negotiation-set_fmtget_fmt)); every
other function that reports a format uses `bus_fmt`.

### LVDS configuration (data)

Each mode carries a `struct rkmodule_lvds_cfg` (68 bytes: an `rkmodule_lvds_mode`
value, then four sync-code groups indexed by `LVDS_CODE_GRP_LINEAR`, `_LONG`,
`_MEDIUM`, `_SHORT`). `RKMODULE_GET_LVDS_CFG` (`0x804456C7`) copies the
**current mode's** structure to the caller unchanged, as public does (READ,
`imx462.ko` `df5ddeb3e415…`, `lvds_supported_modes` in `.data` and
`imx462_ioctl`; layout from DWARF). The structure has no bit-width field: the
data width is given only by the mode's bus format (12 bits for mode 0, 10 bits
for mode 1) (READ, DWARF `rkmodule_lvds_cfg`; DOC, `rk-camera-module.h`).

Sync codes are SAV/EAV pairs. *act* = valid (active) lines, *blk* = invalid
(blanking) lines; *odd*/*even* = the sensor's frame-ID alternation. Groups
not listed are all zero.

| mode | `.mode` | group | frame | act SAV | act EAV | blk SAV | blk EAV |
|---|---|---|---|---|---|---|---|
| 0 (12-bit linear) | 0 = `LS_FIRST` | LINEAR | odd | `0x800` | `0x9d0` | `0xab0` | `0xb60` |
| 0 | | LINEAR | even | 0 | 0 | 0 | 0 |
| 1 (10-bit HDR×2) | 2 = `SONY_DOL_HDR_1` | LONG | odd | `0x001` | `0x075` | `0x0ac` | `0x0d8` |
| 1 | | LONG | even | `0x101` | `0x175` | `0x1ac` | `0x1d8` |
| 1 | | SHORT | odd | `0x002` | `0x076` | `0x0ac` | `0x0d8` |
| 1 | | SHORT | even | `0x102` | `0x176` | `0x1ac` | `0x1d8` |

(READ, same citation.)

- **Mode 0 differs from public.** Public's 10-bit linear mode uses `0x200`,
  `0x274`, `0x2ac`, `0x2d8` (DOC). ZWO's codes are those values shifted left by
  2, the same codes expressed in 12 bits (INFERRED from the values).
- **Mode 1 is identical to public**, including `SONY_DOL_HDR_1` and the
  LONG/SHORT groups (DOC, public `lvds_supported_modes`).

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
Its *BLKLEVEL* stays at the public `0x300a` = 0x3c (60) (READ,
`imx462_hdr2_lvds_regs`). In both modes the table value is transient on a
normal stream start: the control replay then writes the `cam_s_off` value (see
[Streaming](#streaming)). It survives only a long-exposure restart.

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
  returns a centered 1920×1080 at top 21 (linear) or 13 (HDR).
- **Subdev open** sets the crop to 0, 0, 1920×1080 if none is set, applies it,
  and resets HFLIP, VFLIP and the test pattern to 0 and VBLANK to 2 (READ).
- The crop takes effect at the next stream start. The crop table is written
  after the mode table.
- The crop changes only the **current** mode's width, height and VTS default,
  but the crop table is shared. So after a crop in mode 0 and a later switch
  to mode 1 (by `set_fmt` or `RKMODULE_SET_HDR_CFG`), mode 1 still reports
  1920×1080 while the next stream start writes the ROI window and
  VMAX = ROI height + 45 after the HDR table (READ, `.data` relocations;
  `imx462_lvds_wincrop_regs`; `__imx462_start_stream`). The exposure control
  replay then rewrites VMAX; the window registers stay at the ROI.

## Format negotiation (`set_fmt`/`get_fmt`)

Evidence: READ, `imx462.ko` `df5ddeb3e415…`, `imx462_set_fmt` (`.text`+0x77c),
`imx462_get_fmt` (`.text`+0x5dc), `imx462_open`, the enumeration callbacks,
and the mode words in `.data` (`lvds_supported_modes`); layouts from DWARF.
Public behaviour DOC (v2.2.5e `imx462_set_fmt`, `imx462_find_best_fit`).

**Which mode `set_fmt` picks.** ZWO's driver filters by format first, then by
size:

1. Only modes whose `pix_fmt` (a V4L2 **fourcc**) equals the request's `code`
   field are candidates. `bus_fmt` is not compared. The request's `code` is
   compared as a plain 32-bit number.
2. Among the candidates, the distance is |mode width − requested width| +
   |mode height − requested height|, using the mode's **current** size (after
   any crop). The smallest distance wins; on a tie the **later** mode wins
   (public: the earlier one).
3. When no mode's fourcc matches, **mode 0** is chosen, whatever the size.
   There is no error.

With the shipped table (mode 0 `RG12`, mode 1 `RG10`) the size never decides
anything:

| request `code` | mode chosen |
|---|---|
| `RG12` (0x32314752) | 0, any size |
| `RG10` (0x30314752) | 1, any size |
| anything else, including the media-bus codes 0x3012 and 0x300f | 0, any size |

So a full-size `RG12` request after a crop still selects mode 0. Mode 1 is
reachable only with an `RG10` fourcc or `RKMODULE_SET_HDR_CFG`. A caller that
sends a real media-bus code (as a public V4L2 client would) can never select
mode 1 this way. Public picks by size alone, among all modes.

**What it writes back** (both TRY and ACTIVE), as public does:

- `code` = the chosen mode's `bus_fmt`, a **media-bus code**
  (`MEDIA_BUS_FMT_SRGGB12_1X12` or `_SRGGB10_1X10`), not the fourcc that was
  sent;
- width, height = the chosen mode's current size. For mode 0 after a crop
  this is the **ROI size**, not 1920×1080;
- field = `V4L2_FIELD_NONE`;
- the other format fields (colorspace and so on) are left as the caller sent
  them. The return value is always 0.

**TRY:** the result is stored as the pad's try format. A pad number beyond
the sub-device's single pad logs a kernel warning and uses pad 0. Nothing else
changes.

**ACTIVE:** the pad number is not checked. Then:

| item | value |
|---|---|
| current mode | the chosen mode |
| `V4L2_CID_HBLANK` | range and default fixed at HTS default − width |
| `V4L2_CID_VBLANK` | minimum and default VTS default − height, maximum 0x3FFFF − height, step 1 |
| `V4L2_CID_PIXEL_RATE` | 148,500,000, **for both modes** (public: by HDR mode) |
| `V4L2_CID_LINK_FREQ` | menu index 0, **for both modes** (public: index 1 for HDR) |
| current VTS | the mode's VTS default |

ACTIVE does **not** touch the crop rectangle, the crop table, the exposure or
the stream state. It is accepted while streaming; the new mode's tables are
written only at the next stream start. It writes no registers itself.

**`get_fmt`:**

- **TRY:** returns the pad's stored try format (same pad warning as above).
- **ACTIVE:** width **1920** and height **1080** as constants, `code` = the
  current mode's `bus_fmt`, field `V4L2_FIELD_NONE`. The crop and the mode's
  current size are ignored. Public returns the current mode's size. So after a
  crop, `get_fmt` reports 1920×1080 while `set_fmt` reports the ROI.

**Other format reporters**, all keyed on `bus_fmt`, as public:
`enum_mbus_code` returns the current mode's `bus_fmt` at index 0 only;
`enum_frame_sizes` matches the requested code against `bus_fmt`;
`enum_frame_interval` reports `bus_fmt`, size, maximum frame rate and HDR mode.
Subdev open initialises the try format from mode 0 (`bus_fmt`, its current
size, field NONE).

**With ZWO's `video_rkcif`** ([video_rkcif-zwo-delta](video_rkcif-zwo-delta.md),
S_FMT/TRY_FMT): it reads `get_fmt` first (always 1920×1080 here), then sends an
ACTIVE `set_fmt` with the fourcc in `code`. So the pixel format the app asks
for selects the sensor mode: `RG12` → linear, `RG10` → HDR×2. Because the
call is ACTIVE even for `VIDIOC_TRY_FMT`, a TRY on the video node changes the
sensor's current mode too (INFERRED from the two READ behaviours).

## Streaming

Evidence for this section: READ, `__imx462_start_stream`, `__imx462_stop_stream`, `imx462_hrtimer`, `run_work`, `imx462_probe` (PWM setup).

**Start**, in both modes:
1. Write the mode table, then the crop table.
2. Set *0x3009* bit 4 (HCG) from the current conversion-gain choice (read,
   modify, write).
3. **Only when started by `s_stream`:** replay every control through the V4L2
   control handler set-up, as public does. The start routine takes a flag;
   `s_stream` passes 1 (`.text`+0x194c), the long-exposure restart in the
   exposure control passes 0 (`.text`+0x1de4) and gets no replay (READ).
   - The framework calls the control's set handler with its stored value for
     each control that is neither read-only nor a button (DOC, 4.19
     `__v4l2_ctrl_handler_setup`), in creation order: VBLANK, EXPOSURE,
     ANALOGUE_GAIN, TEST_PATTERN, HFLIP, VFLIP (READ, `imx462_probe`).
   - The power gate in the set handler passes, because `s_stream` took a
     runtime-PM reference first (READ).
   - So VMAX, SHS1, `master-gpios`/`workmode`, gain, the flip bits and the
     test pattern are re-written after the tables. The test-pattern control
     (normally 0) takes the off path and writes `0x300a` = the stored
     `cam_s_off` value's low byte (0x00 if a pattern is on). See
     [Test pattern](#test-pattern).
   - `workmode` is therefore set by the replayed exposure before the
     master/slave steps below.
4. Apply the initial HDR exposure (HDR modes, if one was set).

**Long-exposure restart** (exposure control, while streaming, see
[Exposure](#exposure)): the stream is stopped, SHS1 and VMAX are written, and
the start routine runs **without** the replay. The tables then overwrite what
they contain: in linear mode `0x3007` = 0x40 (flip bits cleared, while the
flip controls keep their values); `0x300a` = the table black level;
`0x3020` = 0x02 (the low SHS1 byte; `0x3021`/`0x3022` keep the computed
values); and VMAX = crop height + 45 (the crop table, written last). Gain (`0x3014`) is not in the tables and is kept (READ, the
tables in `.rodata`/`.data`, `imx462_set_ctrl`). Whether `zwoair_imager`
re-applies anything after such a change is **unresolved**.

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
| `V4L2_CID_ANALOGUE_GAIN` | `0x3014`, range 0 … 0xee (238) | `0x3014`, range **0 … 0xf0 (240)**, step 1, default 0 (OBSERVED 2026-12-04, `v4l2-ctl -l` on the stock module; the open build, with the public 238, differed only here). Not yet confirmed by READ |
| `V4L2_CID_VBLANK` | VTS = height + vblank (halved in HDR); writes `0x301a`, `0x3019`, `0x3018` | the same VTS, but writes only `0x301a` (bits 17:16) and `0x3018` (bits 7:0); **`0x3019` is not written** (READ, `imx462_set_ctrl`, `.text`+0x1c14–0x1c58). Range after `set_fmt`: VTS default − height … 0x3FFFF − height |
| `V4L2_CID_TEST_PATTERN` | menu n: `0x308c` = ((n − 1) << 4) \| 1, `0x300a` = 0, `0x300e` = 0; off: clear bit 0, `0x300a` = 0x3c, `0x300e` = 0x01 | the same 16-entry menu; **`0x300e` is never written**, the pattern number is not decremented, and off restores the `cam_s_off` black level. See [Test pattern](#test-pattern) |
| `V4L2_CID_HFLIP` / `VFLIP` | `0x3007` bits 0/1 | the same |
| `V4L2_CID_LINK_FREQ`, `PIXEL_RATE`, `HBLANK` | read-only | the same values for mode 0; the pixel rate is 148.5 MHz and the link-frequency index 0 in both modes |

Every writable control is replayed with its stored value at each stream start
by `s_stream`, but not at a long-exposure restart (READ; see
[Streaming](#streaming)).

### Test pattern

Evidence: READ, `imx462.ko` `df5ddeb3e415…`, `imx462_set_ctrl` (control
`0x009f0903`) and the menu built in `imx462_probe`; public behaviour DOC
(`imx462_enable_test_pattern`, v2.2.5e).

The menu is the public one: 16 entries, "Disabled" then "Bar Type 1" … "Bar
Type 15" (maximum 15, default 0). Every write first reads *PGCTRL* `0x308c`
(1 byte). All writes are single bytes.

**Pattern n (1 … 15):**

| order | register | value |
|---|---|---|
| 1 | `0x300a` (*BLKLEVEL* low) | 0x00 |
| 2 | `0x308c` (*PGCTRL*) | (n × 16) + 1, i.e. n in bits 7:4 and enable bit 0 set. Menu 1 gives 0x11, menu 15 gives 0xF1 |

The value read from `0x308c` is discarded on this path. Public instead writes
(n − 1) in bits 7:4 (menu 1 gives 0x01) and also writes `0x300e` = 0x00. The
one-step shift against public is real: the shipped instructions shift the menu
index by 4 and set bit 0 with no decrement. So ZWO's "Bar Type n" selects
sensor pattern n, and sensor pattern 0 cannot be selected. Menu 15 selects
sensor pattern 15.

**Off (n = 0):**

| order | register | value |
|---|---|---|
| 1 | `0x300a` (*BLKLEVEL* low) | the stored `cam_s_off` value, low 8 bits (30 = 0x1e after probe) |
| 2 | `0x308c` (*PGCTRL*) | the value read, with bit 0 cleared (bits 7:4 kept) |

- **`0x300e` is not written on either path.** It keeps the 0x00 from the mode
  table. Public writes 0x01 on off and 0x00 on on.
- `0x300b` is not written either.
- The restored black level is the `cam_s_off` value in both modes, even in
  HDR×2, whose table loads 60.
- **This off path also runs at every `s_stream` start,** through the control
  replay (the control is normally 0, and subdev open resets it to 0). So after
  a normal start `0x300a` holds the `cam_s_off` low byte, not the table value,
  in both modes (READ, `__imx462_start_stream` and `s_stream`; see
  [Streaming](#streaming)).

### Exposure

Evidence: READ, `imx462.ko` `df5ddeb3e415…`, `imx462_set_ctrl` (control
`V4L2_CID_EXPOSURE`), `__imx462_start_stream`, and `imx462_probe` for `f1h_ns`.

**Line time.** At probe, `f1h_ns` = 33,333,333 ÷ (mode 0 VTS default, 1125),
integer division: **29,629 ns**. It is computed from mode 0 at probe and is not
updated by a crop or a mode change. The exposure control uses it in two forms:

- **the 3 s threshold:** *L3* = 3,000,000,000 ÷ `f1h_ns` = **101,252 lines**;
- **the slave period:** a whole-microsecond line time, *t*µs = `f1h_ns` ÷ 1000,
  truncated = **29 µs**.

The DT PWM period is not used in either.

- **exposure < *L3*:** master mode.
  - `master-gpios` 0;
  - VMAX = the current mode's VTS default (height + 45 after a crop), or
    exposure + 2 if that is larger;
  - SHS1 = VMAX − exposure − 1;
  - *SHS1* is written as 20 bits: `0x3022` = bits 19:16, `0x3021` = bits
    15:8, `0x3020` = bits 7:0;
  - *VMAX* is written as 18 bits: `0x301a` = bits 17:16, `0x3019` = bits
    15:8, `0x3018` = bits 7:0;
  - VMAX also becomes the driver's current VTS.
- **exposure ≥ *L3*:** slave mode.
  - `master-gpios` 1;
  - SHS1 = 2 (`0x3022` = 0, `0x3021` = 0, `0x3020` = 2);
  - VMAX = the current mode's **height** (1080, or the crop height). This is
    not the VTS default; the host's XVS defines the frame in slave mode;
  - `vsync_ms` = ⌊ exposure × *t*µs ÷ 1000 ⌋ = ⌊ exposure × 29 ÷ 1000 ⌋ ms,
    with both divisions truncating. The product fits in 32 bits up to the
    control maximum (66,666,666 × 29 ≈ 1.93 × 10⁹);
  - the hrtimer period is `vsync_ms` × 1,000,000 ns (READ,
    `__imx462_start_stream`).
- The same truncated ms value is computed in master mode too, and kept as the
  "last period". In master mode `vsync_ms` is set to 1,000,000 but no timer runs.
- If streaming, the stream is **stopped**, the registers written, and the
  stream **restarted** when either:
  - the mode changes (master ↔ slave); or
  - the mode stays slave and the new period ≠ the last period.

  Otherwise the registers are written live. The restart runs without the
  control replay, and the mode and crop tables then overwrite part of what
  was just written (the low SHS1 byte and VMAX); see "Long-exposure restart"
  in [Streaming](#streaming).

**Effective slave exposure.** With *t*µs = 29 rather than 29.629, the hrtimer
period is about 2.1 % shorter than the line count implies. The OBSERVED 4833 ms
for a 5000 ms request (below) needs an exposure of 166,656 to 166,689 lines.
Two candidate line times on the imager side give:

| line time used by the imager | lines for 5000 ms | `vsync_ms` | matches 4833 ms? |
|---|---|---|---|
| 30 µs | 166,666 | 4833 | yes |
| the true 29.629 µs | 168,754 | 4893 | no |

So the 29/30 hypothesis holds: the driver multiplies by 29 µs, and the imager
must have converted ms to lines at 30 µs per line. The driver half is READ and
the imager's 30 µs is INFERRED; the imager was not re-read for this. The slave
threshold of 101,252 lines then corresponds to a request of about 3.04 s.

An open driver that wants to be compatible with `zwoair_imager` reproduces the
truncated 29 µs factor. Using the exact line time would lengthen every long
exposure by about 2 % relative to stock.

**Against `docs/CAMERA_SPEC.md`** (contributed 2026-12-10; found by reading the
sensor over I²C and tracing the stock app on firmware 4.27, with the same driver,
00.01.09):
- Its exposure examples follow `lines = floor(exposure_us / 30)` (10,000 µs →
  333 lines). That independently supports the imager's 30 µs per line above.
- It puts the stock shortfall (about 1.2 % short exposures, about 3.3 % long
  ones) down to the 29.0 µs PWM period in the device tree. The driver does not
  use that period (READ, above). Short exposures are short because of the
  imager's 30 µs conversion against the true 29.63 µs line. Long ones add the
  driver's truncation to 29 µs. The percentages agree; the cause differs.
- Its advice to use 29.63 µs in a from-scratch driver gives the true exposure
  time but not stock-compatible ones; see the note just above.
- It leaves the master/slave switch point open (3 to 4.5 s). The driver puts it
  at *L3* = 101,252 lines, about 3.04 s at the imager's 30 µs per line.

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
sampling interval).

The 4833 ms period for a 5000 ms request is explained by the driver's
arithmetic (READ): it truncates the line time to 29 µs, and the imager's
line count fits a conversion at 30 µs per line (INFERRED). See
[Exposure](#exposure).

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
| `cam_s_cg` | write-only | 0 = LCG, 1 = HCG | the same, and kept across stream restarts (step 2 of start). Any other value logs "input 0 for LCG, 1 for HCG, cur %d" and changes nothing; valid writes log nothing (OBSERVED 2026-12-04, stock and open build alike) |
| `cam_s_pwr` | write-only | — | sets `power-gpios` (0 = off, 1 = on), logging "set power %d" (the value) at info level; on any other value logs "input 0 for power-down, 1 for power-up, cur %d" (the value) and changes nothing (OBSERVED 2026-12-04 on the stock module: "set power 0", "set power 1", "… power-up, cur 7") |
| `cam_s_off` | write-only | — | sets the black-level offset. Details below |

**`cam_s_off`** (READ, `imx462.ko` `df5ddeb3e415…`, `set_brignt_offset`, the
store handler; the initial value is set in `imx462_probe`):

- **Input:** the buffer is parsed as a signed decimal integer (the kernel's
  `kstrtoint` rules, base 10 with optional sign and trailing newline). It is
  accepted when parsing succeeds and the value, taken as unsigned, is below
  512. So the range is **0 … 511**: negative numbers fail the unsigned test,
  and so does a parse error.
- **Rejected input:** logs "wrong offset, %d" at error level. Nothing is
  written and the stored value is unchanged. The write still returns the full
  byte count, so `echo` sees success.
- **Every write** logs "set_brignt_offset %d, %d" (the parsed value and the
  parse result) at info level.
- **Accepted input:**
  - logs "enter imx462_set_conversion_offset, off=%d";
  - stores the value;
  - writes **one byte, the low 8 bits of the value, to `0x300a`** at once.
- **`0x300b`** (on imx290-family sensors, *BLKLEVEL* bit 8, INFERRED) is never
  written. So a value of 256–511 is stored whole but reaches the sensor as
  value − 256. The test-pattern-off path writes the same low byte.
- **The I²C write happens whatever the power or stream state.** Its error is
  ignored.
- **Initial value:** probe sets the stored value to **30**.
- **Scope:** the stored value is a **single module-wide variable**, shared by
  all `imx462` instances, not per device.
- **Re-applied at a normal stream start, indirectly:** the mode table first
  writes `0x300a` (0x1e linear, 0x3c HDR×2). Then, on a start from `s_stream`,
  the control replay runs the test-pattern control's off path, which writes
  the stored value's low byte to `0x300a` (READ, `__imx462_start_stream` with
  its replay flag set by `s_stream`; `imx462_set_ctrl`). The start routine
  never reads the stored value itself. If a test pattern is on, `0x300a` is
  0x00 instead.
- **Not re-applied at a long-exposure restart:** that stop and restart passes
  the flag clear, so no replay runs and the sensor holds the table value
  (0x1e or 0x3c) until `cam_s_off` is written again, a test pattern is turned
  off, or the next `s_stream` start (READ, `imx462_set_ctrl`).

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
- The meaning of `0x309c` and the reserved registers `0x300e` and `0x3013`.
  The driver writes `0x300e` only through the mode tables, always 0x00. Its
  effect is **unresolved**.
- Whether `zwoair_imager` really converts ms to lines at 30 µs per line
  (INFERRED from the OBSERVED 4833 ms; the imager was not re-read).
  `docs/CAMERA_SPEC.md`'s traced examples fit it too (firmware 4.27).
  **unresolved** until confirmed from the imager binary.
- Whether `zwoair_imager` re-applies `cam_s_off` (and the flips) after a
  long-exposure restart, which reloads the table black level and, in linear
  mode, clears the flip bits. A normal `s_stream` start re-applies them
  itself (see [Streaming](#streaming)). **unresolved**.
- Whether HDR×2 is used by any ZWO consumer.

Resolved (2026-12-04, READ):

- The `cam_s_off` range is 0–511, written as one byte to `0x300a`. See
  the sysfs section.
- The 4833 ms slave period: the driver uses a 29 µs line time. See
  [Exposure](#exposure).
- The test-pattern off-by-one against public is real, and `0x300e` is not
  written. See [Test pattern](#test-pattern).
- The LVDS sync codes. See [LVDS configuration](#lvds-configuration-data).
- Mode selection by `set_fmt` (fourcc match, then size; mode 0 by default),
  `get_fmt`'s fixed 1920×1080, and the control replay at `s_stream` start,
  which corrects the earlier "`cam_s_off` not re-applied at stream start".
  See [Format negotiation](#format-negotiation-set_fmtget_fmt) and
  [Streaming](#streaming).
