# `video_rkcif`: ZWO changes against the public driver

> Clean-room specification. Written from analysis of ZWO's shipped binary
> module(s) listed under "Sources", observation of a unit, and public
> documentation. Contains no ZWO code. Implementations must be written from
> this document, public datasheets and public GPL source only.

Status: draft. Labels: **READ**, **OBSERVED** (date), **INFERRED**, **DOC**,
**unresolved** (see [README](README.md)).

This is a **delta** spec. The baseline is the public GPL Rockchip CIF driver,
`drivers/media/platform/rockchip/cif/`, in the Firefly RV1126 v2.2.5e kernel.
Anything not listed here behaves as in that source.

## Sources

| build | sha256 | `.modinfo` version | compiler |
|---|---|---|---|
| ZWO, S50 packages v2.6.1–v3.5.0 (unchanged), the same as the unit's stock module | `9f9fc6341400…` | v00.01.0a | GCC 6.3.1 (READ) |
| public reference, built from v2.2.5e with the stock-equivalent config | (local build) | v00.01.0a | GCC 6.5.0 |

The two builds have identical `.modinfo`, module parameters (`debug`,
`debug_csi2`, `version`, `clr_unready_dev`) and the same set of 164 functions.
Even so, the ZWO build is **modified** (READ: DWARF, strings, Ghidra output):

- 44 functions differ in size;
- declaration lines in `capture.c` shift by about 73 lines;
- ZWO has messages and a struct the public tree doesn't (below);
- the public tree has code ZWO's lacks.

The functional differences are the items in §1–§5 below. The crop, format
and size functions among the 44 were read one by one (see "Open questions"
for the verdicts). The remaining size differences are **INFERRED** to come
from the different compiler and the line shifts. Functions outside the crop
and format scope were not examined.

## 1. Sensor active-area offset added to the crop

The public driver computes the stream's active crop (`rkcif_sync_crop_info`)
from the sensor's crop bounds and the user crop. ZWO's adds one step (READ):

- After that computation, the driver asks the terminal sensor for its
  **sensor offset** with a new subdev ioctl:
  `_IOR('V', BASE_VIDIOC_PRIVATE + 20, struct rkmodule_sensor_offset)`, number
  `0x800856D4`.
- `struct rkmodule_sensor_offset { u32 left; u32 top; }` is a ZWO addition to
  the `rkmodule.h` UAPI header. It is in neither Rockchip's develop-4.19 or 5.10
  trees nor Firefly's (READ, by search).
- The returned `left` and `top` are **added to the active crop's left and
  top**.
- If the sensor doesn't implement the ioctl, or it fails, the driver logs
  "Err: get sensor offset config failed!!" and uses an offset of 0.

