#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Stands in, inside the stock world only, for ZWO's guider. stock-world.sh bind-mounts this file over
# /home/pi/ASIAIR/bin/zwoair_guider, so the process this script becomes has the name `zwoair_guider`
# (the kernel names a script's process after the file that was executed). ZWO's watchdog
# (zwoair_daemon.sh) checks `pgrep zwoair_guider` every 2 s and starts the real guider when there
# is none; with this running it never does. The real work is done by freestar-guider, a host service
# (docs/validation/guider-stock-world-without-guider.md, option B).
#
# It must keep running, ignore every argument (the watchdog passes -H once per boot), and never open
# /dev/ttyS3 or any port: freestar-guider owns those. Do not `exec` anything here: that would rename the
# process and the watchdog would start the real guider.
trap '' HUP
while :; do
  sleep 3600
done
