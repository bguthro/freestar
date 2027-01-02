#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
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
  . "$here/lib.sh"
  version=$(freestar_version "$here")
  docker build -q -t freestar-os-build "$here" >/dev/null
  exec docker run --rm --privileged -e VERSION="$version" \
    -v "$here":/os:ro -v "$here/../daemons":/daemons:ro -v "$kout":/kout:ro -v "$out":/out \
    -v freestar-cargo-cache:/cargo-cache -e CARGO_HOME=/cargo-cache \
    -v freestar-rust-target:/rust-target -v freestar-base-root:/base-cache \
    freestar-os-build /os/build.sh /kout /out
fi

. /os/lib.sh
. /os/build.conf
kout=$1 out=$2
krel=4.19.111
root=/build/root
rm -rf /build && mkdir -p /build

# An arm64 host with no 32-bit mode (Apple silicon) cannot run armhf, and Debian registers no qemu-arm there. Register it for this boot of the Docker host.
if ! arch-test armhf >/dev/null 2>&1; then
  mountpoint -q /proc/sys/fs/binfmt_misc || mount -t binfmt_misc binfmt_misc /proc/sys/fs/binfmt_misc
  [ -e /proc/sys/fs/binfmt_misc/qemu-arm ] || cat /usr/share/qemu/binfmt.d/qemu-arm.conf > /proc/sys/fs/binfmt_misc/register
  arch-test armhf >/dev/null || { echo "ERROR: this Docker host cannot run armhf, even after registering qemu-arm" >&2; exit 1; }
fi

# Elapsed time per stage, printed as it finishes (bash counts SECONDS from the start of the script).
last=0
mark() { echo "build-time: $1 $((SECONDS - last))s"; last=$SECONDS; }

# Cargo keeps its fingerprints and compiled crates in its target directory, and /build is wiped every run, so each
# target directory is a link into a persistent volume: a build recompiles only the crates whose sources changed.
# (RUSTFLAGS remaps the source paths, so a cached build is the same bytes as a clean one.)
for d in rust rust-fileserver rust-discovery rust-image-filer rust-guider rust-front rust-system rust-solver rust-camera rust-imaging rust-optics rust-alpaca; do
  mkdir -p /rust-target/$d && ln -s /rust-target/$d /build/$d
done

# SOURCE_DATE_EPOCH is the snapshot time: every timestamp mmdebstrap and
# mksquashfs write comes from it.
s=$SNAPSHOT
export SOURCE_DATE_EPOCH=$(date -u -d "${s:0:4}-${s:4:2}-${s:6:2}T${s:9:2}:${s:11:2}:${s:13:2}Z" +%s)
# The updater daemon (daemons/updater), cross-built for armhf from the registry crates Cargo.lock pins
# (--locked, checksummed; CARGO_HOME is a persistent volume), pinned toolchain (os/Dockerfile), paths remapped so the binary does not
# depend on where it was built.
(cd /daemons/updater && RUSTFLAGS="--remap-path-prefix=/daemons=/src -C link-arg=-Wl,--build-id=none" \
  cargo build --release --locked --target armv7-unknown-linux-gnueabihf --target-dir /build/rust)
mark rust-updater
# The file server daemon (daemons/fileserver): the same way.
(cd /daemons/fileserver && RUSTFLAGS="--remap-path-prefix=/daemons=/src -C link-arg=-Wl,--build-id=none" \
  cargo build --release --locked --target armv7-unknown-linux-gnueabihf --target-dir /build/rust-fileserver)
mark rust-fileserver
# The discovery daemon (daemons/discovery): the same way.
(cd /daemons/discovery && RUSTFLAGS="--remap-path-prefix=/daemons=/src -C link-arg=-Wl,--build-id=none" \
  cargo build --release --locked --target armv7-unknown-linux-gnueabihf --target-dir /build/rust-discovery)
