#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Guest mode on the ports the front does not see (D117): the guider (4400, serial bridge 4030 and 4040), Alpaca (11111) and the stock
# imager's second control port (4701, no guest mode of its own). The front writes the master's address to the file while guest mode is on
# and removes it otherwise; here that becomes firewall rules. The app dials none of these ports.
#   guest-fence.sh run    follow the file (freestar-guest-fence.service, as root)
#   guest-fence.sh once   apply what it says now
set -u
file=${FREESTAR_GUEST_ALLOW:-/run/freestar-front/guest-allow}
ports="4030 4040 4400 4701 11111"
ipt() { iptables-legacy -w 5 "$@"; }

apply() {
  if [ ! -f "$file" ]; then
    for p in $ports; do
      while ipt -D INPUT ! -i lo -p tcp --dport "$p" -j FS_GUEST 2>/dev/null; do :; done
    done
    ipt -F FS_GUEST 2>/dev/null
    ipt -X FS_GUEST 2>/dev/null
    return 0
  fi
  ipt -N FS_GUEST 2>/dev/null
  # shortcut: open for the few milliseconds between the flush and the REJECT; swap two chains if that ever matters
  ipt -F FS_GUEST
  ipt -A FS_GUEST -p tcp -j REJECT --reject-with tcp-reset
  while read -r address; do
    # only an IPv4 address: these listeners are IPv4
    case $address in
      *[!0-9.]* | "") ;;
      *) ipt -I FS_GUEST -s "$address" -j RETURN ;;
    esac
  done <"$file"
  for p in $ports; do
    ipt -C INPUT ! -i lo -p tcp --dport "$p" -j FS_GUEST 2>/dev/null || ipt -I INPUT ! -i lo -p tcp --dport "$p" -j FS_GUEST
  done
}

case "${1:-}" in
  once) apply ;;
  run)
    last=unknown
    while :; do
      now=$([ -f "$file" ] && { echo on; cat "$file"; })
      if [ "$now" != "$last" ]; then
        apply && last=$now
      fi
      sleep 1
    done
    ;;
  *) echo "usage: guest-fence.sh run|once" >&2; exit 2 ;;
esac
