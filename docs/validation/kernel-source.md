# Kernel source — Seestar S50

Can we build the S50 kernel and its drivers from source (M2)? What is public,
what ZWO changed, and what has no source at all. Newest results first.

## Current status (updated 2026-12-02)

**A kernel built from public source boots the S50 and runs ZWO's binary
modules and software unchanged.**

- **Base tree:** Firefly `rv1126_rv1109/linux_release_v2.2.5e`
  ([gitlab.com/firefly-linux/kernel](https://gitlab.com/firefly-linux/kernel),
  tagged 2023-07-11), without Firefly's closed `mmc_blk_data` blob. It is kernel
  4.19.111 and carries the exact `rkcif` version the scope runs. ZWO's own base
  was most likely Rockchip's RV1126 SDK kernel, which Firefly's tree mirrors.
- **Boot probe:** outcome A, a full boot (see below). With patch 0002, every
  driver probe succeeds or fails exactly as on stock. The build recipe and
  config are in `tools/kernel/`.
- **No public ZWO kernel source** was found.
- **ZWO-only drivers** (no public source): `eaf` (focuser), `pwm_gpio`,
  `pwrled_gpio`, `zwo-beeper`, and ZWO's revision of `imx462`.
- Specs for those are planned in
  [`docs/superpowers/plans/2026-12-02-zwo-driver-specs.md`](../superpowers/plans/2026-12-02-zwo-driver-specs.md).

## 2026-12-02 — boot probe: outcome A (full boot)

Stock `boot.img` with only the FIT `kernel` payload replaced by our `zImage`
(`python -m seestar_recovery.bootimage replace`). The DTB and resource payloads
were byte-identical to stock's. FIT `load`/`entry` are `0xffffff01` (U-Boot
chooses the address). The image (sha256 `edf0557d…62e2b2`) was flashed to p3,
and a one-line hook in `asiair.sh` logged `/proc/version`, `lsmod` and `dmesg`
at boot.

- **Kernel:** `Linux version 4.19.111 (seestar-os@build) … gcc version 6.5.0
  (Ubuntu/Linaro 6.5.0-2ubuntu1~18.04) #8 SMP PREEMPT Wed Dec 2 22:50:19 UTC
  2026`. SSH was back 51 s after the reboot.
- **Modules:** the same 21 as stock at boot, including all of ZWO's: `eaf`,
  `pwm_gpio`, `pwrled_gpio`, `imx462`, `video_rkcif`, `video_rkisp`,
  `video_rkispp`, `bcmdhd`, `galcore`. No `disagrees about version`,
  `Unknown symbol` or `Invalid module format` errors.
- **Devices:** `/dev/eaf-misc`, `/dev/pwm-gpio-misc` and `/dev/pwrled-misc` are
  present. The `media-ctl -p` topology of all three media devices (`rkcif` with
  `m00_f_imx462 5-001a`, `rkisp`, `rkispp`) is identical to stock's.
- **Userspace:** `zwoair_imager`, `zwoair_guider`, `zwoair_daemon.sh`,
  `zwoair_updater` and `zwoair_file_server` were running. WiFi came up.
- **One difference:** `wlan-platdata: probe of wireless-wlan failed with
  error -2`. On stock, `rfkill_wlan_probe` runs and sets up the AP6256 power
  GPIOs. On ours the driver core fails before the driver's probe function is
  entered (it never logs `Enter rfkill_wlan_probe`). WiFi worked regardless,
  presumably powered by the bootloader's state.

  **Cause, found the same day:** the log also has `clk: couldn't get assigned
  clock 0 for /wireless-wlan`. ZWO's DTB sets `assigned-clocks = <&pmucru 27>`
  (parent `CLK_RTC32K`) on that node. PMU clock 27 is `CLK_32K_IOE`, the
  32 kHz clock output to the AP6256, added by Rockchip commit `3256732d55c4`
  (develop-4.19, 2020-11-24). Firefly v2.2.5e doesn't have that commit, so
  `of_clk_set_defaults` fails before the driver's probe function is called.
  Every other PMU clock ID in ZWO's DTB matches Firefly's numbering. Fix:
  `tools/kernel/patches/0002` (that commit, unchanged). **Boot-tested
  2026-12-02:** with 0002, the `[WLAN_RFKILL]` probe lines are identical to
  stock's. `clk_32k_ioe` runs at 32,768 Hz with parent `clk_rtc32k`, the
  module set is identical, and the only failed driver probe is the
  `mipi-csi2` one stock also has. This is more evidence that ZWO's base is Rockchip's SDK
  kernel rather than Firefly's tree.

Not tested: imaging, focusing, the beeper, suspend, or a long session. "Loads
and enumerates" is not the same as "works".

Stock `boot` (`b61262ba…`) and the original `asiair.sh` (`40d56ea1…`) were then
restored, and the stock kernel booted again.

## 2026-12-02 — from-source build matched to stock

Built in the GCC 6.5 container (`tools/kernel/`) from Firefly v2.2.5e plus
`patches/0001`, which drops Firefly's closed `mmc_blk_data` blob. The blob is
absent from stock, which suggests ZWO's base was Rockchip's own RV1126 SDK
kernel rather than Firefly's. The config was reconstructed with
`python -m seestar_kernel.configdiff`
(see `tools/kernel/README.md`).

- **Built-in drivers:** identical to stock (400).
- **Code symbols:** 34 missing, all version differences in two drivers
  (vendor RTL8152/8153 USB-Ethernet, `bq25890`).
- **Module vermagic:** identical.
- **`zImage` size:** within 3 KB of stock (6,684,608 against 6,681,464 bytes).

GCC 13 / binutils 2.42 cannot build this 2020-era tree (gas rejects
`isb`/`dmb` in ARM mode). The modern container is for Rockchip `develop-6.1`.

