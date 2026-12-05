#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# On the scope, as root: arm the next boot (only that one) to load our camera
# drivers. Usage: arm.sh IMX462_KO VIDEO_RKCIF_KO
set -eu
O=/home/pi/freestar-open
[ $# -eq 2 ] || { echo "usage: arm.sh IMX462_KO VIDEO_RKCIF_KO" >&2; exit 2; }
[ -x /usr/local/sbin/freestar-open-camera.sh ] || { echo "ABORT: run install.sh first" >&2; exit 1; }
mkdir -p $O
put() {  # SRC DEST: copy unless SRC already is DEST
  [ "$(readlink -f "$1")" = "$(readlink -f "$2")" ] || install -m 644 "$1" "$2"
}
put "$1" $O/imx462.ko
put "$2" $O/video_rkcif.ko
touch $O/armed
sync
sha256sum $O/imx462.ko $O/video_rkcif.ko | cut -c1-12,65-
echo "armed for the next boot only"
