#!/bin/bash
# SPDX-License-Identifier: GPL-2.0
# Build the Freestar root image: Debian 13 armhf, as a zstd squashfs.
#   os/build.sh KERNEL_OUT OUT
# KERNEL_OUT  a tools/kernel/build.sh output directory: modules/ (the in-tree
#             modules) and extra/ (the open drivers and exfat.ko)
# OUT         receives root-<version>.sqfs, its .sha256, and busybox (for the
#             initramfs, os/initramfs/build.sh)
# Runs itself in Docker (privileged: mmdebstrap --mode=root, binfmt for armhf).
# See os/README.md and docs/superpowers/plans/2026-12-04-freestar-p2-first-boot.md.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)

if [ ! -f /.dockerenv ]; then
  kout=$(cd "$1" && pwd)
  mkdir -p "$2"; out=$(cd "$2" && pwd)
  version="p2-$(date -u +%Y%m%d)-$(git -C "$here" rev-parse --short=7 HEAD)"
  docker build -q -t freestar-os-build "$here" >/dev/null
  exec docker run --rm --privileged -e VERSION="$version" \
    -v "$here":/os:ro -v "$kout":/kout:ro -v "$out":/out \
    freestar-os-build /os/build.sh /kout /out
fi

. /os/lib.sh
. /os/build.conf
kout=$1 out=$2
krel=4.19.111
root=/build/root
rm -rf /build && mkdir -p /build

# SOURCE_DATE_EPOCH is the snapshot time: every timestamp mmdebstrap and
# mksquashfs write comes from it.
s=$SNAPSHOT
export SOURCE_DATE_EPOCH=$(date -u -d "${s:0:4}-${s:4:2}-${s:6:2}T${s:9:2}:${s:11:2}:${s:13:2}Z" +%s)
pkgs=$(sed -e 's/#.*//' -e '/^\s*$/d' /os/packages.txt | tr -s ' \n' ',' | sed 's/,$//')

mmdebstrap --mode=root --variant=apt --architectures="$ARCH" --include="$pkgs" \
  --aptopt='Acquire::Check-Valid-Until "false"' \
  --customize-hook='cp -a /os/overlay/. "$1"/ && chmod 0440 "$1"/etc/sudoers.d/010_pi-nopasswd' \
  --customize-hook='chroot "$1" sh -c "
      for g in spi i2c gpio; do getent group \$g >/dev/null || groupadd -r \$g; done
      useradd -u 1000 -U -M -d /home/pi -s /bin/bash \
        -G adm,dialout,cdrom,sudo,audio,video,plugdev,users,input,netdev,spi,i2c,gpio pi"' \
  --customize-hook='mkdir -p "$1"/home/pi "$1"/boot/Image "$1"/vendor/etc
      ln -s /run/freestar/stock-p6/lib/firmware "$1"/vendor/etc/firmware' \
  --customize-hook="
      m=\"\$1\"/lib/modules/$krel
      cp -a $kout/modules/lib/modules/$krel \"\$1\"/lib/modules/
      rm -f \"\$m\"/build \"\$m\"/source
      # In-tree modules that must not autoload ahead of the unit's own bcmdhd
      # (loaded from stock p6) or our open drivers:
      find \"\$m\"/kernel \( -name bcmdhd.ko -o -name imx462.ko -o -name video_rkcif.ko \) -delete
      mkdir -p \"\$1\"/lib/modules/4.19.111/updates
      cp $kout/extra/*.ko \"\$1\"/lib/modules/4.19.111/updates/
      chroot \"\$1\" depmod -a $krel" \
  --customize-hook='printf "deb http://deb.debian.org/debian trixie main\ndeb http://deb.debian.org/debian trixie-updates main\ndeb http://security.debian.org/debian-security trixie-security main\n" > "$1"/etc/apt/sources.list
      rm -f "$1"/etc/apt/sources.list.d/*
      : > "$1"/etc/machine-id
      echo localhost > "$1"/etc/hostname
      echo "$VERSION" > "$1"/etc/freestar-version' \
  --customize-hook='# Stock'"'"'s host keys are used instead (freestar-stock-identity.service).
      rm -f "$1"/etc/ssh/ssh_host_*
      chmod 0755 "$1"/usr/lib/freestar/*.sh
      chroot "$1" systemctl unmask hostapd.service
      chroot "$1" systemctl disable hostapd.service
      chroot "$1" systemctl enable home-pi.mount boot-Image.mount freestar-stock-identity.service \
        freestar-early-modules.service freestar-wifi.service freestar-camera.service \
        freestar-stock-world.service' \
  "$SUITE" "$root" \
  "deb [check-valid-until=no] https://snapshot.debian.org/archive/debian/$SNAPSHOT/ $SUITE main" \
  "deb [check-valid-until=no] https://snapshot.debian.org/archive/debian-security/$SNAPSHOT/ $SUITE-security main"

img=$out/root-$VERSION.sqfs
rm -f "$img"
# mksquashfs takes every timestamp from SOURCE_DATE_EPOCH.
mksquashfs "$root" "$img" -comp zstd -noappend -quiet
size_gate "$img"
(cd "$out" && sha256sum "$(basename "$img")" > "$(basename "$img").sha256")
cp "$root/bin/busybox" "$out/busybox"
echo "wrote $img ($(wc -c < "$img") bytes)"
