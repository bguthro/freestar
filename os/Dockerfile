FROM debian:trixie
RUN apt-get update && apt-get install -y --no-install-recommends \
      mmdebstrap qemu-user-static binfmt-support arch-test squashfs-tools \
      ca-certificates curl gcc libc6-dev gcc-arm-linux-gnueabihf libc6-dev-armhf-cross \
      && rm -rf /var/lib/apt/lists/*
# The camera daemon links libx264 (the scenery stream), so the cross build needs its armhf package.
RUN dpkg --add-architecture armhf && apt-get update \
 && apt-get install -y --no-install-recommends libx264-dev:armhf && rm -rf /var/lib/apt/lists/*
# The updater daemon's toolchain, pinned: rustup 1.28.2 (sha256 checked) installs
# Rust 1.94.1, the version in daemons/updater/rust-toolchain.toml, plus the armhf target.
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl -sSfL -o /tmp/rustup-init \
      https://static.rust-lang.org/rustup/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init \
 && echo "20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c  /tmp/rustup-init" | sha256sum -c - \
 && chmod +x /tmp/rustup-init \
 && /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.94.1 \
      -t armv7-unknown-linux-gnueabihf \
 && rm /tmp/rustup-init
