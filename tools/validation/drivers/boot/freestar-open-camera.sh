#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Boot-time loader for the open camera drivers (imx462, video_rkcif).
# Installed as /usr/local/sbin/freestar-open-camera.sh and run from rc.local,
# before rc.local loads video_rkisp. /etc/modprobe.d/freestar-open-camera.conf
# blacklists the two modules, so udev no longer autoloads stock's.
#
# Stock is loaded on every boot, unless OPEN_DIR/armed exists. In that case
# the arm file is deleted (and synced) first, then ours are loaded, each
# falling back to stock if its insmod fails. So one arming covers exactly one
# boot: if ours hang the boot, a power cycle comes back on stock.
#
# Runtime reload of the camera stack is unsafe (it took the unit offline on
# 2026-12-03, docs/validation/kernel-source.md), so this is the test path.
OPEN_DIR=${OPEN_DIR:-/home/pi/freestar-open}
MEDIA_DIR=${MEDIA_DIR:-/lib/modules/$(uname -r)/kernel/drivers/media}
BOOT_ID_FILE=${BOOT_ID_FILE:-/proc/sys/kernel/random/boot_id}
WAIT_S=${WAIT_S:-20}
boot=$(cat "$BOOT_ID_FILE" 2>/dev/null)

# /home/pi is mounted from fstab with nofail, so rc.local can run before it is
# (OBSERVED 2026-12-04: mounted at 4.3 s, loader at about 3.3 s). Wait for it.
i=0
while [ ! -d "$OPEN_DIR" ] && [ $i -lt $((WAIT_S * 10)) ]; do
  sleep 0.1
  i=$((i + 1))
done

log() {
  echo "freestar-open-camera: $*"
  [ -d "$OPEN_DIR" ] && echo "$boot $*" >> "$OPEN_DIR/boot.log"
}

which=stock
if [ -e "$OPEN_DIR/armed" ]; then
  rm -f "$OPEN_DIR/armed"
  sync
  which=ours
  log "armed: arm file consumed; loading ours"
fi

# load NAME STOCK_KO
load() {
  if [ "$which" = ours ] && [ -f "$OPEN_DIR/$1.ko" ]; then
    for d in $(modinfo -F depends "$OPEN_DIR/$1.ko" | tr ',' ' '); do
      modprobe "$d"
    done
    if insmod "$OPEN_DIR/$1.ko"; then
      log "$1: ours $(sha256sum "$OPEN_DIR/$1.ko" 2>/dev/null | cut -c1-12)"
      return 0
    fi
    log "$1: ours failed to load; fell back to stock"
  fi
  for d in $(modinfo -F depends "$2" | tr ',' ' '); do
    modprobe "$d"
  done
  if insmod "$2"; then
    log "$1: stock"
  else
    log "$1: stock insmod FAILED"
  fi
}

load imx462 "$MEDIA_DIR/i2c/imx462.ko"
load video_rkcif "$MEDIA_DIR/platform/rockchip/cif/video_rkcif.ko"

# On a boot with ours, record how far the boot got, on persistent storage:
# an armed boot on 2026-12-04 loaded ours and never reached the network,
# with no pstore record. Detached, so rc.local is not held up.
if [ "$which" = ours ] && [ -d "$OPEN_DIR" ]; then
  snap="$OPEN_DIR/snapshot-$boot.txt"
  (
    for t in ${SNAP_TIMES:-0 60 180}; do
      sleep $(( ${SNAP_DELAY_S:-1} * t ))
      {
        echo "=== uptime $(cut -d' ' -f1 /proc/uptime 2>/dev/null)"
        ps -eo pid,stat,wchan:24,args 2>/dev/null | grep -v -E "\[|ps -eo" | head -60
        lsmod 2>/dev/null | head -40
        ip -brief addr 2>/dev/null
        dmesg 2>/dev/null | grep -v -E "Clear buffer|wlan|dhd" | tail -60
      } >> "$snap" 2>&1
      sync
    done
    echo END >> "$snap"
    sync
  ) </dev/null >/dev/null 2>&1 &
fi
exit 0
