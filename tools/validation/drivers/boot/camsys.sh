#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# On the scope, as root: exercise the imx462 sysfs attributes cam_s_off,
# cam_s_cg and cam_s_pwr (docs/specs/drivers/imx462-zwo-delta.md, "sysfs")
# on whichever imx462 is loaded, with the arm closed (dark frames). The imager
# is stopped (lib.sh) and resumed at the end; the attributes are write-only,
# so the imager's own values are only restored by a reboot afterwards.
# Usage: camsys.sh TAG   Log: /home/pi/freestar-open/camsys-TAG.log
here=$(cd "$(dirname "$0")" && pwd)
O=/home/pi/freestar-open
A=/sys/bus/i2c/devices/5-001a
mkdir -p $O
exec > "$O/camsys-${1:?tag}.log" 2>&1
. "$here/lib.sh"
node() { for n in /sys/class/video4linux/*; do [ "$(cat $n/name)" = "$1" ] && echo /dev/${n##*/}; done; }
SUB=$(node "m00_f_imx462 5-001a"); VID=$(node stream_cif_mipi_id1)
echo "=== $1 boot $(cat /proc/sys/kernel/random/boot_id)"; tail -2 $O/boot.log
stopped_fs=; stopped_ble=
find_daemon; stop_imager; stop_holders eaf
v4l2-ctl -d $SUB --set-ctrl exposure=1000 --set-ctrl analogue_gain=0

cap() {  # LABEL: 6 frames, skip 2, print the mean and std of the 4 kept
  timeout 20 v4l2-ctl -d $VID --set-fmt-video=width=1920,height=1080,pixelformat=RG12 \
    --stream-mmap=4 --stream-count=6 --stream-skip=2 --stream-to=/tmp/camsys.raw >/dev/null 2>&1
  rc=$?
  python3 - "$1" $rc <<'PY'
import sys, numpy as np
d = np.fromfile("/tmp/camsys.raw", dtype="<u2")
n = d.size // (1920 * 1080)
f = d[:n * 1920 * 1080].reshape(n, 1080, 1920)[:, 100:980, 100:1820] >> 4 if n else None
print("%-24s rc=%s frames=%d" % (sys.argv[1], sys.argv[2], n) +
      ("  mean12 %.2f std12 %.2f" % (f.mean(), f.std()) if n else ""))
PY
  rm -f /tmp/camsys.raw
}
# The ring buffer is full of rkcif messages, so count from a kmsg marker.
n=0
m() { n=$((n + 1)); echo "camsys-mark-$n" > /dev/kmsg; }
k() { dmesg | sed -n "/camsys-mark-$n\$/,\$p" | grep -E "imx462" | sed -E "s/^\[ *[0-9.]+\] //" | sed "s/^/    dmesg: /"; }

echo "--- cam_s_off (each write, then a capture; a stream start replays it)"
cap "baseline"
for v in 0 30 100 200 255 256 300 511 -1 512 abc 64; do
  m; echo "$v" > $A/cam_s_off; echo "write $v rc=$?"; sleep 0.2; k
  cap "off=$v"
done
echo "--- cam_s_cg (off 64)"
for v in 0 1 0 2; do
  m; echo "$v" > $A/cam_s_cg; echo "write $v rc=$?"; sleep 0.2; k
  cap "cg=$v"
done
echo "--- cam_s_pwr"
for v in 0 1 7; do
  m; echo "$v" > $A/cam_s_pwr; echo "write $v rc=$?"; sleep 0.2; k
  sleep 1
done
cap "after pwr 0,1"
echo 30 > $A/cam_s_off; echo 0 > $A/cam_s_cg
resume; restart_holders eaf
sleep 15
echo "--- imager after 15 s: $(imager_pids | tr '\n' ' ')"
echo "--- kernel problems"; dmesg | grep -E "Oops|BUG:|WARNING:|Unable to handle" || echo "  none"
echo ALLDONE
