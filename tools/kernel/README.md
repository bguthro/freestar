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

## Build

```sh
docker volume create seestar-kernel-obj-gcc6
docker run --rm -v seestar-kernel-src:/src:ro -v seestar-kernel-obj-gcc6:/obj \
  -v "$PWD/out":/out seestar-kernel-build:gcc6 \
  seestar-kernel-build /src/v2.2.5e defconfig:rv1126_defconfig /out
```

The second argument is either `defconfig:<name>` or a `.config` file
(for example `/cfg/seestar-s50.config` from a bind mount). `build.sh`
forces:

- `LOCALVERSION=""` and `LOCALVERSION_AUTO=n`, so `uname -r` = `4.19.111`;
- `MODVERSIONS=n`;
- `SMP`, `PREEMPT`, `MODULE_UNLOAD`;
- `KBUILD_BUILD_USER=seestar-os`, `KBUILD_BUILD_HOST=build`, so
  `/proc/version` shows the kernel is ours.

Outputs in `/out`: `zImage`, `System.map`, `config`, `modules.builtin`,
`kernel.release`, and `build-info.txt` (tree commit, compiler, date). The
build fails unless the release is exactly `4.19.111`.

## Matching the stock config

There is no `/proc/config.gz` on the unit. Compare built-in drivers and
symbols instead:

```sh
ssh pi@seestar.local 'cat /lib/modules/4.19.111/modules.builtin' > stock/modules.builtin
ssh pi@seestar.local 'sudo cat /proc/kallsyms' > stock/kallsyms
cd tools && python -m seestar_kernel.configdiff --stock-builtin ../stock/modules.builtin \
  --stock-kallsyms ../stock/kallsyms --ours-builtin ../out/modules.builtin --ours-map ../out/System.map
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
git clone https://github.com/arter97/exfat-linux && git -C exfat-linux checkout 034f47d607
docker run --rm -v seestar-kernel-src:/src:ro -v seestar-kernel-obj-gcc6:/obj \
  -v "$PWD/tools/kernel":/cfg:ro -v "$PWD/exfat-linux":/m:ro -v "$PWD/out":/out \
  seestar-kernel-build:gcc6 /cfg/build-exfat.sh /m /out
```

Still binary-only: ZWO's `eaf`, `pwm_gpio`, `pwrled_gpio` and `zwo-beeper`
(clean-room specs in `docs/specs/drivers/`), `ak09915` and `galcore_puma`.
- `ak09915` is the magnetometer: GPL, by InvenSense, built in ZWO's tree. It
  isn't in Firefly's or Rockchip's trees, and no public source was found.
- `galcore_puma` is Rockchip's NPU driver, an out-of-tree prebuilt.

Both load unchanged on our kernel (boot probe).

The gadget, exFAT and IMU modules were also swapped in on the unit at runtime and
worked (see `docs/validation/kernel-source.md`).

Result against stock (2026-12-02, unit on firmware 7.75):

- **Built-in drivers:** an exact match (0 missing, 0 extra, out of 400).
- **Code symbols:** 34 missing, about 721 extra, out of about 35,000. The
  missing ones are code-version differences, not config: Firefly ships a
  newer vendor RTL8152/8153 driver and a different `bq25890` charger driver.
  The extras are mostly measurement artefacts (exit functions and linker
  tables that `/proc/kallsyms` doesn't list for built-in code, and clock-mux
  parent arrays), plus newer Firefly code (`pc9202` watchdog, RTL8156).
- **`zImage`:** 6,684,608 bytes, against stock's 6,681,464.
- **Module vermagic:** `4.19.111 SMP preempt mod_unload ARMv7 p2v8`,
  identical to stock.
