#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The camera hand-over switch (docs/superpowers/specs/2026-12-14-switch-over-design.md).
#   handover.sh on       Freestar takes the camera: the stock world restarts without camera nodes, then the camera, optics,
#                        stack and view daemons start, and the front answers the camera methods (and the image socket) itself.
#   handover.sh off      back to the stock imager owning the camera, as before.
#   handover.sh status   "on" or "off", then the daemons' states.
#   handover.sh record on|off|status
#                        Debug only: the front records the decrypted app session, bodies included, to a private file under
#                        /home/pi/freestar/recordings while the flag exists at its start. on and off restart the front (connected
#                        clients are dropped); a Freestar boot only. The flag is under /run, so a reboot ends the recording. docs/superpowers/specs/2026-12-15-app-session-recorder-design.md
# Run by units, not by hand:
#   handover.sh start    freestar-handover.service, at boot while the flag exists and the release is confirmed.
#   handover.sh claim    freestar-camerad.service, before it starts: stop the stock world, which holds the camera, unless the flag
#                        is set (then the stock world already runs without the camera nodes and stays).
#   handover.sh release  freestar-stock-world.service, before it starts: stop the camera daemons, unless the flag is set.
# claim and release replace a static Conflicts= between the two units, which would stop the stock world again whenever the camera
# service started. (An empty Conflicts= in a drop-in does not clear it: checked on the unit, systemd 257.)
# on is refused (exit 1) unless this is a Freestar boot and the release is confirmed: the switch must never be the first thing a
# bad release does. At boot an unconfirmed release drops the flag instead and the stock world gets its camera back.
set -u
FLAG=${HANDOVER_FLAG:-/home/pi/freestar/camera-handover}
RECORD_FLAG=${RECORD_FLAG:-/run/freestar/record-session}
ENABLED=${ENABLED:-/home/pi/freestar/enabled}
PENDING=${PENDING:-/run/freestar/system/pending}
STOCK=freestar-stock-world.service
OWNERS="freestar-viewd.service freestar-stackd.service freestar-opticsd.service freestar-camerad.service freestar-alpaca.service"
DAEMONS="freestar-camerad.service freestar-opticsd.service freestar-stackd.service freestar-viewd.service freestar-alpaca.service"

# Only act on a unit that is running: systemctl from a start hook must not wait on a transaction that has nothing to do.
active() { systemctl is-active --quiet "$1"; }

case "${1:-}" in
  on)
    [ -e "$ENABLED" ] || { echo "handover: this is not a Freestar boot ($ENABLED is missing); refused" >&2; exit 1; }
    [ ! -e "$PENDING" ] || { echo "handover: the release is not confirmed yet; wait for freestar status to say CONFIRMED; refused" >&2; exit 1; }
    # already on and running: nothing to do (a second restart of the stock world would drop every connected client)
    if [ -e "$FLAG" ] && active freestar-camerad.service && active freestar-opticsd.service && active freestar-stackd.service && active freestar-viewd.service; then
      active freestar-alpaca.service || systemctl start freestar-alpaca.service
      exit 0
    fi
    mkdir -p "$(dirname "$FLAG")" && : > "$FLAG" || exit 1
    systemctl restart "$STOCK"
    # shellcheck disable=SC2086
    systemctl start $DAEMONS
    ;;
  start)
    [ -e "$FLAG" ] || exit 0
    if [ ! -e "$ENABLED" ] || [ -e "$PENDING" ]; then
      echo "handover: the release is not confirmed; the hand-over is switched off and the stock world gets its camera back" >&2
      rm -f "$FLAG"
      systemctl restart "$STOCK"
      exit 0
    fi
    # shellcheck disable=SC2086
    systemctl start $DAEMONS
    ;;
  off)
    rm -f "$FLAG"
    # shellcheck disable=SC2086
    systemctl stop $OWNERS
    systemctl restart "$STOCK"
    ;;
  claim)
    [ -e "$FLAG" ] && exit 0
    active "$STOCK" && systemctl stop "$STOCK"
    ;;
  release)
    [ -e "$FLAG" ] && exit 0
    for u in $OWNERS; do
      if active "$u"; then
        # shellcheck disable=SC2086
        systemctl stop $OWNERS
        break
      fi
    done
    ;;
  status)
    if [ -e "$FLAG" ]; then echo on; else echo off; fi
    for u in $DAEMONS; do echo "$u: $(systemctl is-active "$u" 2>/dev/null || true)"; done
    ;;
  record)
    case "${2:-}" in
      on|off)
        [ -e "$ENABLED" ] || { echo "handover: this is not a Freestar boot ($ENABLED is missing); refused" >&2; exit 1; }
        if [ "$2" = on ]; then
          mkdir -p "$(dirname "$RECORD_FLAG")" && : > "$RECORD_FLAG" || exit 1
        else
          rm -f "$RECORD_FLAG"
        fi
        # the front reads the flag once, at start; restarting it drops every connected client
        if active freestar-front.service; then
          echo "handover: restarting the front so the recording is $2; connected clients are dropped"
          systemctl restart freestar-front.service
        fi
        ;;
      status) if [ -e "$RECORD_FLAG" ]; then echo on; else echo off; fi ;;
      *) echo "usage: handover.sh record on|off|status" >&2; exit 2 ;;
    esac
    ;;
  *)
    echo "usage: handover.sh on|off|status|record" >&2
    exit 2
    ;;
esac
exit 0
