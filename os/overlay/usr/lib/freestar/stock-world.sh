#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The stock world: ZWO's daemons, unchanged, in stock p6 run as a chroot that
# shares the host's network, PID and IPC namespaces, /proc, /sys, /run and
# /tmp (design §6). docs/research/stock-host-contract.md is the contract.
#
#   stock-world.sh start         mount, then run ZWO's start path
#   stock-world.sh stop          unmount everything (systemd stops the processes)
#   stock-world.sh mount | run   the two halves of start
#   stock-world.sh copy-dev DST  copy the host's /dev into DST, minus storage,
#                                raw memory and OTP
#   stock-world.sh refresh-dev   copy newly added device nodes (udev)
#
# The world never sees: the eMMC (mmcblk*, loop*) except p8, the owner's
# images (for the USB-C export), raw memory, the OTP
# (masked with /dev/null), Freestar's files on p6, or /run/freestar. Writes
# land in a tmpfs upper layer and vanish at stop, as stock runs with its root
# read-only. Binds are never recursive, so submounts (such as the read-write
# /run/freestar/system) stay out. ZWO's /etc/rc.local is never run: the host
# provides what it does (stand-ins in os/overlay).
set -eu
STOCK=${STOCK:-/run/freestar/stock-p6}
W=${W:-/run/freestar/stock-world}
T=${T:-/run/freestar/stock-tmp}
HOSTDEV=${HOSTDEV:-/dev}
SYSFS=${SYSFS:-/sys}
ZLOG=${ZLOG:-/tmp/zwo/log}
OTP=${OTP:-/sys/bus/nvmem/devices/rockchip-otp0/nvmem}
IMAGES=/boot/Image

# While the camera hand-over is on (its flag file exists) the world gets no camera nodes, so the stock imager runs without a camera
# and Freestar owns it. Spiked 2026-12-14: stock keeps running and answers everything else (docs/validation/camera-less-stock-on-unit.md).
HANDOVER_FLAG=${HANDOVER_FLAG:-/home/pi/freestar/camera-handover}

excluded() {
  case $1 in
    video*|media*|v4l|v4l-subdev*) [ -e "$HANDOVER_FLAG" ] && return 0;;
    # The focuser is freestar-optics's then (2026-12-29 design).
    eaf-misc) [ -e "$HANDOVER_FLAG" ] && return 0;;
    mmcblk*|loop*|mem|kmem|port|mtd*|nvmem*|disk|block|char|mapper|pts|shm) return 0;;
    # The mount's serial line: freestar-guider owns it, so the world must not see it.
    ttyS3) return 0;;
  esac
  return 1
}

# images_dev: the device name of the partition named "seestar" (p8, the
# owner's images), by PARTNAME, never by number.
images_dev() {
  for u in "$SYSFS"/class/block/*/uevent; do
    grep -qx 'PARTNAME=seestar' "$u" 2>/dev/null && sed -n 's/^DEVNAME=//p' "$u" && return 0
  done
  return 1
}

# is_block NAME: a block device, by kind or by the kernel's list, whatever
# its name (the name filter above is only the first line of defence).
is_block() {
  [ -b "$HOSTDEV/$1" ] || [ -e "$SYSFS/class/block/$1" ]
}

copy_dev() {  # copy_dev DST
  for e in "$HOSTDEV"/*; do
    [ -e "$e" ] || [ -L "$e" ] || continue
    excluded "${e##*/}" && continue
    is_block "${e##*/}" && continue
    cp -an "$e" "$1"/
  done
  # The one block device the world gets: p8, which the imager exports over
  # USB-C (g_mass_storage file=/dev/mmcblk0p8), as on stock. The world
  # already writes p8 through its /boot/Image mount.
  if p8=$(images_dev) && [ -e "$HOSTDEV/$p8" ]; then
    cp -an "$HOSTDEV/$p8" "$1"/
  fi
}

# bind SRC DST: a bind that receives the host's mount events but never sends
# any back. The host's mounts are shared (systemd), and a plain bind joins
# their peer group: on 2026-12-04 the tmpfs below at $W/run/freestar
# propagated onto the host's /run/freestar and hid it.
bind() {
  mount --bind "$1" "$2"
  mount --make-slave "$2"
}