mark rust-discovery
# The album and file socket daemon (daemons/image-filer): the same way.
(cd /daemons/image-filer && RUSTFLAGS="--remap-path-prefix=/daemons=/src -C link-arg=-Wl,--build-id=none" \
  cargo build --release --locked --target armv7-unknown-linux-gnueabihf --target-dir /build/rust-image-filer)
mark rust-image-filer
# The guider daemon (daemons/guider): the same way.
(cd /daemons/guider && RUSTFLAGS="--remap-path-prefix=/daemons=/src -C link-arg=-Wl,--build-id=none" \
  cargo build --release --locked --target armv7-unknown-linux-gnueabihf --target-dir /build/rust-guider)
mark rust-guider
# The front for TCP 4700 (daemons/front): the same way.
(cd /daemons/front && RUSTFLAGS="--remap-path-prefix=/daemons=/src -C link-arg=-Wl,--build-id=none" \
  cargo build --release --locked --target armv7-unknown-linux-gnueabihf --target-dir /build/rust-front)
mark rust-front
# The system methods daemon (daemons/system): the same way.
(cd /daemons/system && RUSTFLAGS="--remap-path-prefix=/daemons=/src -C link-arg=-Wl,--build-id=none" \
  cargo build --release --locked --target armv7-unknown-linux-gnueabihf --target-dir /build/rust-system)
mark rust-system
# The plate solver (daemons/solver, olive-solve from its pinned git revision): the same way.
(cd /daemons/solver && RUSTFLAGS="--remap-path-prefix=/daemons=/src -C link-arg=-Wl,--build-id=none" \
  cargo build --release --locked --target armv7-unknown-linux-gnueabihf --target-dir /build/rust-solver)
mark rust-solver
# The camera capture command (daemons/camera): the same way.
# With the encoder-only MPP library built (os/mpp), the camera crate links it for hardware H.264 encoding.
mpp_features=""
if [ -f /opt/mpp-armhf/lib/librockchip_mpp.so ]; then mpp_features="--features mpp"; export FREESTAR_MPP_DIR=/opt/mpp-armhf
else echo "mpp: NOT IN THE BUILD IMAGE, using x264 (docker build --no-cache os shows why)" >&2; fi
(cd /daemons/camera && RUSTFLAGS="--remap-path-prefix=/daemons=/src -C link-arg=-Wl,--build-id=none" \
  cargo build --release --locked $mpp_features --target armv7-unknown-linux-gnueabihf --target-dir /build/rust-camera)
mark rust-camera
# The stacking command (daemons/imaging, solver crate by path): the same way.
(cd /daemons/imaging && RUSTFLAGS="--remap-path-prefix=/daemons=/src -C link-arg=-Wl,--build-id=none" \
  cargo build --release --locked --target armv7-unknown-linux-gnueabihf --target-dir /build/rust-imaging)
mark rust-imaging
# The filter wheel and focuser daemon (daemons/optics): the same way.
(cd /daemons/optics && RUSTFLAGS="--remap-path-prefix=/daemons=/src -C link-arg=-Wl,--build-id=none" \
  cargo build --release --locked --target armv7-unknown-linux-gnueabihf --target-dir /build/rust-optics)
mark rust-optics
# The Alpaca server (daemons/alpaca): the same way.
(cd /daemons/alpaca && RUSTFLAGS="--remap-path-prefix=/daemons=/src -C link-arg=-Wl,--build-id=none" \
  cargo build --release --locked --target armv7-unknown-linux-gnueabihf --target-dir /build/rust-alpaca)
mark rust-alpaca
pkgs=$(sed -e 's/#.*//' -e '/^\s*$/d' /os/packages.txt | tr -s ' \n' ',' | sed 's/,$//')

