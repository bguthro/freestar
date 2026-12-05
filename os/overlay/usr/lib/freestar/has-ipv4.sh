#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Wait up to 120 s for an IPv4 address on wlan0 (station) or uap0 (the AP).
i=0
while [ "$i" -lt 120 ]; do
  for d in wlan0 uap0; do
    ip -4 -o addr show dev "$d" 2>/dev/null | grep -q "inet " && exit 0
  done
  sleep 1
  i=$((i + 1))
done
echo "no IPv4 address on wlan0 or uap0" >&2
exit 1
