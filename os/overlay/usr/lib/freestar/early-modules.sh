#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Wi-Fi before anything else: the unit's own bcmdhd from stock p6 (its
# firmware is found through /vendor/etc/firmware, a link to stock p6's
# /lib/firmware), and exfat for p8. The camera stack loads later
# (freestar-camera.service). docs/research/stock-host-contract.md §3.
STOCK=${STOCK:-/run/freestar/stock-p6}
modprobe exfat
insmod "$STOCK/lib/modules/4.19.111/kernel/drivers/net/wireless/rockchip_wlan/rkwifi/bcmdhd_wifi6/bcmdhd.ko" || exit 1
