#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Where Wi-Fi finds its firmware (P3 Task 11). Run by early-modules.sh, after
# the try-open list is in /run and before bcmdhd loads.
#
# 1. Freestar's own copy of the unit's firmware files, p6:/freestar/firmware/,
#    is made from stock p6's /lib/firmware when it is missing or fails its
#    SHA256SUMS: every file in the manifest (a missing one means no copy),
#    written aside, synced, then moved into place.
# 2. /run/freestar/wifi-firmware (where /vendor/etc/firmware points) is set
#    to the copy for a boot whose try-open lists wifi-firmware and whose copy
#    checks out; otherwise to stock p6's /lib/firmware, as before.
# Never fails: Wi-Fi is the only way in, and stock's files are always there.
STOCK=${STOCK:-/run/freestar/stock-p6}
SYSTEM=${SYSTEM:-/run/freestar/system}
MANIFEST=${MANIFEST:-/usr/lib/freestar/wifi-firmware.manifest}
LINK=${LINK:-/run/freestar/wifi-firmware}
TRYOPEN=${TRYOPEN:-/run/freestar/try-open}
src=$STOCK/lib/firmware
dst=$SYSTEM/firmware

files() { sed 's/#.*//' "$MANIFEST" | awk '$1 == "file" { print $2, $3 }'; }
links() { sed 's/#.*//' "$MANIFEST" | awk '$1 == "link" { print $2, $3 }'; }

good() {  # the copy has every manifest file, and its own sums check out
  [ -f "$dst/SHA256SUMS" ] || return 1
  files | while read -r name _; do grep -q "  $name\$" "$dst/SHA256SUMS" || exit 1; done || return 1
  (cd "$dst" && sha256sum -c --quiet SHA256SUMS >/dev/null 2>&1)
}

copy() {
  new=$dst.new
  rm -rf "$new" && mkdir -p "$new" || return 1
  files | while read -r name want; do
    [ -f "$src/$name" ] || { echo "wifi-firmware: $src/$name missing; no copy" >&2; exit 1; }
    cp -L "$src/$name" "$new/$name" || exit 1
    have=$(sha256sum "$new/$name" | cut -d' ' -f1)
    [ "$have" = "$want" ] || echo "wifi-firmware: $name differs from the manifest ($have); keeping the unit's own" >&2
    echo "$have  $name" >> "$new/SHA256SUMS"
  done || { rm -rf "$new"; return 1; }
  links | while read -r name target; do ln -s "$target" "$new/$name" || exit 1; done ||
    { rm -rf "$new"; return 1; }
  sync
  rm -rf "$dst" && mv "$new" "$dst" && sync
}

if ! good; then
  copy && good && echo "wifi-firmware: copied the unit's files to $dst"
fi

mkdir -p "$(dirname "$LINK")"
if [ -f "$TRYOPEN" ] && grep -qx wifi-firmware "$TRYOPEN" && good; then
  ln -sfn "$dst" "$LINK"
  echo "wifi-firmware: ours ($dst), this boot only"
else
  ln -sfn "$src" "$LINK"
fi
exit 0
