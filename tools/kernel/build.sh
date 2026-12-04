#!/bin/bash
# Build the RV1126 kernel inside the seestar-kernel-build container.
#   seestar-kernel-build SRC CONFIG OUT
# SRC     kernel tree (a Docker volume: the tree has case-only name clashes)
# CONFIG  .config to start from (a file) or "defconfig:<name>"
# OUT     directory that receives the artifacts (may be a bind mount)
# OBJ     (env) build-object directory, default /obj (keep it in a volume)
# LLVM=1  (env) build with Clang/LLD instead of GCC
set -euo pipefail
src=$1 config=$2 out=$3
mkdir -p "$out"
export ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf-
export KBUILD_BUILD_USER=freestar KBUILD_BUILD_HOST=build
obj=${OBJ:-/obj}
# -fcommon: old dtc defines yylloc twice, which GCC >= 10 rejects (host tool only).
mk() { make -C "$src" O="$obj" -j"$(nproc)" LOCALVERSION= HOSTCFLAGS=-fcommon ${LLVM:+LLVM=1} "$@"; }
mkdir -p "$obj"
case $config in
  defconfig:*) mk "${config#defconfig:}" ;;
  *) cp "$config" "$obj/.config" ;;
esac
# Version and module ABI requirements (see docs/superpowers/plans/2026-12-02-m2-kernel-boot-probe.md).
"$src/scripts/config" --file "$obj/.config" \
    --disable LOCALVERSION_AUTO --set-str LOCALVERSION "" --disable MODVERSIONS \
    --enable SMP --enable PREEMPT --enable MODULE_UNLOAD
# Freestar: an initramfs embedded in the zImage, only when asked for
# (docs/superpowers/plans/2026-12-04-freestar-p2-first-boot.md, Task 2).
if [ -n "${INITRAMFS_CPIO:-}" ]; then
  [ -f "$INITRAMFS_CPIO" ] || { echo "ERROR: INITRAMFS_CPIO=$INITRAMFS_CPIO not found" >&2; exit 1; }
  "$src/scripts/config" --file "$obj/.config" --set-str INITRAMFS_SOURCE "$INITRAMFS_CPIO"
else
  "$src/scripts/config" --file "$obj/.config" --set-str INITRAMFS_SOURCE ""
fi
mk olddefconfig
mk zImage modules
rel=$(cat "$obj/include/config/kernel.release")
# Check before copying anything, so a wrong release never leaves outputs behind.
[ "$rel" = 4.19.111 ] || { echo "ERROR: kernel.release is '$rel', expected 4.19.111" >&2; exit 1; }
# The vermagic every module carries (what the stock modules must match).
ko=$(find "$obj" -name '*.ko' -print -quit) vermagic=
if [ -n "$ko" ]; then
  vermagic=$(strings -a "$ko" | sed -n 's/^vermagic=//p')
  vermagic=${vermagic%%$'\n'*}
fi
cp "$obj/arch/arm/boot/zImage" "$obj/System.map" "$obj/.config" "$out/"
mv "$out/.config" "$out/config"
cp "$obj/modules.builtin" "$out/" 2>/dev/null || true
# The modules tree for the Freestar root image (stripped; depmod runs there).
rm -rf "$out/modules"
mk INSTALL_MOD_PATH="$out/modules" INSTALL_MOD_STRIP=1 DEPMOD=true modules_install
echo "$rel" > "$out/kernel.release"
{
  echo "kernel.release: $rel"
  echo "tree: $(git -C "$src" rev-parse HEAD 2>/dev/null || echo unknown) $(git -C "$src" describe --tags --always 2>/dev/null || true)"
  echo "compiler: $(if [ -n "${LLVM:-}" ]; then clang --version | head -1; else arm-linux-gnueabihf-gcc --version | head -1; fi)"
  echo "built: $(date -u +%FT%TZ)"
  echo "vermagic: ${vermagic:-unknown (no modules built)}"
} > "$out/build-info.txt"
cat "$out/build-info.txt"