# The Debian root before anything of ours goes in: the packages, the stock gids and the pi user. It depends only on the package list, the
# snapshot date, lib.sh and the tool versions, and takes most of the build, so it is built once per set of those inputs and kept in a volume.
build_base() {
  mmdebstrap --mode=root --variant=apt --architectures="$ARCH" --include="$pkgs" \
    --aptopt='Acquire::Check-Valid-Until "false"' \
    --essential-hook='. /os/lib.sh; reserve_gids "$1"' \
    --customize-hook='chroot "$1" sh -c "
        for g in spi i2c gpio; do getent group \$g >/dev/null || groupadd -r \$g; done
        useradd -u 1000 -U -M -d /home/pi -s /bin/bash \
          -G adm,dialout,cdrom,sudo,audio,video,plugdev,users,input,netdev,spi,i2c,gpio pi"' \
    --customize-hook='. /os/lib.sh; align_gids "$1"' \
    "$SUITE" "$1" \
    "deb [check-valid-until=no] https://snapshot.debian.org/archive/debian/$SNAPSHOT/ $SUITE main" \
    "deb [check-valid-until=no] https://snapshot.debian.org/archive/debian-security/$SNAPSHOT/ $SUITE-security main"
}

base_key=$({ declare -f build_base; echo "$pkgs $ARCH $SUITE $SNAPSHOT"; cat /os/lib.sh; dpkg-query -W -f='${Package}=${Version}\n' mmdebstrap qemu-user-static; } | sha256sum | cut -c1-16)
base=/base-cache/base-$base_key.tar
if [ ! -f "$base" ]; then
  rm -f /base-cache/base-*.tar
  build_base "$base.new.tar" && mv "$base.new.tar" "$base"
fi
mark base

