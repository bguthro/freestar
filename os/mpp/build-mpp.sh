#!/bin/sh
# Usage: build-mpp.sh OUTDIR
# Fetches the pinned Rockchip MPP source (hash checked), builds it for armv7 hard-float with every decoder off and only the
# H.264 encoder on, and installs it in OUTDIR with objects.txt (every compiled object). Run in the OS build container.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out=$1
. "$here/pin.env"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -sSfL -o "$work/mpp.tar.gz" "$MPP_REPO/archive/$MPP_COMMIT.tar.gz"
echo "$MPP_SHA256  $work/mpp.tar.gz" | sha256sum -c -
tar -xzf "$work/mpp.tar.gz" -C "$work"
src=$(echo "$work"/mpp-*)
mkdir -p "$work/build" "$out"
(cd "$work/build" && cmake "$src" \
  -DCMAKE_SYSTEM_NAME=Linux -DCMAKE_SYSTEM_PROCESSOR=arm \
  -DCMAKE_C_COMPILER=arm-linux-gnueabihf-gcc -DCMAKE_CXX_COMPILER=arm-linux-gnueabihf-g++ \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$out" \
  -DBUILD_TEST=OFF -DBUILD_SHARED_LIBS=ON \
  -DENABLE_AVSD=OFF -DENABLE_AVS2D=OFF -DENABLE_H263D=OFF -DENABLE_H264D=OFF -DENABLE_H265D=OFF \
  -DENABLE_MPEG2D=OFF -DENABLE_MPEG4D=OFF -DENABLE_VP8D=OFF -DENABLE_VP9D=OFF -DENABLE_JPEGD=OFF -DENABLE_AV1D=OFF \
  -DENABLE_H264E=ON -DENABLE_H265E=OFF -DENABLE_JPEGE=OFF -DENABLE_VP8E=OFF
  cmake --build . -j"$(nproc)" && cmake --install .)
(cd "$work/build" && find . -name '*.o' | sed -e 's|^\./||' | sort) > "$out/objects.txt"
sh "$here/check-objects.sh" "$out/objects.txt"
cp "$src"/LICENSES/* "$out/" 2>/dev/null || true
echo "mpp: built $MPP_COMMIT into $out ($(wc -l < "$out/objects.txt") objects, no decoders)"
