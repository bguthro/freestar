#!/bin/bash
# Fetch the kernel tree into the seestar-kernel-src Docker volume and apply
# tools/kernel/patches/*.patch (each committed, so the build records them).
#   tools/kernel/prepare-source.sh [TAG [COMMIT]]
# TAG defaults to Firefly's v2.2.5e release; COMMIT pins what that tag must
# resolve to (a moved tag fails the script). Pass COMMIT=any to skip the pin.
# The tree lives in a volume: it has file names that differ only in case,
# which a default macOS filesystem cannot hold. Re-running resets the tree to
# the tag and re-applies the patches.
set -euo pipefail
tag=${1:-rv1126_rv1109/linux_release_v2.2.5e}
pin=${2:-d2d63fe6d34cd50af408190bc5aee4523d5055c8}  # v2.2.5e, "arm: dts: add ai cam overlay support"
name=${tag##*/}; name=${name#linux_release_}
here=$(cd "$(dirname "$0")" && pwd)
docker volume create seestar-kernel-src >/dev/null
docker run --rm -v seestar-kernel-src:/src -v "$here/patches":/patches:ro seestar-kernel-build:modern bash -euo pipefail -c "
  shopt -s nullglob
  if [ ! -d /src/$name/.git ]; then
    git clone -q --depth 1 --branch '$tag' https://gitlab.com/firefly-linux/kernel.git /src/$name
  fi
  cd /src/$name
  git fetch -q --depth 1 origin tag '$tag' 2>/dev/null || true  # refresh; the reset below is what must succeed
  base=\$(git rev-parse --verify -q 'refs/tags/$tag^{commit}' || git rev-parse --verify -q FETCH_HEAD) \
    || { echo 'ERROR: tag $tag not found' >&2; exit 1; }
  if [ '$pin' != any ] && [ \"\$base\" != '$pin' ]; then
    echo \"ERROR: $tag is \$base, expected $pin\" >&2; exit 1
  fi
  git reset -q --hard \"\$base\"
  git clean -qfdx
  # Date the patch commits from the base, so the resulting commit IDs are reproducible.
  export GIT_AUTHOR_DATE=\$(git log -1 --format=%cI \"\$base\") GIT_COMMITTER_DATE=\$(git log -1 --format=%cI \"\$base\")
  patches=(/patches/*.patch)
  for p in \"\${patches[@]}\"; do
    git apply \"\$p\"
    git add -A
    git -c user.name=seestar-os -c user.email=build@localhost commit -qm \"seestar-os: \$(basename \"\$p\" .patch)\"
  done
  git log --oneline -n \$(( \${#patches[@]} + 1 ))
"
