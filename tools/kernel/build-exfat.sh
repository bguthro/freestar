#!/bin/bash
# Build the out-of-tree exFAT module the stock S50 kernel ships
# (/lib/modules/4.19.111/kernel/fs/exfat/exfat.ko, "exFAT: file-system version 5.8-2arter97").
# Run inside the seestar-kernel-build container, after build.sh has prepared OBJ:
#   build-exfat.sh EXFAT_SRC OUT
# EXFAT_SRC  a checkout of https://github.com/arter97/exfat-linux at $EXFAT_COMMIT
# OUT        directory that receives exfat.ko
# OBJ        (env) the kernel build-object directory, default /obj
set -euo pipefail
EXFAT_COMMIT=034f47d607   # "exfat: version 5.8-2arter97", 2020-06-30
src=$1 out=$2
obj=${OBJ:-/obj}
work=$(mktemp -d)
cp -r "$src"/. "$work"/
if [ -d "$work/.git" ]; then
  have=$(git -C "$work" rev-parse --short=10 HEAD)
  [ "$have" = "$EXFAT_COMMIT" ] || { echo "ERROR: exfat-linux is at $have, expected $EXFAT_COMMIT" >&2; exit 1; }
fi
# The stock module was built in-tree, where Kconfig defaults EXFAT_VIRTUAL_XATTR=y
# (it has exfat_listxattr and the "u:object_r:exfat:s0" label). An out-of-tree
# build doesn't read that Kconfig, so set it here.
make -C "$obj" ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- M="$work" \
  CONFIG_EXFAT_FS=m ccflags-y=-DCONFIG_EXFAT_VIRTUAL_XATTR modules
mkdir -p "$out"
cp "$work/exfat.ko" "$out/"
