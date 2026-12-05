#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Wi-Fi before anything else, and exfat for p8. The camera stack loads later
# (freestar-camera.service). docs/research/stock-host-contract.md §3.
#
# Wi-Fi is the unit's own bcmdhd from stock p6 (its firmware is found through
# /vendor/etc/firmware -> /run/freestar/wifi-firmware, wifi-firmware.sh),
# unless this boot tries ours: /home/pi/freestar/try-open (one module name per line) lists
# open drivers to load for this boot only. The list is consumed, and synced,
# before any module loads, so a driver that hangs the boot is not tried
# again; it is handed on in /run for the camera unit (ak09915). If ours
# fails to load, stock's loads instead.
STOCK=${STOCK:-/run/freestar/stock-p6}
TRY=${TRY:-/home/pi/freestar/try-open}
TRYOPEN=${TRYOPEN:-/run/freestar/try-open}
OPEN=${OPEN:-/usr/lib/freestar/modules}
STOCK_BCMDHD=$STOCK/lib/modules/4.19.111/kernel/drivers/net/wireless/rockchip_wlan/rkwifi/bcmdhd_wifi6/bcmdhd.ko

rm -f "$TRYOPEN"
if [ -f "$TRY" ]; then
  mkdir -p "$(dirname "$TRYOPEN")"
  if cp "$TRY" "$TRYOPEN.new" && rm -f "$TRY" && [ ! -e "$TRY" ]; then
    sync
    mv "$TRYOPEN.new" "$TRYOPEN"
  else
    # Honouring a list that stays on p5 would retry it every boot.
    echo "try-open: could not consume $TRY; ignored" >&2
    rm -f "$TRYOPEN.new"
  fi
fi
trying() { [ -f "$TRYOPEN" ] && grep -qx "$1" "$TRYOPEN"; }

# Where bcmdhd finds its firmware: stock p6's, or Freestar's own copy of the
# unit's files for a boot that lists wifi-firmware. Never fails.
TRYOPEN=$TRYOPEN sh "${WIFI_FW:-/usr/lib/freestar/wifi-firmware.sh}"

modprobe exfat
if trying bcmdhd; then
  if insmod "$OPEN/bcmdhd.ko"; then
    echo "bcmdhd: ours ($OPEN/bcmdhd.ko), this boot only"
    exit 0
  fi
  echo "bcmdhd: ours failed to load; stock's instead" >&2
fi
insmod "$STOCK_BCMDHD" || exit 1
