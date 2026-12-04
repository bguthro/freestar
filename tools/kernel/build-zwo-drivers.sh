#!/bin/bash
# SPDX-License-Identifier: GPL-2.0
# Build the open ZWO driver modules (drivers/zwo) against the S50 kernel.
# Written from docs/specs/drivers/pwrled_gpio.md, seestar-os commit 460123a.
# Run inside the seestar-kernel-build:gcc6 container, after build.sh has
# prepared OBJ (the 4.19.111 object tree with Module.symvers):
#   build-zwo-drivers.sh SRC_DIR OUT
# SRC_DIR  the repo's drivers/zwo (may be read-only; it is copied first)
# OUT      directory that receives the *.ko files
# OBJ      (env) the kernel build-object directory, default /obj
# Fails unless every module's vermagic is exactly stock's; then nothing is copied.
# The build directory, /build/zwo (emptied first), is fixed rather than a
# mktemp name because its path ends up in each .ko: two builds of the same
# source give byte-identical modules. It is not configurable, so the rm -rf
# below can only ever remove that one directory in the container.
set -euo pipefail
VERMAGIC="4.19.111 SMP preempt mod_unload ARMv7 p2v8"
if [ $# -ne 2 ]; then
  echo "usage: build-zwo-drivers.sh SRC_DIR OUT   (OBJ env: kernel object tree, default /obj)" >&2
  exit 2
fi
src=$1 out=$2
obj=${OBJ:-/obj}
work=/build/zwo
rm -rf "$work"
mkdir -p "$work"
cp -r "$src"/. "$work"/
rm -rf "$work/tests"   # host tests, not kernel code
make -C "$obj" ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- M="$work" modules
mods=$(find "$work" -name '*.ko' | sort)
[ -n "$mods" ] || { echo "ERROR: no modules built" >&2; exit 1; }
# Check every module before copying any, so OUT never holds a partial set.
bad=0
for ko in $mods; do
  have=$(modinfo -F vermagic "$ko" | sed 's/ *$//')
  if [ "$have" != "$VERMAGIC" ]; then
    echo "ERROR: $(basename "$ko") vermagic '$have', expected '$VERMAGIC'" >&2
    bad=1
  fi
done
[ "$bad" -eq 0 ] || exit 1
mkdir -p "$out"
for ko in $mods; do
  cp "$ko" "$out/"
  echo "$(basename "$ko"): vermagic ok, sha256 $(sha256sum "$ko" | cut -d' ' -f1)"
done
