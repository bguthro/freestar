# The imager's camera data path (static half)

OBSERVED on the unit 2026-12-09 (Freestar boot, read-only `/sys` and `/dev`); READ from the firmware v3.5.0 imager strings (sha256 beginning
`00134ab9fc29296b`) and from `docs/specs/drivers/imx462-zwo-delta.md`. **The 60-second `strace` window was not run** (it needs the owner).

## Question

What does a replacement imager have to read from the kernel to get camera frames, in what format and at what rate, which parts of that
path are already open, and which are vendor code the replacement would have to avoid or reimplement?

## Devices and nodes

OBSERVED (`/sys/class/video4linux`, `/sys/class/media`). Sub-devices: `m00_f_imx462 5-001a` (the sensor, I2C bus 5), `rockchip-mipi-dphy-rx`,
`rkcif_mipi_lvds` and `rkcif-lvds-subdev` (capture interface), `rkisp-isp-subdev`, `rkisp-csi-subdev`, `rkispp-subdev` (ISP and post-ISP).
Video nodes: `video0`..`video2` `stream_cif_mipi_id0..2` (raw capture from the interface), `video10`..`video13` `rkisp_rawwr3`,
`rkisp_rawrd0_m`, `rkisp_rawrd1_l`, `rkisp_rawrd2_s` (ISP raw write and read), `video14` `rkisp-statistics`, `video15` `rkisp-input-params`,
`video16` `rkisp-mipi-luma`, `video17`..`video23` `rkispp_input_image`, `rkispp_m_bypass`, `rkispp_scale0..2`, `rkispp_iqtool`,
`rkispp_input_params`. Also `/dev/media*` (several), `/dev/rga` and `/dev/dri`. The imager opens `/dev/media%d` (anatomy).

## Capture setup

INFERRED. The topology is the stock Rockchip RV1126 one: sensor to MIPI/LVDS receiver to the capture interface (`rkcif`), which can feed
raw frames directly (`stream_cif_mipi_id*`) or go through the ISP (`rkisp` then `rkispp` scalers). The imager links `librkaiq` (the vendor
auto-exposure, white-balance and ISP tuning daemon library), `libmedia-ctl`, `librockchip_mpp` and `libeasymedia`, so it very likely builds
the pipeline through the vendor media-controller helpers and sets ISP parameters through RKAIQ. Which nodes it actually streams from, and
the buffer type and count, are not known until the trace.

## Frame formats and sizes

READ (driver spec). The sensor driver exposes a **12-bit linear mode at 1920×1080, 30 fps** (mode 0) and 10-bit HDR×2 modes, LVDS only (the
MIPI modes are removed); the format is chosen by the fourcc in `set_fmt`. Raw frames are therefore 12-bit Bayer at 1920×1080 before any ISP.
INFERRED: the stacker works on raw frames (strings show raw capture `Capture_Raw_`, dark and flat libraries).

## Rates and timing

READ: 30 fps maximum in the 12-bit mode. Exposure times, frame skipping and the rolling of the live view are not known.

## Exposure, gain and control path

READ (imager strings): exposure and gain go through the **ISP library** (`SAMPLE_COMM_ISP_SET_ManExpManGain`, `isp_gain`, `isp_exp_ms`,
`set_isp_fps`, `isp_range_exp_us`), the imager's own settings are under `setting2/imager/capture_image` and `capture_simulate`.
INFERRED: this means exposure control is not a direct sensor-subdevice call in the stock imager; a replacement that avoids the vendor RKAIQ
library must set sensor exposure and gain itself through the sensor sub-device controls and bypass the ISP's 3A.

## What the open drivers already provide

READ (`open-drivers.md`, driver specs): open `imx462` (the sensor driver with ZWO's LVDS 12-bit mode) and `video_rkcif` (the capture
interface), tested at boot only; unload hangs the unit. Not open: `video_rkisp` and `video_rkispp` (the ISP), `librkaiq`, `librockchip_mpp`.
So raw capture through `rkcif` is open end to end; anything through the ISP is vendor.

## Trace window

Not run. Needs: the owner approves a window; scope indoors and parked; at most 60 seconds of `strace -f -tt -e trace=ioctl,openat,mmap,read,write`
attached to `zwoair_imager` around one `iscope_start_view` and `iscope_stop_view`; raw output stays in the session scratchpad; stop at any
stalled socket or dropped frames. Questions it answers: which video nodes and pixel formats, the buffer count, whether the imager calls
`VIDIOC_S_CTRL` on the sensor, and the frame rate it asks for.

## Evidence

OBSERVED: sysfs names above. READ: driver spec and imager strings. INFERRED: everything about topology choices and the exposure path.

## Still unknown

Which of the nodes the imager streams from and in what pixel format; whether the stock imager bypasses the ISP for stacking frames; the
real frame rate and buffer handling; whether sensor controls can be driven directly without RKAIQ on this driver (spec `imx462` shows the
control surface); how the live view and the 4801 JPEG get their frames.
