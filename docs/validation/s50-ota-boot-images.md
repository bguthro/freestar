# S50 OTA boot images: `update.img` and `update_ext32k.img`

What ZWO's app packages (v3.3.0+) write to an S50's boot chain, and what the
`ext32k` variant changes. Analysis of the v3.5.0 package files, compared with
this unit's stock 7.75 partitions (golden backup 2026-11-14). Analysed
2026-12-02.

Labels follow [the driver-spec convention](../specs/drivers/README.md):
**READ** (from the files), **OBSERVED** (on the unit, read-only), **INFERRED**.

## Summary

- Both images are Rockchip `RKFW` update images. Each contains a loader,
  `parameter`, **`uboot`**, `misc` and **`boot`** (READ).
- The update script flashes **both U-Boot (p1) and boot (p3)** with
  `updateEngine --partition=0x280000` (READ: the bitmask is uboot + boot). That
  happens whenever the running kernel's build date is older than 2026-07-30,
  which includes this unit.
- `update.img` and `update_ext32k.img` share **the same kernel**, U-Boot,
  loader, `parameter` and `misc`. They differ only in the **device tree** and in
  the resource blob that holds a copy of it (READ, sha256).
- **ext32k = the Wi-Fi's 32 kHz sleep clock comes from the RK809 PMIC**
  (`clkout2`) instead of the SoC's `CLK_32K_IOE` pin output. Those boards also
  carry an **AP6255** Wi-Fi module instead of the AP6256 (READ, DTB).
- This unit is **not** ext32k (OBSERVED: `/etc/version` = `Seestar_v1.6
  20230920`, `wifi_chip_type = ap6256`). Our kernel work (patch 0002,
  `CLK_32K_IOE`) is the right fix for it. An ext32k board doesn't need 0002 for
  Wi-Fi, but would need its own DTB.

## Selection

`iscope/update_package.sh` (v3.5.0, READ):

- An S50 is **ext32k** if `/etc/version` contains `ext32k` or `20250730`. A
  comment says the S50 is discontinued, so a fixed date avoids date-comparison
  problems.
- `update_img DATE MASK` takes the build date from `uname -v`. Kernels dated
  before 2020 are skipped. If the date is older than `DATE`, it runs
  `updateEngine --image_url=<img> --misc=update --partition=MASK`, expects
  "rk ota success", and asks for a reboot. The image is `update_ext32k.img` on
  ext32k units and `update.img` otherwise.
- `s50_pre_check` runs on non-ext32k units only:
  - it installs `updateEngine` into `/usr/bin` if missing;
  - it creates `/dev/block/by-name/` links for `uboot` p1, `misc` p2, `boot` p3,
    `recovery` p4, `pi` p5, `rootfs` p6, `swap` p7 and `seestar` p8.
  ext32k units presumably ship with these already (INFERRED).
- `MASK` uses `updateEngine`'s bit order: loader, parameter, uboot, trust, boot,
  recovery, and so on, from bit 23 down.

| package | S50 call | S30 call | S30P call |
|---|---|---|---|
| ≤ v3.2.0 | none (no S50 images) | `20241121 0x280000` | `20250826 0x080000` |
| v3.3.0 | `20260603 0x080000` (boot only) | `20260602 0x280000` | `20250826 0x080000` |
| v3.3.1–v3.5.0 | `20260730 0x280000` (uboot + boot) | `20260730 0x280000` | `20250826 0x080000` |

The S50 images first appear in v3.3.0. From v3.3.1 they also replace U-Boot
(READ).

## Image contents (v3.5.0)

`RKFW` header dated 2026-07-31. Embedded `RKAF`, model `RV1126` (READ):

