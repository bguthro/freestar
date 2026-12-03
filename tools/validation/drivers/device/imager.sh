#!/bin/sh
# SPDX-License-Identifier: GPL-2.0
# On the scope, as root: stop or restart ZWO's app around a conformance test.
# Written from docs/specs/drivers/pwrled_gpio.md, seestar-os commit 460123a.
#
#   imager.sh stop|start
#
# stop:  pause zwoair_daemon.sh (SIGSTOP) and stop zwoair_imager, as swap.sh
#        does, so nothing else writes the drivers under test.
# start: resume the daemon and wait up to 30 s for it to relaunch the imager;
#        exits 1 if the imager is not running afterwards.
# Needs lib.sh in the same directory.
set -u
. "$(dirname "$0")/lib.sh"
case ${1:-} in
  stop) find_daemon; stop_imager ;;
  start)
    find_daemon
    [ -n "$daemon" ] || echo "WARNING: zwoair_daemon.sh not found; nothing will relaunch the imager"
    resume
    pgrep -x zwoair_imager >/dev/null || exit 1 ;;
  *) echo "usage: imager.sh stop|start" >&2; exit 2 ;;
esac
