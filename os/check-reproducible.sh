#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Build the root image twice from the same commit and compare (spec U1).
#   os/check-reproducible.sh KERNEL_OUT WORK_DIR
# Prints both sha256s; exits 1 if they differ (then diffoscope the two
# root-*.sqfs in WORK_DIR/a and WORK_DIR/b).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
kout=$1 work=$2
rm -rf "$work/a" "$work/b"
"$here/build.sh" "$kout" "$work/a"
"$here/build.sh" "$kout" "$work/b"
a=$(cat "$work"/a/root-*.sqfs.sha256 | cut -d' ' -f1)
b=$(cat "$work"/b/root-*.sqfs.sha256 | cut -d' ' -f1)
echo "a: $a"
echo "b: $b"
[ "$a" = "$b" ] && echo "reproducible" || { echo "DIFFERENT"; exit 1; }