With ZWO's `imx462` the offset is `{0, 13}`, so the CIF skips the sensor's
first 13 lines (see [imx462-zwo-delta](imx462-zwo-delta.md#ioctls)).
**Compatibility note:** with a sensor that lacks the ioctl, such as the public
`imx462`, every crop sync logs that error once per call.

**Where the offset is added, and why it doesn't fail the check.** The order
of stream-on is the same as in the public driver (READ, `9f9fc6341400…`,
`rkcif_start_streaming`):

1. sensor information is refreshed;
2. on the first stream, the crop is synced (`rkcif_sync_crop_info`), and the
   offset is added there;
3. the format sanity check (`rkcif_sanity_check_fmt`) then runs against the
   active crop, which already includes the offset.

The offset is therefore applied **before** the check. The height is not
reduced, and ZWO's `imx462` reports neither a larger frame nor larger crop
bounds: CROP_BOUNDS is 0, 0 and the mode size, and `get_fmt` gives the mode
size. What lets the stream start is ZWO's **wider bound in the sanity
check**; see §4.

The offset only reaches the hardware when cropping is enabled. Cropping is
enabled when the sensor answers CROP_BOUNDS or a user crop is set. ZWO's
`imx462` answers CROP_BOUNDS, so on the S50 the active crop is always
{left 0, top 13, the mode width, the mode height} unless a user crop is set
(READ, `rkcif_sync_crop_info`; INFERRED for the S50 combination).

## 2. `VIDIOC_S_SELECTION` forwarded to the terminal sensor and kept as the sensor crop

| | public | ZWO (READ) |
|---|---|---|
| target subdev | the immediate remote subdev | the **terminal** sensor (through any bridge) |
| pad | the remote pad | 0 |
| sensor without `set_selection`, or returning `-ENOIOCTLCMD` | error returned | treated as success |
| other error | returned | logged ("sd %s set selection failed!") and returned |
| on success | copies the result back | copies the result back, **and** stores it as the stream's sensor crop (enables cropping) and as the terminal sensor's current selection |
| debug log (`debug` ≥ 1) | pad, which, target | also the rectangle (width, height, left, top) |

**Second forward (READ, `9f9fc6341400…`, `rkcif_s_selection`).** After the
terminal-sensor step, ZWO's driver also calls `set_selection` on the
**immediate** remote subdev of the video node. It passes the same target and
pad, and the rectangle the sensor returned **with left and top set to 0**
(width and height kept). This second call decides what the ioctl returns:

| immediate remote | ioctl result | rectangle returned to the caller |
|---|---|---|
| none | `-ENODEV` | the sensor's result |
| no `set_selection` | `-ENOIOCTLCMD` | the sensor's result |
| call fails | that error | the sensor's result |
| call succeeds | 0 | the second call's result |

In every row the sensor crop from the first step is already stored. If no
terminal sensor is found, the first step is skipped and only the second runs.

On the S50 the CIF's immediate remote is the CSI D-PHY. Its input comes from
`imx462` (READ, the unit's stock device tree: `rkcif_mipi_lvds` port to
`csi-dphy@ff4b0000` port 1, `imx462` to port 0). The public driver for that
D-PHY (`phy-rockchip-mipi-rx`) has no `set_selection` (DOC). So a
`VIDIOC_S_SELECTION` on the video node most likely crops the sensor and then
reports failure (INFERRED; ZWO's built-in D-PHY driver is not analysed, so
**unresolved** for the unit). `zwoair_imager` may set the selection on the
sensor subdev directly instead (see Consumers).

**Which bounds apply to a region of interest.**

- **When it is set**, the CIF checks nothing. Only the sensor's
  `set_selection` limits apply. For ZWO's `imx462` those are left + width
  ≤ 1944 and top + height ≤ 1096, each value up to the full frame (see
  [imx462-zwo-delta](imx462-zwo-delta.md#window-crop-set_selection)).
- **At the next sync** (S_FMT, or the first stream-on), the stored sensor
  crop is replaced by the sensor's CROP_BOUNDS. For ZWO's `imx462` that is
  (0, 0, ROI width, ROI height), because its mode size follows the window.
  The ROI's origin is applied by the sensor, never by the CIF.
- **At stream-on**, the check is the ROI size plus the §1 offset against the
  sensor's `get_fmt` size (now the ROI size), with the §4 tolerance:
  ROI width ≤ ROI width + 4 and 13 + ROI height ≤ ROI height + 17. It passes
  for any ROI (INFERRED from the combination with ZWO's `imx462`).

Together with ZWO's `imx462` `set_selection` (a sensor window crop), this makes
a region-of-interest set on the video node crop **in the sensor**. The CIF then
follows the new sensor size without needing a separate user crop. (INFERRED
from the combination.)

## 3. No quick-stream on reset

On a reset after a CSI-2 error, hotplug or cut-off (`rkcif_do_reset_work`),
the public driver stops and restarts the terminal sensor with
`RKMODULE_SET_QUICK_STREAM` ("quick stream on/off subdev:%s failed"). ZWO's
has no quick-stream path: it stops and starts **every** subdev, including the
sensor, with a normal `s_stream` (READ; the strings and that branch are absent).
This matches ZWO's `imx462`, which rejects quick stream. A replacement that
keeps the public behaviour must have the sensor support quick stream, or fall
back to `s_stream` as ZWO's does.

## 4. Crop sanity check tolerates 4 extra columns and 17 extra lines

`rkcif_sanity_check_fmt` runs at stream-on (on the active crop) and in
S_CROP (on the requested rectangle). It compares the crop with the input
size, which is the terminal sensor's current `get_fmt` width and height
(READ, `9f9fc6341400…`, `rkcif_sanity_check_fmt`, `get_input_fmt`):

| rejects when | public | ZWO (READ) |
|---|---|---|
| right edge (left + width) | > input width | > input width **+ 4** |
| bottom edge (top + height) | > input height | > input height **+ 17** |
| error message | "crop size is bigger than input" | "crop size is bigger than input, crop %d + %d, %d + %d, width %d, height %d" (crop width, left, height, top; input width, height) |

The comparisons are unsigned. The tolerance applies to every sensor and every
caller of the check. The other checks are unchanged: embedded and SPD data
formats skip cropping, and the CSI-2 left alignment and LVDS alignment are
the same.

With ZWO's `imx462` at 1920×1080, the active crop after §1 is
{0, 13, 1920, 1080}. Its bottom edge, 1093, is within 1080 + 17 = 1097, so
stream-on succeeds with 4 lines to spare. With the public check, 1093 > 1080
fails. **Implementation requirement:** a driver that adds the §1 offset must
also widen this bound by at least the offset; ZWO's widening is 4 columns and
17 lines. (INFERRED that the tolerance exists to absorb the offset; the
values are READ.)

## 5. Other crop and format changes

All READ from `9f9fc6341400…`, in the function named.

**`VIDIOC_S_CROP` (`rkcif_s_crop`).**

- The requested **left and top are ignored**: the crop is always placed at
  0, 0, with the requested width and height. Both the §4 check and the
  stored user crop use that origin.
- Before checking, the driver asks the terminal sensor for CROP_BOUNDS
  again. If the sensor answers, that becomes the stream's sensor crop and
  cropping is enabled. The user crop must then fit within the bounds' width
  and height (message "crop size is bigger than sensor input:…"). Otherwise
  it must fit within the sensor's raw size (message "…sensor raw input:…").
  Neither check has a tolerance.
- The active crop is set to the user crop **as is**. The public driver adds
  the sensor crop's left and top; ZWO's adds neither those nor the §1
  offset. During streaming the dynamic-crop path programs that active crop,
  so a crop changed while streaming starts at line 0, not 13, until the next
  sync (INFERRED from `rkcif_dynamic_crop`, which is unchanged).
- Return value: if the CROP_BOUNDS query fails or the sensor lacks
  `get_selection`, the crop is still applied but the call returns that error
  (`-ENOIOCTLCMD` when the op is missing). Otherwise 0, or `-EINVAL` from a
  failed check.

**`VIDIOC_G_CROP` and `VIDIOC_G_SELECTION` with target CROP
(`rkcif_g_crop`, `rkcif_g_selection`).**

- When a sensor crop is recorded, both return the **sensor crop**, not the
  active crop. With ZWO's `imx462` that is 0, 0 and the mode size, so the
  13-line offset is never reported to user space.
- G_CROP returns the active crop when no sensor crop is recorded. G_SELECTION
  returns 0, 0 and the format size when no crop of either kind is recorded.
- G_SELECTION CROP_BOUNDS is unchanged.

**`VIDIOC_S_FMT` and `VIDIOC_TRY_FMT` (`rkcif_set_fmt`).**

- After reading the sensor's current format, the driver sends a `set_fmt` to
  the terminal sensor:
  - which = ACTIVE, pad = the stream's index;
  - width and height = the requested size;
  - the code field set to the requested **V4L2 pixel-format fourcc** (not a
    media-bus code).
- This happens on TRY_FMT too, and when the default formats are set at probe
  (pads 0–3).
- If the sensor has no `set_fmt` or it fails, the driver logs
  ">>> sensor fmt invalid." (warning) and continues.
- The size clamp and the raw sensor size still use the format read
  **before** that call, as in the public driver. The crop sync that follows
  sees the sensor's CROP_BOUNDS after it.

**LVDS sub-device `set_selection` (`rkcif_lvds_sd_set_selection`).** When the
sensor lacks `set_selection` or returns `-ENOIOCTLCMD`, ZWO's returns 0
(public: the error). With no sensor it returns `-ENODEV`. Not on the S50's
MIPI path.

## Unchanged (checked)

Module parameters, sysfs and procfs entries, the `compact_test` attribute
written by `rc.local`, the media and V4L2 node layout, and `.modinfo`
(READ: symbols and strings; OBSERVED parameters, see
[observations](observations-2026-12.md#module-parameters)).

## Consumers

- `zwoair_imager` sets the region of interest through V4L2 selection on the
  capture node or sensor subdev (READ, strings: `/dev/v4l-subdev%d`).
- `librkaiq` and `rkisp` use the stream through the standard Rockchip paths;
  not re-analysed.

## Model variants

The S30 and `S50N` share a different ZWO build (`684d5363…`), and the `S30P`
folder of the 32-bit packages up to v3.3.1 has its own (`e70012ac…`). Neither is compared here (READ,
`drivers_index.json`).

## Version history

The ZWO build is byte-identical across v2.6.1–v3.5.0 and matches the unit's
stock module (READ, sha256 index).

## Open questions

- **The 44 size differences, crop/format/size pass** (READ, `9f9fc6341400…`,
  against the public reference build). Each function read, with its size
  change in bytes:
  - **changed:**
    - `rkcif_s_selection` (+304): §2;
    - `rkcif_s_crop` (+192): §5;
    - `rkcif_sync_crop_info` (+136): §1;
    - `rkcif_set_fmt` (+132): §5;
    - `rkcif_sanity_check_fmt` (+16): §4;
    - `rkcif_g_crop` (+12): §5;
    - `rkcif_g_selection` (−4): §5;
    - `rkcif_lvds_sd_set_selection` (+16): §5.
  - **No behavioural change found:**
    - `rkcif_dynamic_crop` (+20): the public width helper is inlined;
    - `get_input_fmt` (−8);
    - `rkcif_csi_channel_init` (−12): crop and virtual-width set-up;
    - `rkcif_stream_start` (+28): DVP crop set-up;
    - `rkcif_set_default_fmt` (+4): CROP_BOUNDS-sized defaults;
    - `rkcif_update_sensor_info` (+8);
    - `rkcif_queue_setup` (−8).
  - **Not examined (outside crop/format scope):**
    - `rkcif_reset_work` (§3 covers its known change);
    - `rkcif_update_stream`, `rkcif_irq_pingpong`, `rkcif_proc_show`;
    - the `csi2_*` functions, the register and GRF helpers;
    - the remaining reset, monitor, luma and buffer functions.
- Whether ZWO's built-in CSI D-PHY driver implements `set_selection`. This
  decides the return value of S_SELECTION on the video node (§2).
- Whether `zwoair_imager` sets the region of interest on the video node or on
  the sensor subdev.
- Whether ZWO's tree predates the public quick-stream code, or removed it
  deliberately.
