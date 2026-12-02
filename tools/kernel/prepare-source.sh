#!/bin/bash
# Fetch the kernel tree into the seestar-kernel-src Docker volume and apply
# tools/kernel/patches/*.patch (each committed, so the build records them).
#   tools/kernel/prepare-source.sh [TAG]
# The tree lives in a volume: it has file names that differ only in case,
# which a default macOS filesystem cannot hold.
set -euo pipefail
tag=${1:-rv1126_rv1109/linux_release_v2.2.5e}
name=${tag##*/}; name=${name#linux_release_}
here=$(cd "$(dirname "$0")" && pwd)
docker volume create seestar-kernel-src >/dev/null
docker run --rm -v seestar-kernel-src:/src -v "$here/patches":/patches:ro seestar-kernel-build:modern bash -euo pipefail -c "
  if [ ! -d /src/$name/.git ]; then
    git clone -q --depth 1 --branch '$tag' https://gitlab.com/firefly-linux/kernel.git /src/$name
  fi
  cd /src/$name
  git -c user.name=seestar-os -c user.email=build@localhost reset -q --hard '$tag' 2>/dev/null || git reset -q --hard FETCH_HEAD 2>/dev/null || true
  for p in /patches/*.patch; do
    git apply \"\$p\"
    git -c user.name=seestar-os -c user.email=build@localhost commit -qam \"seestar-os: \$(basename \$p .patch)\"
  done
  git log --oneline -n \$(( \$(ls /patches/*.patch | wc -l) + 1 ))
"
