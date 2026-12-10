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

**Run 2026-12-10, owner-approved; did not reach the camera.** Scope indoors and parked, unit on Freestar (Debian 13, kernel 4.19.111).
Debian trixie's armhf `strace` 6.13 (libc only) was copied to `/tmp` (tmpfs) and attached to `zwoair_imager` with
`-f -tt -s 24 -e trace=ioctl,openat,mmap,read,write`; it ran about 48 seconds and was then stopped; all files were removed from the unit
afterwards, and the raw trace stays in the session scratchpad.

OBSERVED, in order:

1. **4700 requires a verified client.** `iscope_start_view {"mode":"scenery"}` from an unverified LAN client got no reply: the imager logged
   `client_verified error, port=4700` (`preprocessClientAuth`) and closed the connection after 15 s idle (`checkConnection ... 15010 ms`).
   `test_connection` was still answered. So the view never started and the trace holds **no camera activity**: no video node opened, no
   `VIDIOC_*` calls. The earlier stock-stack runs used a verified client; a second trace needs the signed handshake first (the compatibility
   key works on 4040, spec R3 puts 4700 in the same client-auth set).
2. **Attaching strace killed the magnetometer thread.** At the attach instant (08:11:40) the imager logged `[read_thread]epoll wait` then
   `msensor thread exit`, and `sendSensorData` stopped. The thread does not treat `EINTR` from `epoll_wait` as retryable. The compass stays
   dead until the imager restarts. **Any future trace must expect this and restart the imager afterwards** (the supervisor restarts it
   within 2 s of exit).
3. **Idle behaviour** (from the trace, 48 s): about 10 child processes a second (493 dynamic-loader starts: the imager's `popen` shell
   commands such as `arp`, `ifconfig` and `dmesg | grep`); `ioctl` on `/dev/pwm-gpio-misc` (type `'C'`, commands 1 read and 7 write,
   8-byte argument) 167 times each, about 3.5 per second; a 24-byte `read` loop on `/dev/iio:device1` (the IMU); network `SIOCGIF*` queries;
   battery reads of `/sys/class/power_supply/bq25890-charger/temp` failing every second (file absent under Freestar).

Questions still unanswered by a trace: the video nodes and pixel formats in use, the `VIDIOC_REQBUFS` count, sensor `VIDIOC_S_CTRL` use and
the requested frame rate.

## Evidence

OBSERVED: sysfs names above; the trace window results (idle only). READ: driver spec and imager strings. INFERRED: everything about topology choices and the exposure path.

## Still unknown

Which of the nodes the imager streams from and in what pixel format; whether the stock imager bypasses the ISP for stacking frames; the
real frame rate and buffer handling; whether sensor controls can be driven directly without RKAIQ on this driver (spec `imx462` shows the
control surface); how the live view and the 4801 JPEG get their frames.
