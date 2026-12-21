# Seestar S50 IMX462 Camera Access Specification

Consolidated reference for controlling the Seestar S50's built-in IMX462 camera
**without any ZWO program, library, or network API** — talking only to the Linux
kernel. Also documents the higher-level vendor APIs (TCP/BLE/serial) for
reference.

**Tested on:** Seestar S50, firmware **4.27** (build 2427, app 2.4.0, vendor
binaries 2025-03-14), Rockchip RV1126, kernel 4.19.111 armv7l, Raspbian 10
(buster) armhf, Python 3.7. Sensor driver `imx462.ko` 00.01.09.

Observed by reading the sensor over I2C and tracing the vendor app with the
camera idle or streaming. **No ZWO binary was disassembled**, only symbol names
and strings were listed. Confidence is marked where it matters:
[seen] observed on the scope, [old log] from Matt's Jan 2024 logs (driver
00.01.06), [inferred].

Source documents in this project: `FINDINGS.md` (platform survey),
`STARTUP.md` (full startup register table), `REGISTERS.md` (exposure/gain
registers), `EXPOSURE_RUN.md`, `VIEW_STACK_TRACE.md`, `MOTION.md`,
`SEESTAR_ALP_COMPARISON.md`, `COMMAND_INVENTORY.md` (335 JSON commands),
`BLUETOOTH.md`, `README.md` (the `seestar_capture.py` proof of concept).

---

## 1. Hardware layout

- **Board:** Rockchip RV1126, "ZWO SeeStar Board V0.1", 4x Cortex-A7. No ZWO USB
  device is present; the camera is on-board, not USB.
- **Sensor:** Sony IMX462 on **I2C bus 5, address 0x1a**. Controller `ff540000`.
  An unused `imx385` node shares the address (no driver bound).
- **Pixel link:** [seen via reg 0x3046=0xe1] 12-bit over **4-channel sub-LVDS**
  (not MIPI CSI-2). Endpoint bus-type CCP2; Rockchip `rkcif-lvds-subdev`.
- **Sensor GPIOs** (gpio2 global numbers): xvs 71, pwdn 76, master 79, reset 80,
  power 90; id0/id1 at 66/67.
- **Clocks:** 37.125 MHz input (reg 0x3444 = 0x2520). HMAX 4400 / 148.5 MHz =
  **29.63 µs line time** (reg 0x301c).
- **Temperature:** a separate chip on **I2C bus 5, address 0x48**
  (`i2cget -f -y 5 0x48 0x0 w`, byte-swap, x 0.0625 = °C). Not from the IMX462.
- **Motion hardware (not on I2C):** mount over serial `/dev/ttyS3`; focuser via
  ZWO `eaf` kernel module (`/dev/eaf-misc`). On I2C: ak09915 compass, mpu6500 /
  icm42688 IMU, bq25890 charger, rk809 PMIC.

## 2. Media pipeline

```
media0 rkcif: m00_f_imx462 (/dev/v4l-subdev2)
  -> rockchip-mipi-dphy-rx -> rkcif-lvds-subdev -> /dev/video0..3
media1 rkisp, media2 rkispp: ISP / YUV post-processing
```

- **Raw frames:** `/dev/video1` (stream_cif_mipi_id1), **SRGGB12, 1920x1080, 30 fps**.
- **Sensor controls:** `/dev/v4l-subdev2`.
- Stay on the **raw** path (`/dev/video1`). Rockchip's image-tuning library
  (`librkaiq`) is closed; the raw path needs none of it.

---

## 3. Vendor-free capture (the clean path)

This is everything a Python or Rust driver needs. No ZWO code is involved.

### 3.1 Frame capture — V4L2 on `/dev/video1`

Standard V4L2 streaming, exactly as the vendor app does it:

1. `VIDIOC_G_SELECTION`
2. `VIDIOC_REQBUFS` — 3 buffers, mmap
3. `VIDIOC_QUERYBUF` x3, `mmap` each
4. `VIDIOC_QBUF` x3
5. `VIDIOC_STREAMON`
6. `VIDIOC_DQBUF` — take the frame(s); first buffer may be discarded, keep the second
7. `VIDIOC_STREAMOFF`
8. `VIDIOC_REQBUFS` 0

