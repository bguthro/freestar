# Observed driver interfaces: S50, firmware 7.75

All facts here are **OBSERVED 2026-12-02** on one S50 (firmware 7.75, app
3.2.0, stock kernel `4.19.111 (jerry@ubuntu) #2 SMP PREEMPT Thu Aug 31 2023`),
idle, with the stock daemons running and no session active. Only read-only
commands were used. Device-tree facts come from the live `/sys/firmware/fdt`,
which matches the DTB in the stock `boot.img` except for `/memory`,
`/chosen/bootargs` and the board serial number (filled in by U-Boot).

GPIO names: `GPIOb_Xn` = bank b, group X (A–D), pin n. The Linux GPIO number
is 32 × b + 8 × (X − A) + n.
"dir, level" columns are from `/sys/kernel/debug/gpio` at idle. The level is
the raw line level, before any active-low inversion.

## Module loading

`/etc/rc.local` (before the daemons start):

1. `insmod …/kernel/fs/exfat/exfat.ko`
2. `insmod …/kernel/drivers/misc/pwm_gpio.ko`
3. `insmod …/kernel/drivers/misc/eaf.ko`
4. `insmod …/kernel/drivers/misc/pwrled_gpio.ko`
5. `insmod …/isp/video_rkisp.ko`, then `…/ispp/video_rkispp.ko`
6. `sleep 3`, then `echo 1` to `/sys/module/video_rkcif/parameters/clr_unready_dev`
   and to `/sys/module/video_rkisp/parameters/clr_unready_dev`, and
   `echo 1 1 1 0 > /sys/devices/platform/rkcif_mipi_lvds/compact_test`.
7. Later: `sudo -u pi /home/pi/ASIAIR/asiair.sh`, which starts the daemons.

No parameters are passed to the ZWO modules. `imx462` and `video_rkcif` are
not in `rc.local`. They load automatically from `modules.alias` (`of:…Csony,imx462`,
`of:…Crockchip,rkcif-sditf`).

## Module parameters

| module | parameters |
|---|---|
| `eaf` | none (`/sys/module/eaf` has no `parameters/`) |
| `pwm_gpio` | none |
| `pwrled_gpio` | none |
| `imx462` | none |
| `video_rkcif` | `debug=0`, `debug_csi2=0`, `version=v00.01.0a`, `clr_unready_dev` (root-only) |

## Device nodes

| node | type | major:minor | mode | held open by |
|---|---|---|---|---|
| `/dev/eaf-misc` | misc | 10:55 | `crw-rw-rw-` root:root | `zwoair_imager` |
| `/dev/pwm-gpio-misc` | misc | 10:56 | `crw-rw-rw-` root:root | `zwoair_imager` (three descriptors), `air_ble` |
| `/dev/pwrled-misc` | misc | 10:54 | `crw-rw-rw-` root:root | nobody (while idle) |

The `zwoair_file_server` process (started through `sudo`) also shows the
`eaf-misc` and `pwm-gpio-misc` descriptors, with the same descriptor numbers as
`zwoair_imager`. It inherits them from the process that launched it; it is
not a separate consumer.

No beeper device exists on 7.75: no `zwo-beeper` module, no beeper DT node.

`/sys/class/leds`: one LED, `airmini_activity` (`gpio-leds`, trigger
`activity`, `max_brightness` 255).

## Device-tree nodes

### `eaf` (`compatible = "zwo,eaf"`)

13 `gpios`, all on bank 3, all active-high, plus `pinctrl-0` for the same pins.
Direction and level are as seen at idle:

| index | pin | Linux GPIO | dir, level |
|---|---|---|---|
| 0 | GPIO3_A4 | 100 | in, lo |
| 1 | GPIO3_A5 | 101 | in, lo |
| 2 | GPIO3_A6 | 102 | out, lo |
| 3 | GPIO3_A7 | 103 | out, lo |
| 4 | GPIO3_B0 | 104 | out, lo |
| 5 | GPIO3_B1 | 105 | out, lo |
| 6 | GPIO3_B2 | 106 | out, lo |
| 7 | GPIO3_B3 | 107 | out, lo |
| 8 | GPIO3_B4 | 108 | in, hi |
| 9 | GPIO3_C0 | 112 | out, hi |
| 10 | GPIO3_C1 | 113 | out, hi |
| 11 | GPIO3_C2 | 114 | out, lo |
| 12 | GPIO3_C3 | 115 | out, hi |

