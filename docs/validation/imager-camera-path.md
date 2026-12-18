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

**First run 2026-12-10, owner-approved; did not reach the camera.** Scope indoors and parked, unit on Freestar (Debian 13, kernel 4.19.111).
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

**Second run, 2026-12-10 08:40, with a verified client: captured the live-view pipeline.** Same strace (adding `close`), 4700 client doing
`get_verify_str` and `verify_client` with the compatibility key. The imager (firmware 10.03, `firmware_ver_int` 3003) answered with a
`key_envelope` (RSA-OAEP-SHA256-wrapped AES-128-GCM key, HKDF-SHA256, message format `rpc1`), and every later request had to be sent
encrypted as `rpc1:` lines (seestar_alp's `device/rpc_crypto.py` does this); a plaintext request after verification resets the connection.
`iscope_start_view {"mode":"scenery"}` then `iscope_stop_view` 16 s later both returned 0, `test_connection` answered every 5 s throughout,
no stall. Afterwards the imager was restarted (`kill -TERM`; the supervisor relaunched it in seconds) and magnetometer data resumed. The
restart made the imager try a crash-report upload, which failed (`smbclient not found`), so nothing left the unit.

OBSERVED pipeline (node names from sysfs):

| step | node | calls | format and buffers |
|---|---|---|---|
| sensor | `v4l-subdev2` `m00_f_imx462 5-001a` | `VIDIOC_S_CTRL` x110: `EXPOSURE` 96 to 3375 lines, `ANALOGUE_GAIN` 3 to 133, `VBLANK` 45 to 2297, `HFLIP` and `VFLIP` 0 once; `QUERYCTRL`, `SUBDEV_G_FMT`, `G_FRAME_INTERVAL`; three private ioctls (`'V'` 0xc6, 0xc8, 0xc9, the Rockchip module ioctls) | auto-exposure was running: a write set (exposure, gain, vblank) about every 4 frames |
| LVDS receiver | `v4l-subdev3` `rkcif-lvds-subdev` | `'V'` 0xc0 write, once per frame | |
| raw capture | `video0` `stream_cif_mipi_id0` (and a CIF capture node opened at start-up, fd 16: `S_SELECTION`, `S_CROP` 0,0,1920,1080, `S_FMT`) | `REQBUFS` 4 MMAP, `EXPBUF`, `QBUF`/`DQBUF` | **SRGGB12, 1920x1080**, multiplanar capture |
| ISP read-back | `video12` `rkisp_rawrd2_s` (`video11` `rawrd0_m` and `video13` `rawrd1_l` set up too) | `REQBUFS` 4 **DMABUF**, output | SRGGB12 1920x1080: CIF buffers handed to the ISP by dma-buf, no copy |
| ISP 3A in/out | `video15` `rkisp-input-params`, `video14` `rkisp-statistics`, `video4` `rkcif-mipi-luma` | 4 MMAP each, one per frame | metadata queues for RKAIQ |
| ISP subdevs | `v4l-subdev4` `rkisp-isp-subdev`, `v4l-subdev0` `rkispp-subdev` | `SUBDEV_S_FMT` | |
| post-processor | `video23` `rkispp_input_params`, `video24` `rkispp-stats` | 4 MMAP each; `DQEVENT` per frame | |
| output | `video19` `rkispp_scale0` | `REQBUFS` 4 MMAP | **NV12 1920x1080**, one plane, 3,110,400 bytes |
| encoder | `/dev/mpp_service` | about one call per frame (strace names them `V4L2_SUBDEV_IR_TX_NOTIFY`, a number clash) | hardware H.264/H.265 for the live stream |
| media graph | `/dev/media1`, `/dev/media2` | `MEDIA_IOC_ENUM_ENTITIES` / `ENUM_LINKS` | topology walk at start; no `SETUP_LINK` seen |

`video6` `rkisp_selfpath` was opened but not used. Rate: 154 frames in 13.3 s on `video0`, `video12` and `video19` alike, about **11.6 fps**
in a dark room (the vertical blanking stretched to 2297 lines by auto-exposure). Stop order: `STREAMOFF` and `REQBUFS 0` on every queue,
encoder first. Every buffer queue has **4** buffers (this answers the anatomy's open V4L2 buffer count).

For a replacement: the live-view path is sensor, CIF raw SRGGB12, dma-buf into the ISP, ISP post-processor NV12, MPP encode. Exposure and
gain are plain V4L2 controls on the sensor subdev, so manual capture can drive `V4L2_CID_EXPOSURE`, `V4L2_CID_ANALOGUE_GAIN` and
`V4L2_CID_VBLANK` directly, and a raw stacking frame can be taken from `video0` without the ISP at all. Scenery view runs RKAIQ
auto-exposure; star modes were not traced.

**Which raw node, unresolved.** This trace saw frames on `video0` (`stream_cif_mipi_id0`). The 2026-12-03 notes in
`kernel-source.md` say the imager held `/dev/video1` (`stream_cif_mipi_id1`). `docs/CAMERA_SPEC.md` (firmware 4.27) says the
stock app streams from `video1` with 3 buffers, against 4 here. `video0` and `video1` are separate CIF channels (OBSERVED
2026-12-10). The CIF node opened at start-up as fd 16 may be `video1`. Settling it takes one short trace with names, in an
owner-approved window. **Settled 2026-12-13:** fd 16 is `/dev/video1` (see the last section). **Update 2026-12-11:** Freestar's own capture streams from both `video0` and `video1`, with 3 buffers, so stage 3 does
not need the answer (`docs/validation/camera-on-unit.md`); the driver was in compact memory mode (stride 3072), not the 16-bit words of the
4.27 spec.

Questions still unanswered: star-mode capture (manual exposure, long frames, whether the ISP is bypassed); the fd 16 node's name; the
private module ioctls' payloads.

## Evidence

OBSERVED: sysfs names above; both trace runs (idle, then scenery live view). READ: driver spec and imager strings. INFERRED: everything about topology choices and the exposure path.

## Still unknown

Which of the nodes the imager streams from and in what pixel format; whether the stock imager bypasses the ISP for stacking frames; the
real frame rate and buffer handling; whether sensor controls can be driven directly without RKAIQ on this driver (spec `imx462` shows the
control surface); how the live view and the 4801 JPEG get their frames.

## Star-mode trace, indoors, arm closed, wheel closed (2026-12-13, owner-approved)

Third run. Same `strace` as before, adding `-v` (full structs), attached to `zwoair_imager` for 60 s while a verified loopback client ran
`iscope_start_view {"mode":"star"}` (500 ms continuous) and then `iscope_start_stack` (10 s sub-frames). The arm stayed closed and the mount
never moved (polled every 3 s). To keep the run from moving hardware, stock's `auto_af`, `stack_dither.enable` and `auto_3ppa_calib` were set
false for the window and restored afterwards (read back); the filter wheel was closed and reopened. The imager was restarted through
`freestar-stock-world` afterwards, and `sendSensorData` lines came back. No image files were written and no files remain on the unit.
Raw trace: session scratchpad only.

OBSERVED:

1. **fd 16 is `/dev/video1`** (`stream_cif_mipi_id1`), fd 17 is the sensor subdev `/dev/v4l-subdev2`. This settles "which raw node": the imager
   streams from `video1` only. `video0` is never touched in star mode. Other open nodes: `rga`, `dri/card0`, `pwm-gpio-misc` (twice),
   `eaf-misc`, `i2c-0`, `iio:device1`, `input/event0`.
2. **Buffers:** `REQBUFS` count 3, `V4L2_MEMORY_MMAP`, `VIDEO_CAPTURE_MPLANE`, one plane per buffer. Each stream cycle is `REQBUFS 3`, `QBUF` x3,
   `STREAMON`; teardown is `STREAMOFF`, `REQBUFS 0`. `G_SELECTION` on `video1` before each `STREAMON` (a crop query).
3. **Controls, all on the sensor subdev (fd 17), as `S_CTRL`:** `ANALOGUE_GAIN` was written as 0 each time (the unit's gain setting was left alone;
   0 is what stock sent with the wheel closed). `EXPOSURE` values seen: 1 then 16666 at view start, 70500 and then 333333 at stack start. Before each
   gain write there is one private ioctl `'V'` 0xc6 with a 4-byte write on the subdev (the payload is a pointer in strace and is not known). No `'V'`
   0xc8 or 0xc9 appeared. No `VBLANK` write was seen in the window.
4. **View cadence:** 500 ms continuous gave a DQBUF every 0.494 s (median over 32 frames), with `exposure` 16666. So the control value and the frame
   interval are not the same quantity: the frame interval comes from elsewhere (the private ioctl or the sensor driver).
5. **Stack start with no stars stayed in `Initialise`** for the whole 45 s: three cycles of `STREAMON`, one short frame about 0.12 s after
   `STREAMON`, one long frame about 9.7 s later, then `STREAMOFF`. So a 10 s sub-frame is one DQBUF per stream cycle, taken by streaming for
   about 10 s and then stopping the stream. No stacking began: the stack waits in `Initialise` and retries, which is consistent with a failed
   first solve on a dark frame. Steady-state stacking, dither and tracking were therefore NOT traced.
6. **Focuser:** `eaf-misc` was touched only with the read-only `GET_MODE` ioctl (`0x45`, command 1). The position did not change (1563).
7. **PWM:** `pwm-gpio-misc` 'C' ioctls run at about 3 per second, as in the idle trace.

NOT answered: the payload of the private `'V'` 0xc6 ioctl (strace prints a pointer); how a 10 s frame's frame period is set; behaviour of a running
stack (needs stars). These need a clear night.

## Fourth run: stock's stack on stars, 2026-12-17 (owner-approved window)

Stock owning the camera, the arm open on the Double Cluster, `iscope_start_view` with no goto then `iscope_start_stack` (10 s frames). `strace
-f -tt -s 32 -e trace=ioctl,openat,mmap,read,write,close`, attached for 55 s after the first stack frame completed (4 frames fell in the
window). The imager was restarted afterwards and `sendSensorData` lines came back; the binary and trace were removed from the unit.

- **Stock's stack opens with the 3-point alignment moves.** From `iscope_start_stack` to the first frame took 127 s: `MoveByAngle`, `3PPA`
  `move1`, `delay1`, `move2`, `delay2`, a goto and `AutoGoto` (about 67 s), then `AutoFocus` (34 s), `Initialise complete`, `Stack start`.
  (A first attempt after a two-solve goto reached no frame in 400 s and was traced in its waiting state only: the live view's buffer
  cycle and nothing else.)
- **One frame, one stream cycle**, the same as Freestar's `camerad`: `VIDIOC_STREAMOFF`, `REQBUFS` 0, `REQBUFS` 3, `STREAMON`, one `DQBUF` after
  about 9.9 s, `STREAMOFF`; a cycle is about 11.2 s. Node 15 is the capture video node (multi-planar, three mmap buffers).
- **No exposure or gain write in steady state**: there were no `VIDIOC_S_CTRL`/`S_EXT_CTRLS` and no private `'V'` ioctl in the window. The 10 s
  period and the gain are set before it (at `Initialise` or the stack start), so the payload of `'V'` 0xc6 is still unread.
- The other ioctls are not the camera: `'C'` 0x1/0x7 on a descriptor about three times a second (the compass sensor, a small read and write
  pair), and `'u'` 0x30 (no data) on node 34 about eight times a second (the encoder's notify).
- A star-trail alert from stock (530) was seen once in its own stack on the same night, so a tracked 10 s frame is not always round there either.
