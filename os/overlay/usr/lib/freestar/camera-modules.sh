#!/bin/sh
# SPDX-License-Identifier: GPL-2.0
# The camera stack, late (after the network and SSH), in stock's order with
# stock's parameters (docs/research/stock-host-contract.md §1, §3). The set is
# the one validated on 2026-12-03/04: our open imx462 and video_rkcif, with
# their dependencies and video_rkisp/video_rkispp from stock p6's module tree.
STOCK=${STOCK:-/run/freestar/stock-p6}
OURS=${OURS:-/lib/modules/$(uname -r)/updates}
SYSFS=${SYSFS:-/sys}
rc=0

ours() {
  for d in $(modinfo -F depends "$OURS/$1.ko" | tr ',' ' '); do
    modprobe -d "$STOCK" "$d" || rc=1
  done
  insmod "$OURS/$1.ko" || rc=1
}

ours imx462
ours video_rkcif
modprobe -d "$STOCK" video_rkisp || rc=1
modprobe -d "$STOCK" video_rkispp || rc=1
sleep 3
echo 1 > "$SYSFS/module/video_rkcif/parameters/clr_unready_dev" || rc=1
echo 1 > "$SYSFS/module/video_rkisp/parameters/clr_unready_dev" || rc=1
echo 1 1 1 0 > "$SYSFS/devices/platform/rkcif_mipi_lvds/compact_test" || rc=1
modprobe ak09915 || rc=1
exit $rc
