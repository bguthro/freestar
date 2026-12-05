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
# drivers in updates/ (they win over in-tree modules of the same name).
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
  cp "$1"/extra/*.ko "$m/updates/"
}