**Frame format:** 1920x1080, 16-bit container, **12-bit data shifted left by 4**
(99.8% of values are multiples of 16). Bayer order **RGGB** (GRBG in the app's
saved orientation). **Black level ~30** (reg 0x300a = 30; the app also writes an
offset of 30 to `cam_s_off` at open).

### 3.2 Exposure and gain — two routes

Both end at the same sensor registers (sensor in standby; nothing about exposure
or gain changes at frame time).

**Route 1 — V4L2 sub-device controls** (`/dev/v4l-subdev2`), what the app uses:
- `EXPOSURE` in lines, `ANALOGUE_GAIN` 0..240, plus a private ioctl
  (`'V'` 0xc6) that toggles **high conversion gain**.

**Route 2 — direct I2C register writes**, what a from-scratch driver uses:

| Quantity | Register(s) | Formula |
|---|---|---|
| Exposure lines | — | `lines = floor(exposure_us / 30)` |
| VMAX | 0x3018–0x301a (LE) | `VMAX = max(1125, lines + 2)` |
| SHS1 | 0x3020–0x3022 (LE) | `SHS1 = VMAX - lines - 1` |
| Analogue gain | GAIN 0x3014 | `0.3 dB` per step (e.g. 40 = 12 dB) |
| High conversion gain | bit 4 of 0x3009 | on at API gain ≥ 80 (exact threshold 0–80 untested) |

Worked examples ([seen]):

| API exposure | lines | VMAX | SHS1 |
|---|---|---|---|
| 10000 µs | 333 | 1125 | 791 |
| 500000 µs | 16666 | 16668 | 1 |
| 2000000 µs | 66666 | 66668 | 1 |

API gain mapping: below 80, sensor GAIN = API ÷ 3 (floor); at 80, HCG turns on
and GAIN restarts, following (API − 80) ÷ 3.

### 3.3 Exposure modes

- **Master mode** (self-timed): short exposures. `XMSTA` (0x3002) driven low to
  start.
- **Slave mode:** exposures over ~3 s. VTS set small (e.g. 1080), SHS1 ≈ 2; the
  SoC supplies line sync (PWM) and frame sync (xvs) [inferred]. Exact threshold
  between 3 s and 4.5 s not pinned down.
- **Accuracy note:** the vendor stack runs ~1.2% short on short exposures and
  ~3.3% short on long ones, because the board file uses a 29.0 µs line time while
  the real one is 29.63 µs. A from-scratch driver using 29.63 µs avoids this.

### 3.4 Start / stop

- **Start:** `STANDBY` (0x3000) 1→0, then `XMSTA` (0x3002) 1→0. Master mode also
  sets 0x304b = 0x0a (sync outputs on). In slave mode XMSTA is left to the host.
- **Stop:** both registers back to 1.
- 0x3017, 0x3072, 0x3073 change while streaming — likely status, unidentified.

---

## 4. Full sensor startup sequence

At every stream start the sensor returns to chip defaults (power cycle or reset),
then the vendor driver writes its setup table in standby, releases STANDBY, waits
~35 ms, then releases XMSTA. A from-scratch driver that writes the table below
after reset reaches the same state.

**Order:** (1) reset to defaults → (2) wait ~35 ms → (3) setup table from 0x3007
→ (4) window size (0x303e, 0x3042) → (5) exposure (SHS1 0x3020, VMAX 0x3018),
gain, HCG bit → (6) 0x304b = 0x0a (master only) → (7) STANDBY 0x3000 = 0 →
(8) wait ~35 ms → (9) XMSTA 0x3002 = 0.

### Registers that differ from chip default (0x3000–0x34ff, exposure 0.5 s, gain 0)

The full table is in `STARTUP.md`. Key fixed-setup registers (from `REGISTERS.md`):

| Register | Value | Meaning |
|---|---|---|
| 0x3005 | 0x01 | 12-bit ADC |
| 0x3007 | 0x40 | window-crop mode, no flip |
| 0x3009 | 0x02 | 30 fps setting (bit 4 = HCG) |
| 0x300a | 30 | black level |
| 0x301c | 4400 | HMAX (→ 29.63 µs line) |
| 0x303e / 0x3042 | 1080 / 1920 | window height / width |
| 0x3046 | 0xe1 | 4-channel LVDS, 12-bit |
| 0x305c–0x305f | 18 00 20 01 | clock setup |
| 0x3444 | 0x2520 | 37.125 MHz input clock |

