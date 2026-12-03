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
# Fails unless every module's vermagic is exactly stock's.
set -euo pipefail
VERMAGIC="4.19.111 SMP preempt mod_unload ARMv7 p2v8"
src=$1 out=$2
obj=${OBJ:-/obj}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp -r "$src"/. "$work"/
rm -rf "$work/tests"   # host tests, not kernel code
make -C "$obj" ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- M="$work" modules
mkdir -p "$out"
mods=$(find "$work" -name '*.ko' | sort)
[ -n "$mods" ] || { echo "ERROR: no modules built" >&2; exit 1; }
for ko in $mods; do
  have=$(modinfo -F vermagic "$ko" | sed 's/ *$//')
  if [ "$have" != "$VERMAGIC" ]; then
    echo "ERROR: $(basename "$ko") vermagic '$have', expected '$VERMAGIC'" >&2
    exit 1
  fi
  cp "$ko" "$out/"
  echo "$(basename "$ko"): vermagic ok, sha256 $(sha256sum "$ko" | cut -d' ' -f1)"
done
