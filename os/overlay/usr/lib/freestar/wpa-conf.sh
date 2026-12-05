#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The Wi-Fi station's configuration (ExecStartPre of freestar-wifi.service,
# so on every start, including ZWO's restarts). Debian 13's wpa_supplicant
# rewrites its file on a save, adding lines stock's rejects (2026-12-05:
# "mesh_fwding=1" in /home/pi/wpa_supplicant.conf, and stock could no longer
# join the network). So the host runs on a /run copy, and:
# 1. saves made in the copy go back to p5 first, in stock's form (P3);
# 2. then p5 is copied afresh, so an edit ZWO's script made to p5 directly
#    is what the restarted wpa_supplicant reads.
SRC=${SRC:-/home/pi/wpa_supplicant.conf}
DST=${DST:-/run/freestar/wpa_supplicant.conf}
PREV=${PREV:-/home/pi/freestar/wpa_supplicant.conf.prev}
WRITEBACK=${WRITEBACK:-/usr/bin/freestar wpa-writeback}
set -eu
if [ -e "$DST" ] && ! $WRITEBACK "$DST" "$SRC" "$DST.base" "$PREV"; then
  echo "wpa-conf: write-back to $SRC failed; keeping this boot's copy" >&2
  exit 0
fi
mkdir -p "$(dirname "$DST")"
umask 077
cp "$SRC" "$DST.tmp" && mv "$DST.tmp" "$DST"
cp "$SRC" "$DST.base.tmp" && mv "$DST.base.tmp" "$DST.base"
