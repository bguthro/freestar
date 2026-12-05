#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# On the scope, as root: undo install.sh. rc.local is restored from the saved
# original (its sha256 is checked); the blacklist and the loader are removed.
# /home/pi/freestar-open (our modules, logs) is left for the caller to delete.
set -eu
O=/home/pi/freestar-open
RC=/etc/rc.local
mount -o remount,rw /
trap 'sync; mount -o remount,ro /' EXIT
if [ -f $O/rc.local.orig ]; then
  cat $O/rc.local.orig > $RC
  sha256sum -c $O/rc.local.orig.sha256
else
  echo "no saved rc.local; leaving it" >&2
fi
rm -f /etc/modprobe.d/freestar-open-camera.conf /usr/local/sbin/freestar-open-camera.sh /home/pi/freestar-open/armed
grep -c freestar-open-camera $RC || true
echo "uninstalled"