do_mount() {
  # Without p8 at /boot/Image, the world's images would land on p6.
  if ! mountpoint -q "$IMAGES"; then
    echo "stock-world: p8 is not mounted at $IMAGES; not starting" >&2
    exit 1
  fi
  mkdir -p "$T"
  mount -t tmpfs -o mode=0755 tmpfs "$T"
  mount --make-private "$T"
  mkdir -p "$T/upper" "$T/work" "$W"
  mount -t overlay -o "lowerdir=$STOCK,upperdir=$T/upper,workdir=$T/work" overlay "$W"
  mount --make-private "$W"
  # Stock's systemctl ignores requests in a chroot; the override reaches the
  # host's systemd (hostapd, dnsmasq, smbd, nmbd, ssh: the contract's §10)
  # and has to survive asiair.sh's sudo. In the RAM layer only.
  mkdir -p "$W/etc/sudoers.d"
  echo 'Defaults env_keep += "SYSTEMD_IGNORE_CHROOT"' > "$W/etc/sudoers.d/freestar-stock-world"
  chmod 0440 "$W/etc/sudoers.d/freestar-stock-world"
  for d in /proc /sys /run /tmp /home/pi /boot/Image; do
    mkdir -p "$W$d"
    bind "$d" "$W$d"
  done
  # ZWO's updater unpacks into /tmp/zwo/update, then installs into p5 (kept)
  # and p6 (a RAM layer here: lost). Run in the world it half-upgraded the
  # unit (2026-12-06). So the directory is empty and read-only inside the
  # world, and the upgrade fails at its first write, changing nothing. The
  # host's /tmp is untouched (slave bind); no ZWO file is edited.
  # ZWO's watchdog starts the guider when no process is named zwoair_guider. A stub with that name
  # keeps it quiet, so only freestar-guider (a host service) ever drives the mount. In the world only.
  g=$W/home/pi/ASIAIR/bin/zwoair_guider
  if [ -e "$g" ]; then
    bind /usr/lib/freestar/zwoair-guider-stub.sh "$g"
  else
    echo "stock-world: $g is missing; nothing to replace" >&2
  fi
  mkdir -p "$W/tmp/zwo/update"
  mount -t tmpfs -o ro,mode=0755,size=4k tmpfs "$W/tmp/zwo/update"
  echo "stock-world: ZWO upgrades are blocked while Freestar runs (/tmp/zwo/update is read-only); boot stock software to upgrade" >&2
  mkdir -p "$W/freestar" "$W/run/freestar"
  mount -t tmpfs -o mode=0755,size=4k tmpfs "$W/freestar"
  mount -t tmpfs -o mode=0755,size=4k tmpfs "$W/run/freestar"
  # Fail closed: no OTP mask, no stock world.
  mount --bind /dev/null "$W$OTP"
  mkdir -p "$W/dev"
  mount -t tmpfs -o mode=0755,size=1m tmpfs "$W/dev"
  copy_dev "$W/dev"
  mkdir -p "$W/dev/pts" "$W/dev/shm"
  bind /dev/pts "$W/dev/pts"
  bind /dev/shm "$W/dev/shm"
}

ch() {
  chroot "$W" /usr/bin/env -i PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    HOME=/root LANG=C.UTF-8 SYSTEMD_IGNORE_CHROOT=1 "$@"
}

do_run() {
  mkdir -p "$ZLOG"
  # As stock's boot does, after the host has done the rest (contract §1).
  ch /usr/bin/sudo -u pi /etc/zwo/test_asiair_file.sh > "$ZLOG/test_asiair_file.txt" 2>&1 || true
  ch /bin/chmod +x /home/pi/ASIAIR/asiair.sh
  ch /usr/bin/sudo -u pi /home/pi/ASIAIR/asiair.sh
}

case ${1:-} in
  start) do_mount; do_run;;
  mount) do_mount;;
  run) do_run;;
  copy-dev) mkdir -p "$2"; copy_dev "$2";;
  refresh-dev) mountpoint -q "$W/dev" && copy_dev "$W/dev" || true;;
  stop) umount -R -l "$W" 2>/dev/null || true; umount -l "$T" 2>/dev/null || true;;
  *) echo "usage: stock-world.sh start|stop|mount|run|copy-dev DST|refresh-dev" >&2; exit 2;;
esac
