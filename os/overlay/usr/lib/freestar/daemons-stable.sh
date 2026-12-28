#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Before a release is confirmed (freestar-confirm.service): the updater and the guider are up and stay up. Without them a release is only
# reachable over SSH, and a daemon can report READY and then crash, so both are looked at again after a wait. Failing leaves the release
# unconfirmed, and it rolls back.
# Only a new release is watched: the hand-over waits for the confirm step on every boot.
[ -e "${PENDING:-/run/freestar/system/pending}" ] || exit 0
wait=${SETTLE_S:-90}
UNITS="freestar-updater freestar-guider"
restarts() { systemctl show -p NRestarts --value "$1"; }
up() { systemctl is-active --quiet "$1" || { echo "$1 is not running" >&2; exit 1; }; }

before=
for u in $UNITS; do
  up "$u"
  before="$before $u=$(restarts "$u")"
done
sleep "$wait"
for u in $UNITS; do
  up "$u"
  case "$before " in
    *" $u=$(restarts "$u") "*) ;;
    *) echo "$u restarted while being watched" >&2; exit 1 ;;
  esac
done
