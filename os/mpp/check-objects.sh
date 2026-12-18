#!/bin/sh
# Usage: check-objects.sh LIST   (one compiled object path a line)
# Fails if any object is a decoder: the DMCA notice of 2025-12-18 names 12 files, all under mpp/codec/dec/ (av1, h265, vp9).
# mpp/codec/dec/common (the helper the codec core links) is not named and is the one allowed exception.
bad=$(grep 'codec/dec/' "$1" | grep -v 'codec/dec/common/')
if [ -n "$bad" ]; then
  echo "decoder objects in the MPP build:" >&2
  echo "$bad" >&2
  exit 1
fi