# The release pass: the base, then what changes from release to release (the overlay, the kernel modules, our binaries). No packages are installed.
mmdebstrap --mode=root --variant=custom --architectures="$ARCH" \
  --setup-hook="tar-in $base /" \
  --customize-hook='cp -a --no-preserve=ownership /os/overlay/. "$1"/ && chmod 0440 "$1"/etc/sudoers.d/010_pi-nopasswd' \
  --customize-hook='mkdir -p "$1"/home/pi "$1"/boot/Image "$1"/vendor/etc
      ln -s /run/freestar/wifi-firmware "$1"/vendor/etc/firmware' \
  --customize-hook=". /os/lib.sh; install_modules $kout \"\$1\" $krel
      chroot \"\$1\" depmod -a $krel
      # Fail if depmod did not see the kernel tree (2026-12-04: it saw only updates/).
      grep -q '^kernel/drivers/iio/buffer/industrialio-triggered-buffer.ko:' \"\$1\"/lib/modules/$krel/modules.dep" \
  --customize-hook='printf "deb http://deb.debian.org/debian trixie main\ndeb http://deb.debian.org/debian trixie-updates main\ndeb http://security.debian.org/debian-security trixie-security main\n" > "$1"/etc/apt/sources.list
      rm -f "$1"/etc/apt/sources.list.d/*
      : > "$1"/etc/machine-id
      echo localhost > "$1"/etc/hostname
      echo "$VERSION" > "$1"/etc/freestar-version' \
  --customize-hook='# Stock'"'"'s host keys are used instead (freestar-stock-identity.service).
      . /os/lib.sh; strip_nondeterminism "$1"
      chmod 0755 "$1"/usr/lib/freestar/*.sh "$1"/usr/bin/freestar
      install -m 0755 /build/rust/armv7-unknown-linux-gnueabihf/release/freestar-updater \
        "$1"/usr/lib/freestar/freestar-updater
      install -m 0755 /build/rust-fileserver/armv7-unknown-linux-gnueabihf/release/freestar-fileserver \
        "$1"/usr/lib/freestar/freestar-fileserver
      install -m 0755 /build/rust-discovery/armv7-unknown-linux-gnueabihf/release/freestar-discovery \
        "$1"/usr/lib/freestar/freestar-discovery
      install -m 0755 /build/rust-image-filer/armv7-unknown-linux-gnueabihf/release/freestar-image-filer \
        "$1"/usr/lib/freestar/freestar-image-filer
      install -m 0755 /build/rust-guider/armv7-unknown-linux-gnueabihf/release/freestar-guider \
        "$1"/usr/lib/freestar/freestar-guider
      install -m 0755 /build/rust-front/armv7-unknown-linux-gnueabihf/release/freestar-front \
        "$1"/usr/lib/freestar/freestar-front
      install -m 0755 /build/rust-system/armv7-unknown-linux-gnueabihf/release/freestar-system \
        "$1"/usr/lib/freestar/freestar-system
      # The plate solver: a command (freestar-solve) and a loopback service (freestar-solved). Its tiles live on
      # /boot/Image, not in the image.
      install -m 0755 /build/rust-solver/armv7-unknown-linux-gnueabihf/release/freestar-solve \
        "$1"/usr/lib/freestar/freestar-solve
      install -m 0755 /build/rust-solver/armv7-unknown-linux-gnueabihf/release/freestar-solved \
        "$1"/usr/lib/freestar/freestar-solved
      # The camera capture command: run by hand with the stock world stopped; no unit, nothing enabled.
      install -m 0755 /build/rust-camera/armv7-unknown-linux-gnueabihf/release/freestar-capture \
        "$1"/usr/lib/freestar/freestar-capture
      # The camera service: serves raw frames on a Unix socket; a command too, run with the stock world stopped.
      install -m 0755 /build/rust-camera/armv7-unknown-linux-gnueabihf/release/freestar-camerad \
        "$1"/usr/lib/freestar/freestar-camerad
      # The live view: the 4800 frame socket and the view methods, from the frames of the camera service; a command until the switch-over.
      install -m 0755 /build/rust-camera/armv7-unknown-linux-gnueabihf/release/freestar-viewd \
        "$1"/usr/lib/freestar/freestar-viewd
      # The stacking command: reads saved frames, writes to a directory the caller names; no unit, nothing enabled.
      install -m 0755 /build/rust-imaging/armv7-unknown-linux-gnueabihf/release/freestar-stack \
        "$1"/usr/lib/freestar/freestar-stack
      # The live stack: grows a stack from the frames of the camera service, saves it in the album; a command until the switch-over.
      install -m 0755 /build/rust-imaging/armv7-unknown-linux-gnueabihf/release/freestar-stackd \
        "$1"/usr/lib/freestar/freestar-stackd
      # The filter wheel and the focuser under the hand-over, which starts it; nothing enabled.
      install -m 0755 /build/rust-optics/armv7-unknown-linux-gnueabihf/release/freestar-opticsd \
        "$1"/usr/lib/freestar/freestar-opticsd
      # The Alpaca server under the hand-over, which starts it; nothing enabled.
      install -m 0755 /build/rust-alpaca/armv7-unknown-linux-gnueabihf/release/freestar-alpaca \
        "$1"/usr/lib/freestar/freestar-alpaca
      # Joins the tiles of a mosaic run into one picture, from the front once the plan ends; also a command.
      install -m 0755 /build/rust-imaging/armv7-unknown-linux-gnueabihf/release/freestar-mosaic \
        "$1"/usr/lib/freestar/freestar-mosaic
      # Rockchip MPP, built encoder-only in the build container (os/mpp); without it the camera daemon encodes with x264.
      if [ -f /opt/mpp-armhf/lib/librockchip_mpp.so.0 ]; then
        install -D -m 0644 /opt/mpp-armhf/lib/librockchip_mpp.so.0 "$1"/usr/lib/freestar/librockchip_mpp.so.0
        arm-linux-gnueabihf-strip --strip-unneeded "$1"/usr/lib/freestar/librockchip_mpp.so.0
        ln -s librockchip_mpp.so.0 "$1"/usr/lib/freestar/librockchip_mpp.so.1
        install -D -m 0644 /opt/mpp-armhf/Apache-2.0 "$1"/usr/share/doc/freestar-mpp/Apache-2.0
        install -m 0644 /opt/mpp-armhf/MIT "$1"/usr/share/doc/freestar-mpp/MIT
        install -m 0644 /opt/mpp-armhf/objects.txt "$1"/usr/share/doc/freestar-mpp/objects.txt
        install -m 0644 /os/mpp/NOTICE "$1"/usr/share/doc/freestar-mpp/NOTICE
        install -m 0644 /os/mpp/pin.env "$1"/usr/share/doc/freestar-mpp/pin.env
      fi
      # olive-solve (Apache-2.0) wants its LICENSE and NOTICE with the binary; OpenNGC and the HYG star table (CC BY-SA 4.0) their attribution.
      install -D -m 0644 /daemons/solver/licenses/olive-solve-LICENSE.md \
        "$1"/usr/share/doc/freestar-solver/LICENSE.md
      install -D -m 0644 /daemons/solver/licenses/olive-solve-NOTICE \
        "$1"/usr/share/doc/freestar-solver/NOTICE
      install -D -m 0644 /daemons/solver/data/OPENNGC-LICENSE.md \
        "$1"/usr/share/doc/freestar-solver/OPENNGC-LICENSE.md
      install -D -m 0644 /daemons/solver/data/HYG-LICENSE.md \
        "$1"/usr/share/doc/freestar-solver/HYG-LICENSE.md
      # The method classification, read by freestar-system and freestar-front alike.
      install -D -m 0644 /daemons/system/classification.json \
        "$1"/usr/share/freestar/system-classification.json
      # The methods the camera hand-over sends to the stack and view daemons (off until freestar-handover on).
      install -D -m 0644 /daemons/front/stack-routes.json \
        "$1"/usr/share/freestar/stack-routes.json
      mkdir -p "$1"/usr/lib/freestar/python
      cp -a --no-preserve=ownership /os/update/freestar_update "$1"/usr/lib/freestar/python/
      find "$1"/usr/lib/freestar/python -name __pycache__ -prune -exec rm -rf {} +
      chroot "$1" systemctl unmask hostapd.service
      chroot "$1" systemctl disable hostapd.service
      chroot "$1" systemctl enable home-pi.mount boot-Image.mount freestar-handover.service freestar-stock-identity.service \
        freestar-early-modules.service freestar-wifi.service freestar-camera.service \
        freestar-stock-world.service freestar-confirm.service freestar-confirm-timeout.timer freestar-keep-crashes.timer freestar-logship.service \
        freestar-journal.service freestar-wpa-writeback.path freestar-timezone.path freestar-updater.service freestar-fileserver.service freestar-discovery.service \
        freestar-image-filer.service freestar-guider.service freestar-front.service freestar-guest-fence.service freestar-system.service freestar-solved.service freestar-usbnet.service' \
  "$SUITE" "$root"

mark mmdebstrap

# A native Linux host presents the checkout as the building user. None of that may reach the image: sudo and tmpfiles reject such files.
stray=$({ (cd /os/overlay && find .); (cd "$root" && find ./usr/lib/modules ./usr/lib/freestar); } |
  (cd "$root" && xargs -d '\n' stat -c '%u:%g %n') | grep -v '^0:0 ' || true)
[ -z "$stray" ] || { echo "ERROR: not owned by root in the image:" >&2; echo "$stray" | head -20 >&2; exit 1; }

img=$out/root-$VERSION.sqfs
rm -f "$img"
# mksquashfs takes every timestamp from SOURCE_DATE_EPOCH.
# (It refuses -all-time/-mkfs-time when SOURCE_DATE_EPOCH is set.)
mksquashfs "$root" "$img" -comp zstd -noappend -quiet
mark mksquashfs
size_gate "$img"
(cd "$out" && sha256sum "$(basename "$img")" > "$(basename "$img").sha256")
cp "$root/bin/busybox" "$out/busybox"
echo "wrote $img ($(wc -c < "$img") bytes)"
