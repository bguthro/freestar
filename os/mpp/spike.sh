#!/bin/sh
# Usage: spike.sh UNIT   (run from the repo root, with the os build image built: docker build -t freestar-os-build os)
# Builds os/mpp/spike.c against the encoder-only MPP in the build container, runs it on the unit at four sizes, and removes its files.
# It uses the video encoder block only: no camera, no sensor, no sky. Needs a Freestar boot (the stock imager owns mpp_service on a stock boot).
set -eu
unit=$1
img=${MPP_IMAGE:-freestar-os-build}
out=$(mktemp -d)
docker run --rm -v "$PWD/os/mpp:/src:ro" -v "$out:/out" "$img" sh -c \
  'arm-linux-gnueabihf-gcc -O2 -Wall -Wextra -I/opt/mpp-armhf/include/rockchip -o /out/spike /src/spike.c -L/opt/mpp-armhf/lib -l:librockchip_mpp.so.1 -Wl,-rpath,/home/pi/mpp-spike -lpthread -lm && cp /opt/mpp-armhf/lib/librockchip_mpp.so.0 /out/librockchip_mpp.so.1'
scp -q "$out/spike" "$out/librockchip_mpp.so.1" "pi@$unit:/tmp/"
ssh "pi@$unit" 'sudo mkdir -p /home/pi/mpp-spike && sudo mv /tmp/spike /tmp/librockchip_mpp.so.1 /home/pi/mpp-spike/ && cd /home/pi/mpp-spike &&
  for s in "1080 1920 3000" "720 1280 600" "536 960 600" "264 480 600"; do set -- $s; sudo ./spike $1 $2 $3 6000 /dev/null 2>&1 | grep "pictures in"; done;
  sudo rm -r /home/pi/mpp-spike'
rm -r "$out"
