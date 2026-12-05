#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# On the scope, as root, from the directory holding this file: install the
# open-camera boot loader. Changes the read-only root filesystem (remounted rw
# only for the writes):
#   /etc/modprobe.d/freestar-open-camera.conf   (blacklist imx462, video_rkcif)
#   /usr/local/sbin/freestar-open-camera.sh     (the loader)
#   /etc/rc.local                              (one line before the rkisp insmod)
# The original rc.local is saved first to /home/pi/freestar-open/rc.local.orig.
# Undo with uninstall.sh. Until a boot is armed (arm.sh), stock loads.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
O=/home/pi/freestar-open
RC=/etc/rc.local
LINE='sh /usr/local/sbin/freestar-open-camera.sh || modprobe -a imx462 video_rkcif'
ANCHOR='insmod $zwo_drv_path/media/platform/rockchip/isp/video_rkisp.ko'
mkdir -p $O
grep -qxF "$ANCHOR" $RC || { echo "ABORT: rc.local has no rkisp insmod line" >&2; exit 1; }
if grep -qF freestar-open-camera $RC; then
  echo "rc.local already has the loader line"
else
  cp -p $RC $O/rc.local.orig
  sha256sum $RC > $O/rc.local.orig.sha256
fi
mount -o remount,rw /
trap 'sync; mount -o remount,ro /' EXIT
install -m 644 "$here/freestar-open-camera.conf" /etc/modprobe.d/freestar-open-camera.conf
install -m 755 "$here/freestar-open-camera.sh" /usr/local/sbin/freestar-open-camera.sh
if ! grep -qF freestar-open-camera $RC; then
  awk -v a="$ANCHOR" -v l="$LINE" '$0 == a && !done { print l; done = 1 } { print }' $RC > $RC.new
  cat $RC.new > $RC
  rm -f $RC.new
fi
echo "installed:"; grep -n -F -e freestar-open-camera -e "$ANCHOR" $RC
