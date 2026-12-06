# Shared helpers for os/build.sh. POSIX sh.

ROOT_SIZE_LIMIT=419430400  # 400 MiB: spec §7.1, the root image shares /tmp with the upload

# size_gate FILE: fail if FILE is over the root image budget.
size_gate() {
  size=$(wc -c < "$1" | tr -d ' ')
  if [ "$size" -gt "$ROOT_SIZE_LIMIT" ]; then
    echo "ERROR: $1 is $size bytes, over the 400 MiB root image limit" >&2
    return 1
  fi
}

# install_modules KOUT ROOT KREL: the kernel's module tree, then our open
# drivers in updates/ (they win over in-tree modules of the same name), and
# our bcmdhd in /usr/lib/freestar/modules (insmod by path only).
# depmod is run by the caller, in the target root.
install_modules() {
  m="$2/lib/modules/$3"
  mkdir -p "$m"
  cp -a "$1/modules/lib/modules/$3/." "$m/"
  rm -f "$m/build" "$m/source"
  # In-tree modules that must not autoload ahead of the unit's own bcmdhd
  # (loaded from stock p6) or our open drivers:
  find "$m/kernel" \( -name bcmdhd.ko -o -name imx462.ko -o -name video_rkcif.ko \) -delete
  mkdir -p "$m/updates"
  # Our bcmdhd must never sit under lib/modules, where modalias matching
  # could autoload it: it lives in insmod-only/ and is loaded by path, for
  # one boot at a time (early-modules.sh, try-open).
  if [ -e "$1/extra/bcmdhd.ko" ]; then
    echo "ERROR: install_modules: bcmdhd.ko is in extra/; it belongs in insmod-only/" >&2; return 1
  fi
  if [ ! -f "$1/insmod-only/bcmdhd.ko" ]; then
    echo "ERROR: install_modules: no $1/insmod-only/bcmdhd.ko (tools/kernel/build-bcmdhd.sh)" >&2; return 1
  fi
  cp "$1"/extra/*.ko "$m/updates/"
  mkdir -p "$2/usr/lib/freestar/modules"
  cp "$1/insmod-only/bcmdhd.ko" "$2/usr/lib/freestar/modules/"
}

# align_gids ROOT: give the groups pi shares with the stock world stock's
# gids (docs/research/stock-host-contract.md §6), so that device nodes and
# sockets the host makes are usable by pi inside the world. Fails if another
# group already holds a target gid. NO_CHGRP=1 skips re-owning files (tests).
STOCK_GIDS="input:105 netdev:109 gpio:997 i2c:998 spi:999"
align_gids() {
  g="$1/etc/group"
  for pair in $STOCK_GIDS; do
    name=${pair%:*} want=${pair#*:}
    cur=$(awk -F: -v n="$name" '$1 == n { print $3 }' "$g")
    if [ -z "$cur" ]; then
      echo "ERROR: align_gids: no group $name" >&2; return 1
    fi
    [ "$cur" = "$want" ] && continue
    other=$(awk -F: -v w="$want" '$3 == w { print $1 }' "$g")
    if [ -n "$other" ]; then
      echo "ERROR: align_gids: gid $want (stock's $name) is taken by $other" >&2; return 1
    fi
    awk -F: -v OFS=: -v n="$name" -v w="$want" '$1 == n { $3 = w } { print }' "$g" > "$g.new"
    cat "$g.new" > "$g" && rm -f "$g.new"
    if [ -z "${NO_CHGRP:-}" ]; then
      find "$1" -xdev -gid "$cur" -exec chgrp -h "$want" {} +
    fi
  done
}

# reserve_gids ROOT: create the groups of STOCK_GIDS with stock's gids, if
# missing. Run before systemd is installed (mmdebstrap's essential hook):
# otherwise systemd's own groups take 997-999 (OBSERVED in the first image).
reserve_gids() {
  for pair in $STOCK_GIDS; do
    name=${pair%:*} want=${pair#*:}
    grep -q "^$name:" "$1/etc/group" && continue
    echo "$name:x:$want:" >> "$1/etc/group"
    echo "$name:!::" >> "$1/etc/gshadow"
  done
}

# freestar_version DIR: the release version, from the git tree at DIR.
#   0.3.0                    HEAD is the commit tagged v0.3.0
#   0.3.0-14-gf299622        14 commits after the newest v*.*.* tag
#   0.0.0-271-gf299622       no version tag yet (271 commits so far)
#   ...-dirty                the tree has changes: never a release
# Taken from commits, not from today's date or the machine: rebuilding a
# commit gives the same version, and the same bytes.
freestar_version() {
  v=$(git -C "$1" describe --tags --long --abbrev=7 --match 'v[0-9]*.[0-9]*.[0-9]*' 2>/dev/null) ||
    v="v0.0.0-$(git -C "$1" rev-list --count HEAD)-g$(git -C "$1" rev-parse --short=7 HEAD)"
  v=${v#v}
  case $v in *-0-g[0-9a-f]*) v=${v%-0-g*};; esac
  [ -z "$(git -C "$1" status --porcelain --untracked-files=no)" ] || v="$v-dirty"
  echo "$v"
}

# freestar_commit_time DIR: the commit time of HEAD, seconds since the epoch.
freestar_commit_time() { git -C "$1" show -s --format=%ct HEAD; }

# strip_nondeterminism ROOT: remove what differs between two builds of the
# same inputs (machine ids, host keys, caches, logs, bytecode).
strip_nondeterminism() {
  : > "$1/etc/machine-id"
  rm -f "$1/var/lib/dbus/machine-id" "$1"/etc/ssh/ssh_host_* \
    "$1/var/cache/ldconfig/aux-cache" "$1"/var/cache/apt/*.bin "$1"/var/cache/debconf/*-old
  find "$1/var/log" -type f -delete 2>/dev/null
  find "$1" -xdev -name '*.pyc' -delete
  find "$1" -xdev -type d -name __pycache__ -empty -delete
  return 0
}
