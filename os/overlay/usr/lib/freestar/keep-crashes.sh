#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Keeps the stock imager's crash reports. Its crash handler writes /tmp/zwo/log/crash_<process>_<time>/ (a minidump, a manifest and a copy of
# its log) to RAM, so a reboot or an install loses them (found 2026-12-21: five reports from one boot, each ending on the request it died on).
# Copied to p5: the manifest, the dump and the last TAIL lines of the log (the request it died on), readable by root only; the newest KEEP stay.
# A report without its manifest is still being written (stock writes it last) and is left for the next run.
set -eu
SRC=${SRC:-/tmp/zwo/log}
KEPT=${KEPT:-/home/pi/freestar/crashes}
KEEP=${KEEP:-20}
TAIL=${TAIL:-40}

umask 077
for dir in "$SRC"/crash_*/; do
    [ -f "$dir/manifest.json" ] || continue
    name=$(basename "$dir")
    [ -e "$KEPT/$name" ] && continue
    mkdir -p "$KEPT"
    tmp="$KEPT/.$name.tmp"
    rm -rf "$tmp"
    mkdir "$tmp"
    cp "$dir/manifest.json" "$tmp/"
    cp "$dir"/*.dmp "$tmp/" 2>/dev/null || true
    for log in "$dir"/log_*.txt; do
        [ -f "$log" ] && tail -n "$TAIL" "$log" > "$tmp/log-tail.txt"
    done
    mv "$tmp" "$KEPT/$name"
done
[ -d "$KEPT" ] || exit 0
# newest first by the time in the name (crash_<process>_<yyyymmdd>_<hh>_<mm>_<ss>), not by file time: a report pruned here that is still in RAM
# is copied again next run and must not count as new. shortcut: such a report is copied and pruned every run until a reboot, which needs more than KEEP in RAM.
ls -1 "$KEPT" | awk -F_ '{print $(NF-3) $(NF-2) $(NF-1) $NF, $0}' | sort -r | tail -n +"$((KEEP + 1))" | while read -r _ old; do
    rm -rf "${KEPT:?}/$old"
done
