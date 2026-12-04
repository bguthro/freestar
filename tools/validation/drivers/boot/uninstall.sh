#!/bin/sh
# SPDX-License-Identifier: GPL-2.0
# On the scope, as root: undo install.sh. rc.local is restored from the saved
# original (its sha256 is checked); the blacklist and the loader are removed.
# /home/pi/seestar-open (our modules, logs) is left for the caller to delete.
set -eu
O=/home/pi/seestar-open
RC=/etc/rc.local
mount -o remount,rw /
trap 'sync; mount -o remount,ro /' EXIT
if [ -f $O/rc.local.orig ]; then
  cat $O/rc.local.orig > $RC
  sha256sum -c $O/rc.local.orig.sha256
else
  echo "no saved rc.local; leaving it" >&2
fi
rm -f /etc/modprobe.d/seestar-open-camera.conf /usr/local/sbin/seestar-open-camera.sh /home/pi/seestar-open/armed
grep -c seestar-open-camera $RC || true
echo "uninstalled"
