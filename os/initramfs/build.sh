#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Package the Freestar initramfs as a kernel file list (gen_init_cpio format),
# for tools/kernel/build.sh's INITRAMFS_CPIO (CONFIG_INITRAMFS_SOURCE). A file
# list needs no root and gives the same archive every time.
#   os/initramfs/build.sh BUSYBOX OUT_DIR [CONTAINER_DIR]
# BUSYBOX        the static busybox from the root image build (os/build.sh)
# OUT_DIR        receives init, busybox and initramfs.list
# CONTAINER_DIR  where OUT_DIR is mounted in the kernel build container
#                (default /initramfs); the list names files by that path
set -eu
bb=$1 out=$2 cdir=${3:-/initramfs}
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
cp "$here/init" "$out/init"
cp "$here/shutdown" "$out/shutdown"
cp "$bb" "$out/busybox"
{
  for d in /bin /dev /proc /sys /tmp /mnt /mnt/pi /mnt/p6 /mnt/lower /newroot; do
    echo "dir $d 0755 0 0"
  done
  echo "nod /dev/console 0600 0 0 c 5 1"
  echo "file /bin/busybox $cdir/busybox 0755 0 0"
  for a in sh mount umount losetup switch_root sync rm sleep date cat grep sed tail mv mkdir \
           dd head wc sha256sum cut reboot cp chmod ln \
           basename ls; do
    echo "slink /bin/$a busybox 0777 0 0"
  done
  echo "file /init $cdir/init 0755 0 0"
  echo "file /shutdown $cdir/shutdown 0755 0 0"
} > "$out/initramfs.list"
echo "wrote $out/initramfs.list"
