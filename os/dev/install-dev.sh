#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# P2 development install, from a computer, over SSH (owner present):
#   os/dev/install-dev.sh HOST ROOT_SQFS|- [--flash-boot BOOT_IMG]
# ROOT_SQFS '-' skips the root image (for example, to put stock p3 back).
# Copies ROOT_SQFS to the scope's p6:/freestar/roots/ and makes it current,
# then, only with --flash-boot, writes BOOT_IMG to p3 and reads it back.
# Arming a boot is separate: ssh pi@HOST touch /home/pi/freestar/boot-freestar
set -eu
host=$1 sq=$2
img=
[ "${3:-}" = --flash-boot ] && img=${4:?--flash-boot needs a file}
here=$(cd "$(dirname "$0")" && pwd)
sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
size() { wc -c < "$1" | tr -d ' '; }
script=$(base64 < "$here/install-remote.sh" | tr -d '\n')
remote() {
  ssh "pi@$host" "echo $script | base64 -d > /tmp/freestar-install.sh && sudo sh /tmp/freestar-install.sh $*"
}
if [ "$sq" != - ]; then
  v=$(basename "$sq" .sqfs); v=${v#root-}
  remote root "$v" "$(sha "$sq")" "$(size "$sq")" < "$sq"
fi
if [ -n "$img" ]; then
  remote boot "$(sha "$img")" "$(size "$img")" < "$img"
fi