Register names follow mainline Linux `imx290.c`; the IMX462 shares this map.

**Limits:** registers equal to their default can't be observed this way (and make
no difference after reset); write order is known only to a few ms; the supply /
clock / reset pin power-up is not covered; range outside 0x3000–0x34ff not read.

---

## 5. Higher-level vendor APIs (optional, still vendor-dependent)

Not needed for the clean path, but useful for interop and for driving the mount.

### 5.1 JSON-RPC over TCP
- **Port 4700** (imager) and **4400** (guider). 335 commands inventoried in
  `COMMAND_INVENTORY.md`.
- Request shape: `{"id":1,"method":"<name>","params":[...]}` over a raw socket
  (e.g. `echo '...' | nc localhost 4700`). Most read-only `get_*` return data;
  many need `"params":[]` present or the imager can abort (watchdog restarts it).
- **Port 4800:** raw preview frames (80-byte header: size, id, width, height;
  then 16-bit data). **Port 4554:** RTSP.
- **Dangerous methods exist** (e.g. `format_emmc`, `pi_shutdown`) — never send.
  `set_*` methods change device state.

### 5.2 Mount — LX200-style serial on `/dev/ttyS3`
Short ASCII commands ending in `#`, via `zwoair_guider`:

| Command | Reply | Meaning |
|---|---|---|
| `:GA#` | `-43*57:01#` | altitude |
| `:GZ#` | `000*00:00#` | azimuth |
| `:GR#` / `:GD#` | | RA / Dec |
| `:GU#` | `nNHG...#` | status |
| `:Rvd`/`:Rvr` | | slew speed (+1) |
| `:MTn/s/e/w03#` | | timed move (last digits = seconds) |
| `:Q#` / `:Qe#` / `:Qn#` | | stop |
| `:hC#` | | park |

High-level motion via port 4700: `scope_move_to_horizon`, `scope_speed_move`
(`{speed, angle, dur_sec}`; angle = direction), `scope_goto [ra_h, dec_deg]`,
`scope_park`. Mount is in equatorial mode (angle 0/180 = RA axis, 90/270 = Dec).
`scope_goto` was refused (error 207, needs a sync first; not forced).

### 5.3 Bluetooth (BLE)
- Broadcom **BSA** stack (not BlueZ), so `bluetoothctl`/`hcitool` see no
  controller. `bsa_server` owns the radio over UART; `air_ble` is the app.
- `air_ble` runs a **GATT server that bridges BLE straight into the port-4700
  JSON API** (shells out to `nc localhost 4700`). Its strings include passkey
  and authorization handling, but on fw 4.27 an unbonded BlueZ central
  connected and wrote to it with no pairing or passkey prompt (2026-12-11);
  `air_ble`'s own app-level check then refused ordinary methods ("illegal
  access"). Not tested on fw 7.x.
- A **firmware-delivery path over BLE** exists, gated by a single SHA-1 RSA
  signature check (`openssl dgst -verify my_public.pem`). Details in
  `BLUETOOTH.md`.

---

## 6. Reference implementation

`seestar_capture.py` (+ `README.md`) is a working proof of concept: one IMX462
frame via V4L2 + I2C/sub-device, no ZWO stack, saved as FITS + PNG. It stops the
vendor app cleanly (freezes `zwoair_daemon.s`, asks `zwoair_imager` to exit),
captures, restarts it, and makes no persistent change. Modes: `--control driver`
(sub-device controls) and `--control i2c` (direct registers, the from-scratch
path). Needs only Python 3.7, numpy, Pillow, all present on stock firmware.

---

## 7. Open items

- HCG switch point and gain steps between API 0 and 80.
- Exact exposure threshold where the driver leaves master mode (3 s–4.5 s).
- Sensor power-up register *order* (dumps show end state, not sequence) and the
  supply/clock/reset pin sequence.
- Gain 80→200 raised hot pixels ~2.9x vs the expected 4x (measurement vs setting
  unclear; few usable pixels).
- `exp_ms` (stack/continuous) path to the sensor for path B not yet traced.
- Day modes use `isp_exp_ms` (30–1000000 µs) and `ae_bri_percent`.
- IMX662 and GC208 (S30) not yet surveyed; the GC208 is likely GalaxyCore GC2083
  (unconfirmed until its chip ID is read).
