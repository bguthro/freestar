#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Keeps the journal on p5 (/home/pi). The root's writable layer, where journald writes by default, is wiped by every install, and the logs of
# the boots before it went with it (found 2026-12-21, when a crash of the stock imager could not be read back). p5 is not reset.
#
# Run once per boot, after p5 is mounted and before the journal is flushed. What journald wrote before p5 was up is archived (an archive has a
# name no other boot has) and copied across without overwriting anything already on p5, p5 is bound over the journal directory, and journald is
# told to start a new file there. A second run, or a unit that runs after the bind, does nothing.
set -eu
LIVE=${LIVE:-/var/log/journal}
KEPT=${KEPT:-/home/pi/freestar/journal}
GROUP=${JOURNAL_GROUP-systemd-journal}

mountpoint -q "$LIVE" && exit 0
mkdir -p "$KEPT" "$LIVE"
if [ -n "$GROUP" ]; then
    chgrp "$GROUP" "$KEPT"
    chmod 2755 "$KEPT"
fi
journalctl --rotate
# file by file: cp -n exits 1 for a file it skips, which would end this script
for dir in "$LIVE"/*/; do
    [ -d "$dir" ] || continue
    id=$(basename "$dir")
    mkdir -p "$KEPT/$id"
    for f in "$dir"*; do
        [ -f "$f" ] || continue
        if [ ! -e "$KEPT/$id/$(basename "$f")" ]; then
            cp -p "$f" "$KEPT/$id/"
        fi
    done
done
# An install gives the root a new machine id, journald keeps one directory per id and caps each on its own, so the old ones pile up (14 of
# them, 201 MB, filled p5 in a day of installs, and the stock imager then refused to start a stack: found 2026-12-21). Keep this boot's and
# the newest KEEP_OLD others, so the boots before an install can still be read. Without a machine id nothing is removed.
ID=$(cat "${MACHINE_ID_FILE:-/etc/machine-id}" 2>/dev/null || true)
if [ -n "$ID" ]; then
    n=0
    for d in $(ls -1t "$KEPT"); do
        [ -d "$KEPT/$d" ] || continue
        [ "$d" = "$ID" ] && continue
        n=$((n + 1))
        [ "$n" -le "${KEEP_OLD:-2}" ] || rm -rf "${KEPT:?}/$d"
    done
fi
mount --bind "$KEPT" "$LIVE"
journalctl --rotate
