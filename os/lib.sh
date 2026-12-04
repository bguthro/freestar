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
