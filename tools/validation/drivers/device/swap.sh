#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# On the scope, as root: replace a loaded ZWO misc driver with stock or ours.
# --stop-holders written from docs/specs/drivers/eaf.md, freestar commit c6a2e77.
#
#   swap.sh MODULE stock|ours [OURS_KO] [--stop-holders]
#
# MODULE: eaf | pwrled_gpio | pwm_gpio. OURS_KO defaults to /tmp/ours/MODULE.ko.
# Steps: pause zwoair_daemon.sh (SIGSTOP; it restarts the imager every 2 s),
# stop zwoair_imager, check nothing else holds the device node, rmmod, insmod,
# check the node is back, resume the daemon and wait for the imager.
# If loading fails, the stock module is loaded again from its rc.local path.
# Other holders make the script stop before rmmod; it does not kill them.
# OBSERVED 2026-12-02: the sudo wrapper of zwoair_file_server (launched by the
# imager, inheriting its descriptors) holds eaf-misc and pwm-gpio-misc, and
# air_ble holds pwm-gpio-misc. So only pwrled_gpio swaps without a holder
# procedure.
#
# --stop-holders (eaf, pwm_gpio): after stopping the imager, also stop the
# file server (its sudo wrapper and child) and, for pwm_gpio, air_ble. Abort
# (restarting them) if the node is still held. After the swap and the imager's
# return, wait up to 30 s for the imager to relaunch the file server, else
# start it detached as the imager does; restart air_ble as pi from its cwd.
# Prints every holder's state at the end; exit 1 if one is not running.
# Without the flag, behaviour is unchanged.
# pwm_gpio: any reload probes all 14 seestar-gpios lines as inputs, and the
# imager re-drives channels 1-4 but not 7 ('esp') (Ruling 12, OBSERVED
# 2026-12-02). Channel 7 enables the mount controller (OBSERVED 2026-12-03).
# So the lines are saved before rmmod (pwm_restore.py snapshot), channels 6-13
# that were outputs are restored right after insmod (restore --early), and
# after the imager is back everything is checked again (pwm_restore.py
# restore: re-checks every 2 s for up to 30 s, stopping early
# once all 14 match; never drives 1-5; WARNING and exit 1 if a difference
# remains).
# Needs lib.sh (pause/stop/resume and holder helpers) in the same directory,
# and for pwm_gpio also pwm_restore.py.
set -u
usage() { echo "usage: swap.sh eaf|pwrled_gpio|pwm_gpio stock|ours [OURS_KO] [--stop-holders]" >&2; exit 2; }
stop_h=0 n=0 mod='' which='' ours_ko=''
for a do
  case $a in
    --stop-holders) stop_h=1 ;;
    *) n=$((n + 1))
       case $n in 1) mod=$a ;; 2) which=$a ;; 3) ours_ko=$a ;; *) usage ;; esac ;;
  esac
done
[ "$n" -ge 2 ] || usage
case $mod in
  eaf) node=/dev/eaf-misc ;;
  pwrled_gpio) node=/dev/pwrled-misc ;;
  pwm_gpio) node=/dev/pwm-gpio-misc ;;
  *) echo "unknown module $mod" >&2; exit 2 ;;
esac
stock=/lib/modules/$(uname -r)/kernel/drivers/misc/$mod.ko
case $which in
  stock) ko=$stock ;;
  ours) ko=${ours_ko:-/tmp/ours/$mod.ko} ;;
  *) echo "second argument must be stock or ours" >&2; exit 2 ;;
esac
[ -r "$ko" ] || { echo "missing $ko" >&2; exit 2; }

here=$(dirname "$0")
. "$here/lib.sh"
snap=/tmp/pwm_gpio_lines.json
if [ "$mod" = pwm_gpio ]; then
  [ -r "$here/pwm_restore.py" ] || { echo "ABORT: pwm_gpio needs $here/pwm_restore.py" >&2; exit 2; }
fi
if [ "$stop_h" = 1 ]; then
  why=$(holder_tools_ok) || { echo "ABORT: --stop-holders needs $why" >&2; exit 2; }
fi
find_daemon
stop_imager
[ "$stop_h" = 1 ] && stop_holders "$mod"

h=$(holders "$node")
if [ -n "$h" ]; then
  echo "ABORT: $node still held by:"; echo "$h"; resume
  [ "$stop_h" = 1 ] && { restart_holders "$mod"; holder_states "$mod" "$node"; }
  exit 1
fi
if [ "$mod" = pwm_gpio ] && ! python3 "$here/pwm_restore.py" snapshot "$snap"; then
  echo "ABORT: could not save the pwm_gpio lines"; resume
  [ "$stop_h" = 1 ] && { restart_holders "$mod"; holder_states "$mod" "$node"; }
  exit 1
fi
if ! rmmod "$mod"; then
  echo "ABORT: rmmod $mod failed"; resume
  [ "$stop_h" = 1 ] && { restart_holders "$mod"; holder_states "$mod" "$node"; }
  exit 1
fi
if insmod "$ko" && [ -c "$node" ]; then
  echo "loaded $which: $ko sha256=$(sha256sum "$ko" | cut -c1-12)"
  rc=0
else
  echo "ERROR: loading $ko failed; reloading stock $stock"
  grep -q "^$mod " /proc/modules && rmmod "$mod"
  insmod "$stock" && echo "stock reloaded" || echo "CRITICAL: stock reload failed; reboot restores it"
  rc=1
fi
# Channel 7 enables the mount controller: put 6-13 back at once, before the
# imager restarts, so the controller is off as briefly as possible.
if [ "$mod" = pwm_gpio ] && [ -c "$node" ]; then
  python3 "$here/pwm_restore.py" restore "$snap" --early || rc=1
fi
resume
if [ "$stop_h" = 1 ]; then
  restart_holders "$mod" || rc=1
fi
if [ "$mod" = pwm_gpio ]; then
  python3 "$here/pwm_restore.py" restore "$snap" --wait 30 || rc=1
fi
[ "$stop_h" = 1 ] && holder_states "$mod" "$node"
exit $rc
