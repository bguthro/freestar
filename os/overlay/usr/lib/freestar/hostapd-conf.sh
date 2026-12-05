#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# hostapd's configuration, from stock's (ZWO writes /home/pi/wlan0.conf, and
# may rewrite it before restarting hostapd). Debian 13's hostapd rejects the
# lowercase country_code stock's accepted (OBSERVED 2026-12-05), so the copy
# upper-cases it. ZWO's file is never changed. Run before every start.
SRC=${SRC:-/home/pi/wlan0.conf}
DST=${DST:-/run/freestar/hostapd.conf}
set -eu
mkdir -p "$(dirname "$DST")"
umask 077
awk 'index($0, "country_code=") == 1 { print "country_code=" toupper(substr($0, 14)); next } { print }' \
  "$SRC" > "$DST.tmp"
mv "$DST.tmp" "$DST"
