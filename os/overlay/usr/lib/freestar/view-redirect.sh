#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The redirects that put freestar-viewd in front of the image socket (TCP 4800) and the scenery stream (TCP 4554);
# freestar-viewd.service runs this as root.
#   view-redirect.sh add   redirect outside TCP 4800 to 4810 and 4554 to 4555 (once, however often it runs)
#   view-redirect.sh del   remove every copy of those rules
# Loopback is not in PREROUTING, so 127.0.0.1:4800 and :4554 stay the stock imager's.
# iptables-legacy: the unit kernel has no nftables. Both always exit 0: a failure here must not fail the service, and without a
# rule its port simply stays the stock imager's.
# -w 5: wait up to 5 s for the xtables lock, so a lock held by another caller does not leave a rule in place on a del.
set -u
ipt() { iptables-legacy -w 5 -t nat "$1" PREROUTING ! -i lo -p tcp --dport "$2" -j REDIRECT --to-ports "$3"; }
case "${1:-}" in
  add)
    for pair in 4800:4810 4554:4555; do
      from=${pair%:*} to=${pair#*:}
      ipt -C "$from" "$to" 2>/dev/null || ipt -A "$from" "$to" || echo "view-redirect: could not add the $from redirect; $from stays direct" >&2
    done
    ;;
  del)
    for pair in 4800:4810 4554:4555; do
      from=${pair%:*} to=${pair#*:}
      while ipt -D "$from" "$to" 2>/dev/null; do :; done
      # -C exits 1 only when the rule is gone; 0 is a rule left behind, anything else (the lock still held) is unknown
      ipt -C "$from" "$to" 2>/dev/null
      case $? in
        1) ;;
        0) echo "view-redirect: the $from redirect is still in place; outside $from may reach a closed port" >&2 ;;
        *) echo "view-redirect: could not confirm the $from redirect is gone; outside $from may reach a closed port" >&2 ;;
      esac
    done
    ;;
  *)
    echo "usage: view-redirect.sh add|del" >&2
    ;;
esac
exit 0
