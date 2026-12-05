#!/bin/bash
# SPDX-License-Identifier: GPL-2.0
# Fetch the Wi-Fi driver source (bcmdhd) pinned in bcmdhd.lock, and nothing else:
#   fetch-bcmdhd.sh DEST            fetch the pinned folder into DEST (must not exist)
#   fetch-bcmdhd.sh --verify DIR    check DIR is exactly the pinned folder
# The pin is Rockchip's own commit; its folder is checked twice, by git tree id
# and by a sha256 over every file, and DEST is left only if both match.
# LOCK (env) overrides the lock file (tests).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
lockf=${LOCK:-$here/bcmdhd.lock}
get() { sed -n "s/^$1=//p" "$lockf"; }
url=$(get url) commit=$(get commit) path=$(get path) tree=$(get tree) sha256=$(get sha256)
[ -n "$url" ] && [ -n "$commit" ] && [ -n "$path" ] && [ -n "$tree" ] && [ -n "$sha256" ] ||
  { echo "ERROR: $lockf is missing a field" >&2; exit 1; }

# sha256 of the sorted list of every file's sha256: one value for the folder.
tree_sha256() { (cd "$1" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1); }

verify() {
  have=$(tree_sha256 "$1")
  [ "$have" = "$sha256" ] || { echo "ERROR: bcmdhd source sha256 mismatch: $have, expected $sha256" >&2; return 1; }
}

if [ "${1:-}" = "--verify" ]; then
  [ $# -eq 2 ] || { echo "usage: fetch-bcmdhd.sh --verify DIR" >&2; exit 2; }
  verify "$2"
  exit
fi
[ $# -eq 1 ] || { echo "usage: fetch-bcmdhd.sh DEST | --verify DIR" >&2; exit 2; }
dest=$1
[ ! -e "$dest" ] || { echo "ERROR: $dest exists" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git -C "$work" init -q
git -C "$work" fetch -q --depth 1 --filter=blob:none "$url" "$commit"
have=$(git -C "$work" rev-parse "FETCH_HEAD:$path")
[ "$have" = "$tree" ] || { echo "ERROR: bcmdhd git tree mismatch: $have, expected $tree" >&2; exit 1; }
mkdir -p "$work/out"
git -C "$work" archive FETCH_HEAD "$path" | tar -x -C "$work/out"
verify "$work/out/$path"
mkdir -p "$(dirname "$dest")"
mv "$work/out/$path" "$dest"
echo "bcmdhd $(get version): $url $commit:$path -> $dest"
