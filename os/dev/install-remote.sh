#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# On-scope half of the P2 development install (run as root by install-dev.sh,
# data on stdin). docs/superpowers/plans/2026-12-04-freestar-p2-first-boot.md, Task 5.
#   install-remote.sh root VERSION SHA256 SIZE   root image -> /freestar/roots/VERSION.sqfs,
#                                                then /freestar/current = VERSION
#   install-remote.sh boot SHA256 SIZE           boot.img -> p3, read back and compared
# Stock p6 is mounted read-only; it is remounted read-write only around the
# copy, and read-only again on every exit. Nothing outside /freestar is
# written. The only block device ever named is p3, checked by its GPT name.
# $R (default empty) is the scope's / for tests.
set -eu
R=${R:-}
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum | cut -d' ' -f1; else shasum -a 256 | cut -d' ' -f1; fi; }

case $1 in
root)
  v=$2 want=$3 size=$4
  case $v in *[!A-Za-z0-9._-]*|'') echo "error: bad version '$v'" >&2; exit 2;; esac
  avail=$(df -B1 --output=avail "$R/" | tail -1)
  if [ "$avail" -lt $((size + 100 * 1024 * 1024)) ]; then
    echo "error: not enough space on p6: $avail bytes free, need $size + 100 MiB" >&2; exit 1
  fi
  trap 'sync; mount -o remount,ro "$R/"' EXIT
  mount -o remount,rw "$R/"
  d=$R/freestar
  mkdir -p "$d/roots"
  tmp=$d/roots/.$v.sqfs.tmp
  head -c "$size" > "$tmp"
  got=$(sha < "$tmp")
  if [ "$got" != "$want" ]; then
    rm -f "$tmp"; echo "error: sha256 mismatch on the scope: $got" >&2; exit 1
  fi
  mv -f "$tmp" "$d/roots/$v.sqfs"
  echo "$v" > "$d/.current.tmp" && mv -f "$d/.current.tmp" "$d/current"
  rm -f "$d/tries"  # a new release starts at zero tries, as `freestar install` does
  echo "installed $v (sha256 OK)"
  ;;
boot)
  want=$2 size=$3
  dev=$R/dev/mmcblk0p3
  grep -qx 'PARTNAME=boot' "$R/sys/class/block/mmcblk0p3/uevent" ||
    { echo "error: mmcblk0p3 is not the boot partition" >&2; exit 1; }
  psize=$(blockdev --getsize64 "$dev")
  [ "$size" -le "$psize" ] || { echo "error: image ($size) is larger than p3 ($psize)" >&2; exit 1; }
  tmp=$(mktemp)
  trap 'rm -f "$tmp"' EXIT
  head -c "$size" > "$tmp"
  [ "$(sha < "$tmp")" = "$want" ] || { echo "error: sha256 mismatch on the scope before writing" >&2; exit 1; }
  dd if="$tmp" of="$dev" bs=1M conv=fsync,notrunc 2>/dev/null
  sync
  got=$(head -c "$size" "$dev" | sha)
  [ "$got" = "$want" ] || { echo "error: p3 read back $got, expected $want" >&2; exit 1; }
  echo "p3 written; read back OK ($want)"
  ;;
*) echo "usage: install-remote.sh root VERSION SHA256 SIZE | boot SHA256 SIZE" >&2; exit 2;;
esac
