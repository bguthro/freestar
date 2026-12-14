#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The camera hand-over switch (docs/superpowers/specs/2026-12-14-switch-over-design.md).
#   handover.sh on       Freestar takes the camera: the stock world restarts without camera nodes, then the camera, stack and view
#                        daemons start, and the front answers the camera methods (and the image socket) itself.
#   handover.sh off      back to the stock imager owning the camera, as before.
#   handover.sh status   "on" or "off", then the three daemons states.
#   handover.sh start    what freestar-handover.service runs at boot while the flag exists (not run by hand).
# Refused (exit 1) unless this is a Freestar boot and the release is confirmed: the switch must never be the first thing a bad
# release does. The drop-in clears the camera units Conflicts= with the stock world, which would otherwise stop the daemons when the
# stock world restarts.
set -u
FLAG=${HANDOVER_FLAG:-/home/pi/freestar/camera-handover}
ENABLED=${ENABLED:-/home/pi/freestar/enabled}
PENDING=${PENDING:-/run/freestar/system/pending}
DROPIN_DIR=${DROPIN_DIR:-/run/systemd/system/freestar-camerad.service.d}
DAEMONS="freestar-camerad.service freestar-stackd.service freestar-viewd.service"

dropin() {
  mkdir -p "$DROPIN_DIR" && printf '[Unit]\nConflicts=\n' > "$DROPIN_DIR/handover.conf"
}

case "${1:-}" in
  on)
    [ -e "$ENABLED" ] || { echo "handover: this is not a Freestar boot ($ENABLED is missing); refused" >&2; exit 1; }
    [ ! -e "$PENDING" ] || { echo "handover: the release is not confirmed yet; wait for freestar status to say CONFIRMED; refused" >&2; exit 1; }
    mkdir -p "$(dirname "$FLAG")" && : > "$FLAG" && dropin || exit 1
    systemctl daemon-reload
    systemctl restart freestar-stock-world.service
    # shellcheck disable=SC2086
    systemctl start $DAEMONS
    ;;
  start)
    # at boot: the drop-in lives in /run, so it is made again; the stock world has already started without the nodes
    [ -e "$FLAG" ] || exit 0
    dropin || exit 1
    systemctl daemon-reload
    # shellcheck disable=SC2086
    systemctl start $DAEMONS
    ;;
  off)
    rm -f "$FLAG" "$DROPIN_DIR/handover.conf"
    rmdir "$DROPIN_DIR" 2>/dev/null
    systemctl daemon-reload
    systemctl stop freestar-viewd.service freestar-stackd.service freestar-camerad.service
    systemctl restart freestar-stock-world.service
    ;;
  status)
    if [ -e "$FLAG" ]; then echo on; else echo off; fi
    for u in $DAEMONS; do echo "$u: $(systemctl is-active "$u" 2>/dev/null || true)"; done
    ;;
  *)
    echo "usage: handover.sh on|off|status" >&2
    exit 2
    ;;
esac
exit 0
