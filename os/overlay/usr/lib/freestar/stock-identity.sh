#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Give the Freestar host stock's identity, so clients see the same scope:
# SSH host keys, hostname and timezone (docs/research/stock-host-contract.md
# §6, §4). Copies from stock p6 (read-only view) only what is missing, so a
# change made on Freestar is kept.
STOCK=${STOCK:-/run/freestar/stock-p6}
DEST=${DEST:-}
set -e
for k in "$STOCK"/etc/ssh/ssh_host_*_key "$STOCK"/etc/ssh/ssh_host_*_key.pub; do
  [ -f "$k" ] || continue
  t=$DEST/etc/ssh/$(basename "$k")
  [ -e "$t" ] || cp -p "$k" "$t"
done
if [ -f "$STOCK/etc/hostname" ]; then
  h=$(cat "$STOCK/etc/hostname")
  if [ "$(cat "$DEST/etc/hostname" 2>/dev/null)" = localhost ] || [ ! -s "$DEST/etc/hostname" ]; then
    echo "$h" > "$DEST/etc/hostname"
  fi
  grep -qw "$h" "$DEST/etc/hosts" 2>/dev/null || printf '127.0.1.1\t%s\n' "$h" >> "$DEST/etc/hosts"
fi
if [ -f "$STOCK/etc/timezone" ] && [ ! -f "$DEST/etc/freestar-tz-set" ]; then
  cp "$STOCK/etc/timezone" "$DEST/etc/timezone"
  [ -L "$STOCK/etc/localtime" ] && ln -sf "$(readlink "$STOCK/etc/localtime")" "$DEST/etc/localtime"
  : > "$DEST/etc/freestar-tz-set"
fi
