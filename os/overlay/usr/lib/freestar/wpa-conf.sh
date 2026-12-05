#!/bin/sh
# SPDX-License-Identifier: GPL-2.0
# The Wi-Fi station's configuration: a copy of stock's, made once per boot.
# Debian 13's wpa_supplicant rewrites its file on a save (ZWO's network.sh
# runs wpa_cli save), adding lines stock's wpa_supplicant rejects: on
# 2026-12-05 it added "mesh_fwding=1" to /home/pi/wpa_supplicant.conf, and
# stock could no longer join the network. So the host never runs on stock's
# file. Saves made under Freestar last until reboot (P2; write-back is P3).
SRC=${SRC:-/home/pi/wpa_supplicant.conf}
DST=${DST:-/run/freestar/wpa_supplicant.conf}
set -eu
[ -e "$DST" ] && exit 0
mkdir -p "$(dirname "$DST")"
umask 077
cp "$SRC" "$DST.tmp"
mv "$DST.tmp" "$DST"