## 2026-12-02 — first survey

Read-only: the running unit (firmware 7.75 / app 3.2.0) over SSH, public git
hosts, and the unpacked firmware update packages in `~/dev/firmware/unpacked/`.

### The running kernel

- `Linux version 4.19.111 (jerry@ubuntu) (gcc version 6.3.1 20170404 (Linaro
  GCC 6.3-2017.05)) #2 SMP PREEMPT Thu Aug 31 13:55:30 CST 2023`. 32-bit ARMv7.
- No `/proc/config.gz` (no `CONFIG_IKCONFIG`), so the exact config must be
  reconstructed. The material for that: `modules.builtin` (400 entries),
  `/proc/kallsyms` (43,102 symbols), and the module dependency files.
- `/lib/modules/4.19.111/build` → `/home/jerry/seestar/kernel` (ZWO's private
  tree, dated 2023-07-07).
- Module vermagic: `4.19.111 SMP preempt mod_unload ARMv7 p2v8`, with no
  modversions. A kernel built with the same version string and a compatible
  config should load the stock `.ko` files. Struct layouts still depend on the
  config, so "loads" is not the same as "works".
- DT compatible: `rockchip,rv1126-evb-ddr3-v12`, `rockchip,rv1126`. Model
  string: `ZWO SeeStar Board V0.1`.

### Loaded modules

| module | licence (modinfo) | author / origin | public source? |
|---|---|---|---|
| `video_rkcif`, `video_rkisp`, `video_rkispp`, `phy_rockchip_mipi_rx` | GPL v2 / Dual BSD/GPL | Rockchip | yes: the Firefly v2.2.5e tree; `rkcif` v00.01.0a = source v0.1.10 |
| `imx462` | GPL v2 | Rockchip driver, **ZWO revision** | partly: public copies are version 00.01.00; the unit runs **00.01.09** |
| `eaf` | GPL | JerryCui (ZWO); "Eaf pwm driver"; built out-of-tree (`…/zwo/sdk/eaf_ko/eaf.c`) | **no** |
| `pwm_gpio` | GPL | JerryCui (ZWO); "PWM-GPIO Driver" | **no** |
| `pwrled_gpio` | GPL | wpf (ZWO); "GPIO_TEST Driver" | **no** |
| `bcmdhd` (WiFi) | GPL and additional rights | Broadcom/AMPAK; version 101.10.361.29, built 2025-10-17 | the SDK has an older release (100.10.545.9); the matching vendor release is not located |
| `galcore` (`galcore_puma.ko`, NPU) | Dual MIT/GPL | Rockchip/Vivante, out-of-tree, version 6.4.6.5.351518 | not in the kernel tree; not yet looked for |
| `ak09915` (magnetometer) | GPL | Invensense out-of-tree driver | not in the kernel tree; not yet looked for |
| `inv_mpu6050(_i2c)`, `industrialio_triggered_buffer`, `videobuf2_*`, `v4l2_fwnode`, `exfat`, USB gadget | GPL | upstream / in-tree | yes |

`zwo-beeper.ko` is not installed on this unit (firmware 7.75). S50 update
packages ship it from app v3.3.1.

### Public trees checked

| tree | 4.19.111? | `imx462` | `rkcif` | notes |
|---|---|---|---|---|
| `rockchip-linux/kernel` `develop-4.19` (GitHub) | no: SUBLEVEL 232; the 4.19.111 merge is `bfe2901c20a8` (2020-03-18) | 00.01.00 (added 2021-06-04, `cd98dfb7fd13`) | — | the Rockchip mainline branch |
| `firefly-linux/kernel` `rv1126_rv1109/linux_release_v2.2.5e` (2023-07-11) | **yes** | 00.01.00 | **v0.1.10** | best match |
| `firefly-linux/kernel` `rv1126_rv1109/linux_release_v2.2.5d` / `firefly` | yes | 00.01.00 | — | neighbours |
| `rockchip-linux/kernel` `develop-5.10` | n/a | absent | — | the newer series; no `imx462` |

The ZWO build tree is dated four days before the v2.2.5e tag, so ZWO's base is
v2.2.5e or a commit just before it.

### Firmware update packages carry the modules

The OTA packages (`iscope/others/`, per-model folders `S50`, `S50P`, `S50N`,
`S30`, `S30P`, and 64-bit `iscope_64/others/S30 Pro`, `S50 Pro`) ship
the ZWO modules for every firmware version unpacked locally (v2.6.1 to v3.5.0).
The S50 binaries `eaf.ko`, `pwrled_gpio.ko`, `imx462.ko` and `video_rkcif.ko`
on the unit are **byte-identical** to the v3.4.0 and v3.5.0 packages. The
unit's `pwm_gpio.ko` is the factory rootfs copy (2023-07-07), which differs
from the one S50 packages ship from v3.3.1.

All the ZWO modules are **unstripped, with DWARF debug info**. That gives source
file names, function names, types and line tables, which makes specs written
from static analysis accurate. `eaf.ko`'s strings show a misc device that
toggles GPIOs between GPIO-output and PWM mode on a timer, which is consistent
with driving the focuser stepper.

### Not yet established

- Functional tests on our kernel: capture an image, move the focuser, a full
  session.

- A byte comparison of a v2.2.5e build against stock (for example, the stock
  `video_rkcif.ko` against one built from v2.2.5e).
- What ZWO changed in the kernel image itself, beyond the modules (the DTB
  comes from the stock `boot.img`, so it is not needed for a first boot).
- Sources for `galcore`, `ak09915`, and the newer `bcmdhd`.
- Whether ZWO publishes GPL source on request. The modules declare GPL, so a
  request is the owner's call.
