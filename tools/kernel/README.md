# Kernel build (Seestar S50, RV1126)

Reproducible builds of the S50 kernel from public source. Background:
[`docs/validation/kernel-source.md`](../../docs/validation/kernel-source.md).
Plan: [`docs/superpowers/plans/2026-12-02-m2-kernel-boot-probe.md`](../../docs/superpowers/plans/2026-12-02-m2-kernel-boot-probe.md).

Docker Desktop must be running.

## Toolchains

| image | compiler | use |
|---|---|---|
| `seestar-kernel-build:gcc6` (`Dockerfile.gcc6`, Ubuntu 18.04) | GCC 6.5.0 (Ubuntu/Linaro) | period-correct for the stock 4.19.111 |
| `seestar-kernel-build:modern` (`Dockerfile`, Ubuntu 24.04) | GCC 13.3, Clang/LLD 18 (`LLVM=1`) | the default for Rockchip `develop-6.1` and later |

Stock was built with Linaro GCC 6.3-2017.05. Linaro no longer serves it:
`releases.linaro.org` redirects, and the tarball was never archived. On ARM
the compiler version is not part of the module vermagic, so it does not
affect loading ZWO's modules.

```sh
docker build -f tools/kernel/Dockerfile.gcc6 -t seestar-kernel-build:gcc6 tools/kernel
docker build -t seestar-kernel-build:modern tools/kernel
```

## Source

```sh
tools/kernel/prepare-source.sh   # Firefly rv1126_rv1109/linux_release_v2.2.5e → volume seestar-kernel-src:/v2.2.5e
```

The tag is pinned to commit `d2d63fe6d34c` (a moved tag fails the script; pass
`any` as the second argument to skip the pin). Re-running resets the tree and
re-applies the patches. The patch commits are dated from the base commit, so
their IDs are reproducible: v2.2.5e plus 0001 and 0002 gives `aa6349bb3`.

