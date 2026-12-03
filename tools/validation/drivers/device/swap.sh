#!/bin/sh
# On the scope, as root: replace a loaded ZWO misc driver with stock or ours.
#
#   swap.sh MODULE stock|ours [OURS_KO]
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
set -u
mod=$1 which=$2
case $mod in
  eaf) node=/dev/eaf-misc ;;
  pwrled_gpio) node=/dev/pwrled-misc ;;
  pwm_gpio) node=/dev/pwm-gpio-misc ;;
  *) echo "unknown module $mod" >&2; exit 2 ;;
esac
stock=/lib/modules/$(uname -r)/kernel/drivers/misc/$mod.ko
case $which in
  stock) ko=$stock ;;
  ours) ko=${3:-/tmp/ours/$mod.ko} ;;
  *) echo "second argument must be stock or ours" >&2; exit 2 ;;
esac
[ -r "$ko" ] || { echo "missing $ko" >&2; exit 2; }

daemon=$(pgrep -f zwoair_daemon.sh | head -1)
resume() {
  [ -n "$daemon" ] && kill -CONT "$daemon"
  for i in $(seq 30); do sleep 1; pgrep -x zwoair_imager >/dev/null && break; done
  echo "daemon resumed; imager pid=$(pgrep -x zwoair_imager)"
}
holders() {
  for p in /proc/[0-9]*; do
    ls -l "$p/fd" 2>/dev/null | grep -q " $node\$" && echo "${p#/proc/} $(cat "$p/comm")"
  done
}

[ -n "$daemon" ] && kill -STOP "$daemon"
pkill -TERM -x zwoair_imager
for i in $(seq 20); do pgrep -x zwoair_imager >/dev/null || break; sleep 0.5; done
pgrep -x zwoair_imager >/dev/null && { pkill -KILL -x zwoair_imager; sleep 1; }
echo "imager stopped (daemon $daemon paused)"

h=$(holders)
if [ -n "$h" ]; then
  echo "ABORT: $node still held by:"; echo "$h"; resume; exit 1
fi
rmmod "$mod" || { echo "ABORT: rmmod $mod failed"; resume; exit 1; }
if insmod "$ko" && [ -c "$node" ]; then
  echo "loaded $which: $ko sha256=$(sha256sum "$ko" | cut -c1-12)"
  rc=0
else
  echo "ERROR: loading $ko failed; reloading stock $stock"
  grep -q "^$mod " /proc/modules && rmmod "$mod"
  insmod "$stock" && echo "stock reloaded" || echo "CRITICAL: stock reload failed; reboot restores it"
  rc=1
fi
resume
exit $rc
