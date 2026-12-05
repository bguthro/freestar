#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Rebuild the RV1126 USB loader (rv1126_loader_v1.16.111.bin) from Rockchip's
# public rkbin, pinned to one commit, and accept it only if its sha256 is the
# loader every Maskrom backup and restore has used since 2026-12-02.
#
# Usage: build-rv1126-loader.sh OUT_DIR
# Needs: git, rkdeveloptool, python3, and shasum or sha256sum.
#
# The loader is downloaded into the scope's RAM by `rkdeveloptool db`; it
# writes nothing to flash. See tools/loader/README.md.
#
# `rkdeveloptool pack` stamps the build time into the header (bytes 14..20)
# and appends an RK CRC32 over the rest. To reproduce the reference file byte
# for byte, the time is set to the reference build's (2026-12-02 11:16:03)
# and the CRC recomputed.
set -eu

RKBIN_URL=https://github.com/rockchip-linux/rkbin.git
RKBIN_COMMIT=affd78ce1a445b04ef143761b3164b7eeb740fc6
LOADER_NAME=rv1126_loader_v1.16.111.bin
LOADER_SHA256=69fd1c0954705d65c9586596ea8d42624c5efb810757c924557773b036577fe2

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

verify() {  # FILE -> exit 0 on match
  got=$(sha256 "$1")
  echo "sha256 $got"
  if [ "$got" = "$LOADER_SHA256" ]; then
    echo "OK: $1"
    return 0
  fi
  echo "MISMATCH: expected $LOADER_SHA256"
  return 1
}

OUT=${1:?usage: build-rv1126-loader.sh OUT_DIR}

if [ "${LOADER_VERIFY_ONLY:-}" = 1 ]; then
  verify "${FILE:?FILE is required with LOADER_VERIFY_ONLY=1}" || exit 1
  exit 0
fi

for t in git rkdeveloptool python3; do
  command -v "$t" >/dev/null 2>&1 || { echo "error: $t not found on PATH" >&2; exit 2; }
done

# Resolve OUT_DIR now: the build below runs in a temporary directory.
OUT=$(mkdir -p "$1" && cd "$1" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git clone -q --filter=blob:none --no-checkout "$RKBIN_URL" "$work/rkbin"
cd "$work/rkbin"
git sparse-checkout set --no-cone RKBOOT/RV1126MINIALL.ini bin/rv11/rv1126_ddr_924MHz_v1.16.bin \
  bin/rv11/rv1126_usbplug_v1.24.bin bin/rv11/rv1126_spl_v1.11.bin
git checkout -q "$RKBIN_COMMIT"

# rkdeveloptool pack reads config.ini from the current directory and numbers
# loader entries from 0; the rkbin file numbers them from 1.
sed -e 's/^LOADER1=/LOADER0=/' -e 's/^LOADER2=/LOADER1=/' RKBOOT/RV1126MINIALL.ini > config.ini
rkdeveloptool pack >/dev/null

python3 - "$LOADER_NAME" <<'EOF'
import struct, sys
p = sys.argv[1]
d = bytearray(open(p, "rb").read())
d[14:21] = struct.pack("<HBBBBB", 2026, 12, 2, 11, 16, 3)
table = []
for i in range(256):
    c = i << 24
    for _ in range(8):
        c = ((c << 1) ^ 0x04C10DB7) if c & 0x80000000 else (c << 1)
    table.append(c & 0xFFFFFFFF)
crc = 0
for b in d[:-4]:
    crc = ((crc << 8) & 0xFFFFFFFF) ^ table[((crc >> 24) ^ b) & 0xFF]
d[-4:] = struct.pack("<I", crc)
open(p, "wb").write(d)
EOF

verify "$LOADER_NAME" || exit 1
cp "$LOADER_NAME" "$OUT/$LOADER_NAME"
echo "$LOADER_SHA256  $LOADER_NAME" > "$OUT/$LOADER_NAME.sha256"
echo "wrote $OUT/$LOADER_NAME"
