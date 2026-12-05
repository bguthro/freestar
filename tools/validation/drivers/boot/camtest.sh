#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# On the scope, as root: test the loaded camera drivers (stock or ours) without
# unloading anything. Imager and file server stopped (lib.sh), arm closed.
# Usage: camtest.sh TAG   Log: /home/pi/freestar-open/camtest-TAG.log (persistent).
# Checks: which modules are loaded (srcversion), probe messages, media graph,
# sensor controls, a short-exposure capture (frame stats and interval), and a
# long exposure past the 3 s slave threshold (master GPIO, XHS PWM, hrtimer,
# frame interval; expected period = exposure x 29 us, imx462-zwo-delta.md).
here=$(cd "$(dirname "$0")" && pwd)
O=/home/pi/freestar-open
mkdir -p $O
exec > "$O/camtest-${1:?tag}.log" 2>&1
. "$here/lib.sh"
LONG=110000                       # lines; > L3 = 101252, period ~3190 ms
node() { for n in /sys/class/video4linux/*; do [ "$(cat $n/name)" = "$1" ] && echo /dev/${n##*/}; done; }

echo "=== $1 boot $(cat /proc/sys/kernel/random/boot_id) up $(cut -d' ' -f1 /proc/uptime)"
tail -3 $O/boot.log 2>/dev/null
for m in imx462 video_rkcif; do
  echo "$m srcversion loaded $(cat /sys/module/$m/srcversion 2>/dev/null) stock $(modinfo -F srcversion $m) ours $(modinfo -F srcversion $O/$m.ko 2>/dev/null)"
done
echo "--- probe messages"; dmesg | grep -i -E "imx462|rkcif|Module HWID|sensor offset|driver version" | head -30
SUB=$(node "m00_f_imx462 5-001a"); VID=$(node stream_cif_mipi_id1)
echo "sensor $SUB video $VID"
[ -n "$SUB" ] && [ -n "$VID" ] || { echo "ABORT: camera nodes missing"; echo ALLDONE; exit 1; }

stopped_fs=; stopped_ble=
find_daemon; stop_imager; stop_holders eaf
media-ctl -d /dev/media0 -p > $O/graph-$1.txt 2>&1; echo "graph saved ($(wc -l < $O/graph-$1.txt) lines)"
v4l2-ctl -d $SUB -l > $O/ctrls-$1.txt 2>&1; cat $O/ctrls-$1.txt

cap() {  # TAG EXPOSURE COUNT SKIP TIMEOUT_S
  v4l2-ctl -d $SUB --set-ctrl exposure=$2
  timeout $5 v4l2-ctl -d $VID --set-fmt-video=width=1920,height=1080,pixelformat=RG12 \
    --stream-mmap=4 --stream-count=$3 --stream-skip=$4 --stream-to=/tmp/cap_$1.raw --verbose 2>&1 \
    | grep -o -E "seq: *[0-9]+.*ts: *[0-9.]+" > /tmp/ts_$1.txt
  echo "capture rc=$? frames(ts)=$(wc -l < /tmp/ts_$1.txt)"
  python3 - $1 <<'PY'
import sys, re, numpy as np
t = sys.argv[1]
ts = [float(re.search(r"ts: *([0-9.]+)", l).group(1)) for l in open("/tmp/ts_%s.txt" % t)]
if len(ts) > 1:
    d = np.diff(ts) * 1000
    print("interval ms: mean %.1f min %.1f max %.1f" % (d.mean(), d.min(), d.max()))
d = np.fromfile("/tmp/cap_%s.raw" % t, dtype="<u2")
n = d.size // (1920 * 1080)
for i in range(n):
    f = d[i * 1920 * 1080:(i + 1) * 1920 * 1080]
    print("frame %d mean %.2f std %.2f min %d max %d" % (i, f.mean(), f.std(), f.min(), f.max()))
PY
  rm -f /tmp/cap_$1.raw
}
echo "--- short exposure (1000 lines)"; cap short 1000 8 2 30
echo "--- long exposure ($LONG lines)"
( for i in $(seq 1 12); do sleep 1
    echo "t+$i master79=$(cat /sys/class/gpio/gpio79/value 2>/dev/null || grep -E 'gpio-79 ' /sys/kernel/debug/gpio | awk '{print $NF}') hrtimer=$(grep -c imx462_hrtimer /proc/timer_list) pwm=$(grep -A3 ff440010 /sys/kernel/debug/pwm | grep -o -E 'enabled|disabled' | head -1)"
  done ) &
cap long $LONG 3 0 40
wait
echo "--- after long: hrtimer=$(grep -c imx462_hrtimer /proc/timer_list) pwm=$(grep -A3 ff440010 /sys/kernel/debug/pwm | grep -o -E 'enabled|disabled' | head -1)"
v4l2-ctl -d $SUB --set-ctrl exposure=1000

resume; restart_holders eaf
sleep 20
echo "--- imager after 20 s: $(imager_pids | tr '\n' ' ')"
for p in /proc/[0-9]*; do f=$(ls -l $p/fd 2>/dev/null | grep -o -E "$VID|$SUB" | sort -u | tr '\n' ' '); [ -n "$f" ] && echo "holder ${p#/proc/} $(cat $p/comm): $f"; done
echo "--- kernel problems"; dmesg | grep -E "Oops|BUG:|WARNING:|Unable to handle|hrtimer: interrupt took" || echo "  none"
echo ALLDONE
