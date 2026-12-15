#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Apply the time zone the guider asked for with pi_set_time. The guider (user pi) writes the zone name to the request file;
# this runs as root from freestar-timezone.path. The name is checked against the zoneinfo directory and never reaches a
# shell as anything but a quoted word. ZONEINFO, ETC and REQUEST are overridden by the test.
ZONEINFO=${ZONEINFO:-/usr/share/zoneinfo}
ETC=${ETC:-/etc}
REQUEST=${REQUEST:-/home/pi/freestar/timezone-request}
[ -f "$REQUEST" ] || exit 0
zone=$(head -c 80 "$REQUEST")
rm -f "$REQUEST"
case "$zone" in
  ''|*[!A-Za-z0-9_+/-]*|/*|*..*) echo "freestar-timezone: refused a bad zone name" >&2; exit 0 ;;
esac
[ -f "$ZONEINFO/$zone" ] || { echo "freestar-timezone: no such zone" >&2; exit 0; }
ln -sf "$ZONEINFO/$zone" "$ETC/localtime"
printf '%s\n' "$zone" > "$ETC/timezone"
: > "$ETC/freestar-tz-set"
