FROM debian:trixie
RUN apt-get update && apt-get install -y --no-install-recommends \
      mmdebstrap qemu-user-static binfmt-support arch-test squashfs-tools \
      ca-certificates && rm -rf /var/lib/apt/lists/*