| item | flash address (sectors) | size | same in both? | vs this unit |
|---|---|---|---|---|
| bootloader `MiniLoaderAll.bin` | — | 272,718 | yes | not compared (the unit's loader area is in `preamble.img`) |
| `parameter.txt` | 0 | 496 | yes | |
| `uboot.img` | 0x4000 (p1) | 4 MiB | yes | **differs** (below) |
| `misc.img` | 0x6000 (p2) | 48 KiB | yes | |
| `boot.img` | 0x8000 (p3) | 6.9 MB | **no** | differs |

### U-Boot

The FIT layout is the same as stock's: two copies at 0 and 2 MiB, each holding
`uboot`, `optee` and `fdt` (READ).

- **`fdt`:** byte-identical to stock's.
- **OP-TEE:** 4 bytes differ (a build stamp).
- **U-Boot:** rebuilt from a different commit:

  | | version |
  |---|---|
  | stock | `U-Boot 2017.09-g1c59b60af3 #jerry (Sep 20 2023)` |
  | update | `U-Boot 2017.09-g64c510d572 #jerry (Jul 30 2026)` |

  The decompressed images differ by 88 bytes in size. No new commands or
  messages appear in the strings, so the change is small and its nature is
  unresolved.

**Consequence for this project:** installing a v3.3.1+ app update on a 7.75
unit rewrites p1, which our own procedures never touch. Restoring to the 7.75
baseline then needs the backup's `uboot.img` as well as `boot.img`. Whether the
new U-Boot still boots our FIT images unchanged is untested.

### Kernel (in both images)

| | `Linux version` | LZ4 `zImage` payload |
|---|---|---|
| stock (unit) | `4.19.111 (jerry@ubuntu) (gcc 6.3.1 Linaro 6.3-2017.05) #2 SMP PREEMPT Thu Aug 31 13:55:30 CST 2023` | 6,681,464 |
| update / ext32k | `4.19.111 (jerry@ubuntu) (gcc 6.3.1 Linaro 6.3-2017.05) #3 SMP PREEMPT Thu Jul 30 16:52:37 CST 2026` | 6,682,608 |

The decompressed images are the same size (13,996,060). The string-level
difference is small (READ):

- **DWC3 USB "force mode":** a debugfs `mode` that forces host or device and
  ignores extcon and `drd_update` events while forced. New messages include
  "Force mode: HOST/DEVICE", "Starting force role switch from %d to %d",
  "Ignoring extcon notifier in force mode" and "VBUS enable failed (%d),
  self-powered only". None of these are in Firefly v2.2.5e (READ, grep).
  Whether the code comes from a newer Rockchip tree or from ZWO is unresolved.
- **`rk817_battery`:** two extra debug prints. One is `xxxxxxxxxxxxvalue`, a
  variant of an existing print in the public source.
- The initramfs timestamps changed.

Same version string, vermagic-compatible: ZWO's modules in the package are
built against `4.19.111 SMP preempt mod_unload ARMv7 p2v8`, as before (READ).

### Device tree: stock → `update.img`

Structurally (READ, `dtc` diff with phandles masked):

1. **New `beeper` node**, `compatible = "zwo-beeper"`, PWM `ff430020` channel
   0, period 5000 ns, inverted (see
   [zwo-beeper](../specs/drivers/zwo-beeper.md)).
2. **The ICM IMU node changes** from `icm42688@69` (`invensense,icm42688`) to
   `icm43600@68` (`invensense,icm43600`). The axis map, negation and interrupt
   (GPIO bank `0x6c`, pin 28) are unchanged. The `invn_icm_i2c` alias follows.

`mpu6500@68` is kept in both. On this unit the I²C bus 3 has `3-0068`
(`mpu6500`, bound to `inv-mpu6050-i2c`) and `3-0069` (`icm42688`, **no driver
bound**) (OBSERVED 2026-12-02). So the ICM node is unused on this unit's
software. With the update DT, `icm43600@68` sits at the same address as
`mpu6500@68`. The second of the two can't register, which is harmless while no
ICM driver is installed (INFERRED). That suggests later boards used an
ICM-43600 at 0x68 in place of the MPU-6500 (INFERRED).

### Device tree: `update.img` → `update_ext32k.img`

These are the only differences (READ):

| | `update.img` (and stock) | `update_ext32k.img` |
|---|---|---|
| `wireless-wlan` `clocks` | `<&pmucru 27>` (`CLK_32K_IOE`) | `<&rk809 1>` (`rk808-clkout2`) |
| `wireless-wlan` `assigned-clocks` / `-parents` | `CLK_32K_IOE` ← `CLK_RTC32K` | removed |
| `wireless-wlan` `rockchip,pmugrf` | present | removed |
| `wifi_chip_type` | `ap6256` | `ap6255` |
| pinctrl hog `rtc-32k` (GPIO0_A2, function 1: the SoC's 32 kHz output) | applied by the pin controller by default | node and hog removed |

Everything else (beeper, IMU, the rest of the board) is the same.

**Reading:** on ext32k boards, the Wi-Fi module's 32 kHz LPO comes straight
from the PMIC's second clock output. GPIO0_A2 is no longer driven as a clock
output, and the module is an AP6255 (BCM43455) rather than an AP6256
(BCM43456). This unit loads `fw_bcm43456c5_ag.bin` (OBSERVED). The name
"ext32k" (external 32k) fits a 32 kHz source outside the SoC (INFERRED).

## Implications

- **Our kernel (Firefly v2.2.5e + 0001 + 0002) targets this unit's board**
  (non-ext32k, AP6256, `CLK_32K_IOE`). Nothing in the ext32k image changes that.
- **ext32k boards:** a freestar image for them would need the ext32k DTB, and
  the AP6255 firmware and NVRAM (the BCM43455 files). Patch 0002 is harmless
  there. Our config builds `CONFIG_COMMON_CLK_RK808=y` (as stock does:
  `rk808_clkout*` in kallsyms), which provides `rk808-clkout2`, so the clock
  lookup should succeed (INFERRED, untested: no ext32k unit).
- **Detecting the variant at runtime:** `/etc/version` containing
  `ext32k|20250730`, as ZWO does, or `wifi_chip_type` from the DTB.
- **Before an app update:** a unit with the 7.75 baseline that takes app
  v3.3.1+ gets a new U-Boot and boot. Our golden backup holds the originals
  (`uboot.img` `2c766415…`, `boot.img` `b61262ba…`).

## Hashes (sha256 prefixes)

| component | stock (unit) | `update.img` | `update_ext32k.img` |
|---|---|---|---|
| package file | — | `63e6d94716f7` | `42b348125e94` |
| `boot.img` | `b61262ba5b91` | `2aad181525e1` | `268e2f0c0cb3` |
| FIT `kernel` | `cc379b82daa1` | `714205f7355a` | `714205f7355a` |
| FIT `fdt` | `70be2f849599` | `6b8ee13d32ca` | `adfc9d2fc1f1` |
| FIT `resource` | `8a7518dec40c` | `7a36fd351590` | `87d809d57773` |
| `uboot.img` (p1 / item) | `2c7664151d87` | `f8447ffd8906` | same |
| `misc.img` | — | `76d7fcd2f52d` | same |
| loader | — | `bb8c2b63dc87` | same |

All three boot FITs pass `python -m freestar_recovery.bootimage verify` (READ).

## Method

- `RKFW`/`RKAF` unpacking: header and item table parsed with a throwaway
  script; items written by name.
- FIT components: `freestar_recovery.bootimage.fit_images`. The kernel payload is
  an ARM `zImage` with an LZ4 (legacy-frame) body.
- DTBs: decompiled with `dtc -I dtb -O dts -s` in the `seestar-kernel-build`
  container, then diffed with phandle values masked.
- Stock U-Boot from the NAS golden backup (`backup-2026-11-14`), streamed out of
  the archive.
- On-unit checks: read-only SSH (`/sys/bus/i2c/devices`, `dmesg`, `lsmod`).

## Open questions

- What the U-Boot `g1c59b60af3` → `g64c510d572` change is, and whether the new
  U-Boot boots our FIT images.
- Where the DWC3 force-mode code comes from.
- Whether ext32k boards also changed the RTC or other 32 kHz consumers. The DT
  shows only the Wi-Fi change.
