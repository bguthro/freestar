#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The redirect that puts freestar-front in front of TCP 4700 (freestar-front.service runs it as root).
#   front-redirect.sh add   redirect outside TCP 4700 to the front on 4705 (once, however often it runs)
#   front-redirect.sh del   remove every copy of that rule
# Loopback is not in PREROUTING, so 127.0.0.1:4700 stays the stock imager, which the front relays to.
# iptables-legacy: the unit's kernel has no nftables. Both always exit 0: a failure here must not fail the
# service, and without the rule 4700 simply stays direct (the stock behaviour).
# -w 5: wait up to 5 s for the xtables lock; without it a lock held by any other iptables caller fails the call at
# once, and a del would stop with outside 4700 still redirected to a closed port.
set -u
ipt() { iptables-legacy -w 5 -t nat "$1" PREROUTING ! -i lo -p tcp --dport 4700 -j REDIRECT --to-ports 4705; }
case "${1:-}" in
  add)
    ipt -C 2>/dev/null || ipt -A || echo "front-redirect: could not add the 4700 redirect; 4700 stays direct" >&2
    ;;
  del)
    while ipt -D 2>/dev/null; do :; done
    # -C exits 1 only when the rule is gone; 0 is a rule left behind, anything else (the lock still held) is unknown
    ipt -C 2>/dev/null
    case $? in
      1) ;;
      0) echo "front-redirect: the 4700 redirect is still in place; outside 4700 may reach a closed port" >&2 ;;
      *) echo "front-redirect: could not confirm the 4700 redirect is gone; outside 4700 may reach a closed port" >&2 ;;
    esac
    ;;
  *)
    echo "usage: front-redirect.sh add|del" >&2
    ;;
esac
exit 0
