#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build what someone needs to try Freestar without building it: the root image and the kernel with the Freestar initramfs
# (README "Install Freestar", steps 2 and 4). Needs Docker. Everything goes under out/ci; the files to hand out are in out/ci/dist.
#   tools/ci/build-images.sh
set -euo pipefail
cd "$(dirname "$0")/../.."
ci=$PWD/out/ci
rm -rf "$ci"
mkdir -p "$ci"/{p2/extra,p2/insmod-only,os,initramfs,kernel,dist}

docker build -q -f tools/kernel/Dockerfile.gcc6 -t seestar-kernel-build:gcc6 tools/kernel
docker build -q -t seestar-kernel-build:modern tools/kernel
tools/kernel/prepare-source.sh
docker volume create freestar-ci-kernel-obj >/dev/null

# in_kernel OBJ_MODE DOCKER_ARGS... : run in the kernel toolchain with the source and object volumes and tools/kernel as /cfg
in_kernel() {
  mode=$1
  shift
  docker run --rm -v seestar-kernel-src:/src:ro -v "freestar-ci-kernel-obj:/obj:$mode" -v "$PWD/tools/kernel":/cfg:ro "$@"
}

in_kernel rw -v "$ci/p2":/out seestar-kernel-build:gcc6 /cfg/build.sh /src/v2.2.5e /cfg/seestar-s50.config /out

commit=$(sed -n 's/^EXFAT_COMMIT=\([0-9a-f]*\).*/\1/p' tools/kernel/build-exfat.sh)
git clone -q https://github.com/arter97/exfat-linux "$ci/src/exfat-linux"
git -C "$ci/src/exfat-linux" checkout -q "$commit"
in_kernel rw -v "$ci/src/exfat-linux":/m:ro -v "$ci/p2/extra":/out seestar-kernel-build:gcc6 /cfg/build-exfat.sh /m /out
in_kernel ro -v "$PWD/drivers/zwo":/m:ro -v "$ci/p2/extra":/out seestar-kernel-build:gcc6 /cfg/build-zwo-drivers.sh /m /out
tools/kernel/fetch-bcmdhd.sh "$ci/src/bcmdhd"
in_kernel ro -v "$ci/src/bcmdhd":/m:ro -v "$ci/p2/insmod-only":/out seestar-kernel-build:gcc6 /cfg/build-bcmdhd.sh /m /out

os/build.sh "$ci/p2" "$ci/os" 2>&1 | tee "$ci/root.log"
# the image build falls back to the software video encoder rather than fail; nobody should be handed that
if grep -q "NOT IN THE BUILD IMAGE" "$ci/root.log"; then echo "error: built without the hardware video encoder" >&2; exit 1; fi
root=$(ls "$ci"/os/root-*.sqfs)
version=$(basename "$root" .sqfs)
version=${version#root-}
case $version in *-dirty) echo "error: the tree has changes: commit first" >&2; exit 1 ;; esac

os/initramfs/build.sh "$ci/os/busybox" "$ci/initramfs"
in_kernel rw -v "$ci/initramfs":/initramfs:ro -v "$ci/kernel":/out -e INITRAMFS_CPIO=/initramfs/initramfs.list \
  seestar-kernel-build:gcc6 /cfg/build.sh /src/v2.2.5e /cfg/seestar-s50.config /out

cp "$root" "$ci/dist/"
cp "$ci/kernel/zImage" "$ci/dist/zImage-$version"
# the GPL sources that are not in this repository, published beside the binaries
docker run --rm -v seestar-kernel-src:/src:ro seestar-kernel-build:modern \
  git -c safe.directory='*' -C /src/v2.2.5e archive --format=tar.gz HEAD > "$ci/dist/kernel-source-$version.tar.gz"
git -C "$ci/src/exfat-linux" archive --format=tar.gz HEAD > "$ci/dist/exfat-source-$version.tar.gz"
tar -C "$ci/src" -czf "$ci/dist/bcmdhd-source-$version.tar.gz" bcmdhd
(cd "$ci/dist" && sha256sum root-*.sqfs zImage-* > SHA256SUMS)
echo "built $version: $ci/dist"
