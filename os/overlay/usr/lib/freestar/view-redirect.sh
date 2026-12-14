#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The redirect that puts freestar-viewd in front of the image socket, TCP 4800 (freestar-viewd.service runs it as root).
#   view-redirect.sh add   redirect outside TCP 4800 to the view daemon on 4810 (once, however often it runs)
#   view-redirect.sh del   remove every copy of that rule
# Loopback is not in PREROUTING, so 127.0.0.1:4800 stays the stock imager.
# iptables-legacy: the unit kernel has no nftables. Both always exit 0: a failure here must not fail the service, and without the
# rule 4800 simply stays the stock imager.
# -w 5: wait up to 5 s for the xtables lock, so a lock held by another caller does not leave the rule in place on a del.
set -u
ipt() { iptables-legacy -w 5 -t nat "$1" PREROUTING ! -i lo -p tcp --dport 4800 -j REDIRECT --to-ports 4810; }
case "${1:-}" in
  add)
    ipt -C 2>/dev/null || ipt -A || echo "view-redirect: could not add the 4800 redirect; 4800 stays direct" >&2
    ;;
  del)
    while ipt -D 2>/dev/null; do :; done
    # -C exits 1 only when the rule is gone; 0 is a rule left behind, anything else (the lock still held) is unknown
    ipt -C 2>/dev/null
    case $? in
      1) ;;
      0) echo "view-redirect: the 4800 redirect is still in place; outside 4800 may reach a closed port" >&2 ;;
      *) echo "view-redirect: could not confirm the 4800 redirect is gone; outside 4800 may reach a closed port" >&2 ;;
    esac
    ;;
  *)
    echo "usage: view-redirect.sh add|del" >&2
    ;;
esac
exit 0
