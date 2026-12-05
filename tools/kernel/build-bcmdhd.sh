#!/bin/bash
# SPDX-License-Identifier: GPL-2.0
# Build the Wi-Fi driver (bcmdhd) from the public source pinned in bcmdhd.lock.
# Run inside the seestar-kernel-build:gcc6 container, after build.sh has
# prepared OBJ (the 4.19.111 object tree with Module.symvers):
#   build-bcmdhd.sh SRC OUT
# SRC  the folder fetch-bcmdhd.sh fetched (checked again here)
# OUT  directory that receives bcmdhd.ko (os/build.sh takes it from KERNEL_OUT/insmod-only/)
# OBJ  (env) the kernel build-object directory, default /obj
# The driver's own Makefile sets its options (SDIO, out-of-band interrupt,
# _ag firmware names, chip auto-select). The firmware and nvram paths come from
# the kernel config (CONFIG_BCMDHD_FW_PATH, /vendor/etc/firmware/...).
# Fails unless the vermagic is exactly stock's. The build directory is fixed
# (/build/bcmdhd) so two builds of the same source give the same module.
set -euo pipefail
VERMAGIC="4.19.111 SMP preempt mod_unload ARMv7 p2v8"
here=$(cd "$(dirname "$0")" && pwd)
if [ $# -ne 2 ]; then
  echo "usage: build-bcmdhd.sh SRC OUT   (OBJ env: kernel object tree, default /obj)" >&2
  exit 2
fi
src=$1 out=$2
obj=${OBJ:-/obj}
"$here/fetch-bcmdhd.sh" --verify "$src"
work=/build/bcmdhd
rm -rf "$work"
mkdir -p "$work"
cp -r "$src"/. "$work"/
make -C "$obj" ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- M="$work" CONFIG_AP6XXX=m modules
ko=$work/bcmdhd.ko
[ -f "$ko" ] || { echo "ERROR: bcmdhd.ko not built" >&2; exit 1; }
have=$(modinfo -F vermagic "$ko" | sed 's/ *$//')
[ "$have" = "$VERMAGIC" ] || { echo "ERROR: bcmdhd.ko vermagic '$have', expected '$VERMAGIC'" >&2; exit 1; }
mkdir -p "$out"
cp "$ko" "$out/"
echo "bcmdhd.ko: vermagic ok, sha256 $(sha256sum "$ko" | cut -d' ' -f1)"
