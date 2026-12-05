#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# On the scope, as root: swap the open ak09915 (magnetometer) in for stock at
# runtime, compare everything a consumer can see, then put stock back.
# Usage: [HOLD_S=N] ak09915_swap.sh OURS_KO (holds N s on ours, imager running)
#         Log: /home/pi/freestar-open/ak09915-swap.log
# (persistent). docs/specs/drivers/ak09915.md; the IIO swap procedure from
# docs/validation/kernel-source.md: imager stopped with its daemon paused,
# the buffer disabled and current_trigger cleared before rmmod (the driver's
# own trigger pins the module).
here=$(cd "$(dirname "$0")" && pwd)
OURS=$(readlink -f "${1:?usage: ak09915_swap.sh OURS_KO}")
O=/home/pi/freestar-open
mkdir -p $O
exec > "$O/ak09915-swap.log" 2>&1
. "$here/lib.sh"

dev() { for d in /sys/bus/iio/devices/iio:device*; do [ "$(cat $d/name 2>/dev/null)" = ak09915 ] && echo $d; done; }
snap() {  # TAG: every consumer-visible attribute, sorted
  d=$(dev); echo "--- snapshot $1 ($d)"
  [ -n "$d" ] || { echo "  NO DEVICE"; return; }
  for f in name sampling_frequency current_timestamp_clock in_mount_matrix \
           in_magn_x_scale in_magn_y_scale in_magn_z_scale \
           buffer/enable buffer/length buffer/watermark trigger/current_trigger \
           scan_elements/*; do
    printf '  %s=%s\n' "$f" "$(cat $d/$f 2>&1 | tr '\n' ' ' | sed 's/ $//')"
  done
  printf '  triggers=%s\n' "$(cat /sys/bus/iio/devices/trigger*/name | tr '\n' ' ')"
}
raw() {  # TAG: three raw reads per axis and the register dump (buffer off)
  d=$(dev); echo "--- raw $1"
  for i in 1 2 3; do
    echo "  x=$(cat $d/in_magn_x_raw 2>&1) y=$(cat $d/in_magn_y_raw 2>&1) z=$(cat $d/in_magn_z_raw 2>&1)"
  done
  echo "  debug_reg_dump: $(cat $d/debug_reg_dump 2>&1 | tr '\n' ' ')"
}
unload() {  # buffer off, trigger cleared, rmmod
  d=$(dev)
  echo 0 > $d/buffer/enable; echo > $d/trigger/current_trigger
  rmmod ak09915; echo "rmmod rc=$?"
}
mark() { echo "freestar: ak09915 swap $1" > /dev/kmsg; }
klog() { echo "--- kernel log since $1"; dmesg | sed -n "/ak09915 swap $1\$/,\$p" | grep -v -E "Clear buffer|wlan|dhd" | sed -E 's/^\[ *[0-9.]+\] /  /'; }

echo "=== ak09915 swap, boot $(cat /proc/sys/kernel/random/boot_id); ours $(sha256sum $OURS | cut -c1-12)"
echo "stock module $(modinfo -F srcversion ak09915) loaded $(cat /sys/module/ak09915/srcversion 2>/dev/null)"
snap stock-imager
find_daemon; stop_imager
echo 0 > $(dev)/buffer/enable
raw stock-idle
unload
mark ours; insmod "$OURS"; echo "insmod ours rc=$?"; sleep 1
klog ours
snap ours-fresh
echo 0 > $(dev)/buffer/enable 2>/dev/null
raw ours-idle
resume
sleep 20
echo "holders: $(holders "$(readlink -f /dev/iio:device1 2>/dev/null || echo /dev/iio:device1)" | tr '\n' ' ')"
snap ours-imager
if [ -n "$HOLD_S" ]; then echo "holding $HOLD_S s on ours"; sleep "$HOLD_S"; fi

echo "=== back to stock"
stop_imager
unload
mark stock; modprobe ak09915; echo "modprobe stock rc=$?"; sleep 1
klog stock
snap stock-fresh
resume
sleep 20
snap stock-after
echo "loaded srcversion $(cat /sys/module/ak09915/srcversion 2>/dev/null) (stock $(modinfo -F srcversion ak09915))"
echo "--- kernel problems"; dmesg | grep -E "Oops|BUG:|WARNING:|Unable to handle" || echo "  none"
echo ALLDONE