The tree lives in a Docker volume, because it has file names that differ only
in case (a default macOS filesystem can't hold them). The script applies and
commits `patches/*.patch`:

- `0001-mmc-drop-firefly-mmc_blk_data-blob.patch`: Firefly links a closed
  prebuilt archive (`drivers/mmc/core/mmc_blk_data`: eMMC CID / CPU-serial
  readers, SHA-2/HMAC, a `mdev` misc device) into the eMMC block driver. The
  stock S50 kernel has none of its symbols, and it is non-free, so it is
  removed. This also means ZWO's base was most likely Rockchip's own RV1126
  SDK kernel, not Firefly's.
- `0002-clk-rockchip-rv1126-add-CLK_32K_IOE-support.patch`: Rockchip's
  upstream commit `3256732d55c4` (develop-4.19, 2020-11-24), unchanged. It adds
  PMU clock 27, `CLK_32K_IOE`, the mux that sends a 32 kHz clock out to the
  WiFi/BT module. ZWO's DTB names it in the `wireless-wlan` node's
  `assigned-clocks`, and Firefly's tree doesn't have it. Without the patch,
  `wlan-platdata` (`net/rfkill/rfkill-wlan.c`) fails to probe with `-ENOENT`.
- `0003-power-bq25890-expose-temp-from-tspct.patch`: ours. Firefly's `bq25890` driver has no `temp` attribute, and the stock imager's status checker
  (`CPiStatusChecker::BatteryChange`) gives up when `bq25890-charger/temp` cannot be read, so it reports a battery of 100 percent and an empty charger status
  whatever the cell holds. The patch exposes `temp` in whole degrees C (the unit stock parses), converted from the thermistor register through the chip's own
  JEITA points (header `bq25890_temp.h`, tested on the host by `tools/tests/test_kernel_bq25890_temp.py`), and fails the read when the ADC has no fresh value.
  Design: `docs/superpowers/specs/2026-12-13-charger-temp-design.md`.

## Build

```sh
docker volume create seestar-kernel-obj-gcc6
docker run --rm -v seestar-kernel-src:/src:ro -v seestar-kernel-obj-gcc6:/obj \
  -v "$PWD/tools/kernel":/cfg:ro -v "$PWD/out/p2":/out seestar-kernel-build:gcc6 \
  /cfg/build.sh /src/v2.2.5e /cfg/seestar-s50.config /out
```

That builds the S50 kernel (`seestar-s50.config`, which matches stock; see
below). `defconfig:rv1126_defconfig` instead starts from Rockchip's defconfig,
which is how that config was derived.

The second argument is either `defconfig:<name>` or a `.config` file
(for example `/cfg/seestar-s50.config` from a bind mount). `build.sh`
forces:

- `0004-power-bq25890-refresh-state-on-read.patch`: ours. The charger driver took its state (charging status, online, faults) from the chip only on the chip's interrupt, so a missed one left `status` at `Not charging` while the chip was fast charging, and stock's text for the charger came from that file. A read of `status`, `online` or `health` now re-reads the chip first (the interrupt handler's body is one helper, `bq25890_refresh_state`, which both use). Tested by `tools/tests/test_kernel_bq25890_refresh.py`.
- `0005-power-bq25890-temp-table-as-on-stock.patch`: ours. Replaces 0003's four-point formula with the 128-entry whole-degree table the stock kernel uses for the same register, so `temp` reads as it does on stock (the formula read up to 2 C low between 15 and 45 C). Tested by `tools/tests/test_kernel_bq25890_table.py`.
- `0006-usb-dwc3-obey-a-written-role-on-the-runtime-path.patch`: ours. On the RV1126 a `host` or `device` written to the controller's debugfs `mode` was dropped while a cable was present. Now it is obeyed, and `host` holds until another role is written; with nothing written, nothing changes. For a USB-C Ethernet adapter (D99). Design: `docs/superpowers/specs/2027-01-01-usb-host-role-design.md`; tested by `tools/tests/test_kernel_dwc3_role.py`.
- `0007-usb-dwc3-no-usb2-lpm-under-a-written-host-role.patch`: ours. Under a written `host` role USB2 link power management is off: with it on a Realtek Ethernet adapter dropped about twice a second (D99, `docs/validation/usb-ethernet.md`).
- `LOCALVERSION=""` and `LOCALVERSION_AUTO=n`, so `uname -r` = `4.19.111`;
- `MODVERSIONS=n`;
- `SMP`, `PREEMPT`, `MODULE_UNLOAD`;
- `KBUILD_BUILD_USER=freestar`, `KBUILD_BUILD_HOST=build`, so
  `/proc/version` shows the kernel is ours.

Outputs in `/out`: `zImage`, `System.map`, `config`, `modules.builtin`,
`kernel.release`, and `build-info.txt` (tree commit, compiler, date).
That is `out/p2`, where `os/build.sh` looks. `/out/modules/lib/modules/4.19.111/` holds the stripped in-tree modules
(`modules_install`), for the Freestar root image (`os/`).

**Freestar initramfs.** With `-e INITRAMFS_CPIO=/path/initramfs.cpio` (a path
inside the container, for example in a bind mount), the build embeds that
cpio archive in the zImage (`CONFIG_INITRAMFS_SOURCE`). Without it, the
zImage has no initramfs, as before. The committed config never names one.

The config enables `BLK_DEV_LOOP` and `SQUASHFS_ZSTD` for the Freestar root
(P2, 2026-12-04). Both are leaf options: the open driver modules rebuilt
against it are byte-identical to the ones built before the change. The
build fails unless the release is exactly `4.19.111`.

## Making a bootable image

The S50 boots a FIT image from `boot` (p3). Start from the stock partition
(for example `boot.img` from a `freestar-backup` bundle) and replace only the
kernel payload. The DTB and resource stay ZWO's:

```sh
cd tools && python -m freestar_recovery.bootimage replace ../out/stock/boot.img ../out/boot-ours.img \
  --image kernel --data ../out/p2/zImage
python -m freestar_recovery.bootimage verify ../out/boot-ours.img
```

`replace` re-lays out the payloads and rewrites every position, size and
sha256. It refuses a kernel payload that isn't an ARM zImage
(`--no-format-check` overrides). It refuses FIT images with embedded data,
and data after the last payload. The result is padded to the input's length,
so it stays partition-sized (`--total-size` sets another size; `0` means no
padding). Flashing p3 and restoring stock are covered in
`docs/validation/kernel-source.md` and the recovery tool README.

## Matching the stock config

There is no `/proc/config.gz` on the unit. Compare built-in drivers and
symbols instead:

```sh
ssh pi@seestar.local 'cat /lib/modules/4.19.111/modules.builtin' > stock/modules.builtin
ssh pi@seestar.local 'sudo cat /proc/kallsyms' > stock/kallsyms
cd tools && python -m freestar_kernel.configdiff --stock-builtin ../stock/modules.builtin \
  --stock-kallsyms ../stock/kallsyms --ours-builtin ../out/p2/modules.builtin --ours-map ../out/p2/System.map
```

The target config is committed as `seestar-s50.config`. It started from
`rv1126_defconfig`, with each built-in difference mapped to its option and
applied (`--src`, `--stock-modules`), then a few parent options set by hand:

- `NETFILTER` and the nftables families;
- `USB_CONFIGFS=m`, without the DFU/UVC/UAC functions;
- `WL_ROCKCHIP=m`;
- cgroups (cpu, cpuset, cpuacct, freezer, devices), with cgroup namespaces
  only;
- `HIDRAW`, `USB_HIDDEV`, `UNICODE`, `USB_SERIAL_CONSOLE`, `USB_OTG`.
- **Stock's in-tree modules** (2026-12-02):
  - USB gadget: `USB_ETH=m` with RNDIS (no EEM), `USB_FUNCTIONFS=m` with the
    generic function only, `USB_MASS_STORAGE=m`;
  - IMU: `INV_MPU6050_I2C=m`.

  These match the dependencies of stock's `g_ether`, `g_ffs` and
  `g_mass_storage`. `RTL8188EU`/`RTL8188FU` are off, since stock doesn't
  ship them.

### Modules

The config builds every in-tree module stock ships (28). Each one's defined
functions match stock's copy exactly:
- `libcomposite`, `g_ether`, `g_ffs`, `g_mass_storage`, `u_ether`;
- `usb_f_fs`, `usb_f_ecm`, `usb_f_ecm_subset`, `usb_f_rndis`,
  `usb_f_mass_storage`;
- `inv-mpu6050`, `inv-mpu6050-i2c`, `industrialio-triggered-buffer`.

To get the `.ko` files, add
`make -C /src/v2.2.5e O=/obj ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf-
INSTALL_MOD_PATH=/out/mods modules_install` after `build.sh`.

**exFAT** is out of tree. Stock's is arter97/exfat-linux **`5.8-2arter97`**,
built in ZWO's tree. `rc.local` loads it; it mounts the `seestar` partition
(p8, the saved images), and `g_mass_storage` exports that partition over USB.
`build-exfat.sh` builds it from commit `034f47d607`, with virtual xattrs
enabled as in stock. The result has the same 122 functions as stock's.

```sh
git clone https://github.com/arter97/exfat-linux out/src/exfat-linux && git -C out/src/exfat-linux checkout 034f47d607
docker run --rm -v seestar-kernel-src:/src:ro -v seestar-kernel-obj-gcc6:/obj \
  -v "$PWD/tools/kernel":/cfg:ro -v "$PWD/out/src/exfat-linux":/m:ro -v "$PWD/out/p2/extra":/out \
  seestar-kernel-build:gcc6 /cfg/build-exfat.sh /m /out
```

**Open ZWO drivers** (`drivers/zwo`, clean-room from `docs/specs/drivers/`):
`build-zwo-drivers.sh` copies the tree (without the host `tests/`) to the fixed
path `/build/zwo` in the container, builds every
module in `drivers/zwo/Kbuild` against the object tree, and copies the `.ko`
files to OUT. It fails unless each module's vermagic is exactly
`4.19.111 SMP preempt mod_unload ARMv7 p2v8`, and prints each one's sha256.
It builds all four open drivers: `pwrled_gpio`, `eaf`, `pwm_gpio` and
`zwo-beeper`.

```sh
docker run --rm -v seestar-kernel-src:/src:ro -v seestar-kernel-obj-gcc6:/obj:ro \
  -v "$PWD/tools/kernel":/cfg:ro -v "$PWD/drivers/zwo":/m:ro -v "$PWD/out/p2/extra":/out \
  seestar-kernel-build:gcc6 /cfg/build-zwo-drivers.sh /m /out
```

**Wi-Fi (`bcmdhd`)** from public source. Stock's is 101.10.361.29
(`r892223-20221214-2`), which is in no public tree found (searched
2026-12-05). `bcmdhd.lock` pins the nearest earlier one, **101.10.361.28**:
Rockchip's commit `ad51c37f` (in FriendlyElec's and iocodev's 4.19 trees,
with the same folder tree). `fetch-bcmdhd.sh` fetches only that folder and
refuses it unless its git tree id and its sha256 over every file match the
lock; `build-bcmdhd.sh` checks it again, builds it with the driver's own
Makefile (SDIO, out-of-band interrupt, `_ag` firmware names) at the fixed
path `/build/bcmdhd`, and fails unless the vermagic is stock's. Its output
goes to `insmod-only/`, not `extra/`: `os/build.sh` installs it at
`/usr/lib/freestar/modules/bcmdhd.ko`, outside `/lib/modules`, so it loads
only when a boot asks for it (`~/freestar/try-open`, see `os/README.md`).

```sh
tools/kernel/fetch-bcmdhd.sh out/src/bcmdhd
docker run --rm -v seestar-kernel-src:/src:ro -v seestar-kernel-obj-gcc6:/obj:ro \
  -v "$PWD/tools/kernel":/cfg:ro -v "$PWD/out/src/bcmdhd":/m:ro -v "$PWD/out/p2/insmod-only":/out \
  seestar-kernel-build:gcc6 /cfg/build-bcmdhd.sh /m /out
```

The object tree can be mounted read-only: `make M=` writes only into the copy.
The build path is embedded in each `.ko`, so it is fixed rather than a
`mktemp` name: two builds of the same source give byte-identical modules.
The logic headers have host tests: `make -C drivers/zwo/tests`. On-unit
checks: `tools/validation/drivers/README.md` (conformance and A/B).

ZWO's `pwrled_gpio`, `eaf` and `pwm_gpio` have open replacements (built
above), validated by runtime swaps on the unit against stock. `zwo-beeper`
also has one (built and host-tested; not installed on firmware 7.75, and not
yet run on the unit). Provenance, results and differences from stock are in
[`docs/validation/open-drivers.md`](../../docs/validation/open-drivers.md).
Still binary-only (see `docs/validation/kernel-source.md`):
- the camera modules in ZWO's revisions: `imx462` (the unit runs 00.01.09;
  public copies are 00.01.00) and `video_rkcif` (same version string as public
  v00.01.0a, but different code);
- `ak09915`, the magnetometer: GPL, by InvenSense, built in ZWO's tree. It
  isn't in Firefly's or Rockchip's trees, and no public source was found;
- `galcore_puma`, Rockchip's NPU driver, an out-of-tree prebuilt.

`ak09915` and `galcore_puma` load unchanged on our kernel (boot probe).

The gadget, exFAT and IMU modules were also swapped in on the unit at runtime and
worked (see `docs/validation/kernel-source.md`).

Result against stock (2026-12-02, unit on firmware 7.75):

- **Built-in drivers:** an exact match (0 missing, 0 extra, out of 400).
- **Code symbols:** 34 missing, about 721 extra, out of about 35,000. The
  missing ones are code-version differences, not config: Firefly ships a
  newer vendor RTL8152/8153 driver and a different `bq25890` charger driver.
  The extras are mostly measurement artifacts (exit functions and linker
  tables that `/proc/kallsyms` doesn't list for built-in code, and clock-mux
  parent arrays), plus newer Firefly code (`pc9202` watchdog, RTL8156).
- **`zImage`:** 6,684,608 bytes, against stock's 6,681,464.
- **Module vermagic:** `4.19.111 SMP preempt mod_unload ARMv7 p2v8`,
  identical to stock.
