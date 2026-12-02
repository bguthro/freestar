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

The target config is committed as `seestar-s50.config`.