No other properties (no timing or limit properties).

### `seestar-gpios` (`compatible = "pwm-gpio"`, driver `pwm_gpio`)

14 `gpios`, plus `pinctrl-0` for the same pins:

| index | pin | flags | Linux GPIO | dir, level |
|---|---|---|---|---|
| 0 | GPIO3_B5 | active-high | 109 | in, hi |
| 1 | GPIO3_B6 | active-high | 110 | out, hi |
| 2 | GPIO3_B7 | active-high | 111 | out, hi |
| 3 | GPIO3_C4 | active-high | 116 | out, hi |
| 4 | GPIO3_C5 | active-high | 117 | out, hi |
| 5 | GPIO2_C2 | active-low | 82 | in, lo |
| 6 | GPIO2_C3 | active-high | 83 | in, hi |
| 7 | GPIO2_C4 | active-high | 84 | out, hi |
| 8 | GPIO2_B0 | active-high | 72 | out, lo |
| 9 | GPIO2_B1 | active-high | 73 | out, lo |
| 10 | GPIO3_A0 | active-high | 96 | in, hi |
| 11 | GPIO2_B6 | active-low | 78 | out, lo |
| 12 | GPIO2_B2 | active-low | 74 | out, hi |
| 13 | GPIO2_D0 | active-low | 88 | out, lo |

What each line drives is established in the `pwm_gpio` spec.

### `pwrkeyled` (`compatible = "zwo,pwrkeyled"`, driver `pwrled_gpio`)

| index | pin | flags | Linux GPIO | dir, level |
|---|---|---|---|---|
| 0 | GPIO2_C5 | active-high | 85 | out, lo |
| 1 | GPIO2_C6 | active-high | 86 | out, hi |
| 2 | GPIO2_C7 | active-low | 87 | out, lo |

### `leds` (`gpio-leds`)

`activity`: label `airmini_activity`, GPIO0_A4 (Linux 4), active-low, default
trigger `activity`, `default-state = "off"`.

### `imx462@1a` (on `i2c@ff540000`, 400 kHz)

- `compatible = "sony,imx462"`, `reg = <0x1a>`.
- Clock `xvclk` at 37,125,000 Hz (`clock-frequency = <0x2367b88>`).
- `pwms = <&pwm@ff440010 0 29000 1>`: a 29,000 ns period, inverted. At idle the
  PWM debugfs shows it requested by `imx462` with a period of 29,625 ns, a duty
  of 83 ns and inverse polarity.
- Supplies: `vdddo-supply`, `vdda-supply`, `vddd-supply`.
- GPIOs (all bank 2, active-high):
  - `xvs-gpios` GPIO2_A7 (71), out hi;
  - `master-gpios` GPIO2_B7 (79), out lo;
  - `reset-gpios` GPIO2_C0 (80), out hi;
  - `pwdn-gpios` GPIO2_B4 (76), out hi;
  - `id0-gpios` GPIO2_A2 (66) and `id1-gpios` GPIO2_A3 (67), not requested
    at idle;
  - `power-gpios` GPIO2_D2 (90), out hi.
- Rockchip module properties:
  - `rockchip,camera-module-index = <0>`;
  - `rockchip,camera-module-facing = "front"`;
  - `rockchip,camera-module-name = "CMK-OT1234-FV0"`;
  - `rockchip,camera-module-lens-name = "M00-2MP-F00"`.
- Pinctrl `rockchip,camera_default`.
- Endpoint: `bus-type = <3>`, `data-lanes = <4>`, `link-frequencies` =
  445,500,000 / 222,750,000 / 111,375,000 Hz.

### `cam_ircut` (`rockchip,ircut`)

`status = "disabled"`. `ircut-open-gpios` GPIO2_A7 (shared with the
`imx462` XVS line) and `ircut-close-gpios` GPIO2_A6.
`rockchip,camera-module-index = <1>`.

## PWM controllers

| chip | controller | channel state at idle |
|---|---|---|
| `pwmchip0` | `ff430020.pwm` | unrequested, period 0 |
| `pwmchip1` | `ff430030.pwm` | unrequested, period 0 |
| `pwmchip2` | `ff440010.pwm` | requested by `imx462` (above) |

None is exported through sysfs.
