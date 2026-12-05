#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# A new release that boots but never confirms (no network, no stock world)
# would sit there until a power cycle. Reboot it instead: after two such
# boots the initramfs rolls back to the previous release. A confirmed
# release is never rebooted from here.
S=/run/freestar/system
# Never in the middle of `freestar install` or `rollback`: wait for their lock.
if [ "${1:-}" != --locked ]; then
  exec flock /run/freestar-update.lock "$0" --locked
fi
[ -e /run/freestar/system/pending ] || exit 0
echo "$(date -u +%Y-%m-%dT%H:%M:%SZ) UNCONFIRMED timeout: $(cat "$S/current") not confirmed 10 min after boot; rebooting" >> "$S/log"
sync
systemctl reboot
