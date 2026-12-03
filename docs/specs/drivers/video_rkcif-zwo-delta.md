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

The functional differences are the three items below. Remaining size
differences are **INFERRED** to come from the different compiler and the line
shifts; a function-by-function attribution is **unresolved**.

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

## 2. `VIDIOC_S_SELECTION` forwarded to the terminal sensor and kept as the sensor crop

| | public | ZWO (READ) |
|---|---|---|
| target subdev | the immediate remote subdev | the **terminal** sensor (through any bridge) |
| pad | the remote pad | 0 |
| sensor without `set_selection`, or returning `-ENOIOCTLCMD` | error returned | treated as success |
| other error | returned | logged ("sd %s set selection failed!") and returned |
| on success | copies the result back | copies the result back, **and** stores it as the stream's sensor crop (enables cropping) and as the terminal sensor's current selection |
| debug log (`debug` ≥ 1) | pad, which, target | also the rectangle (width, height, left, top) |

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

- Function-by-function attribution of the 44 size differences: are any
  further behavioural changes hidden there?
- Whether ZWO's tree predates the public quick-stream code, or removed it
  deliberately.
