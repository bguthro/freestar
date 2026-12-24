FROM debian:trixie
RUN apt-get update && apt-get install -y --no-install-recommends \
      mmdebstrap qemu-user-static binfmt-support arch-test squashfs-tools \
      ca-certificates curl gcc libc6-dev gcc-arm-linux-gnueabihf libc6-dev-armhf-cross \
      && rm -rf /var/lib/apt/lists/*
# The camera daemon links libx264 (the scenery stream), so the cross build needs its armhf package.
RUN dpkg --add-architecture armhf && apt-get update \
 && apt-get install -y --no-install-recommends libx264-dev:armhf && rm -rf /var/lib/apt/lists/*
# The hardware H.264 encoder: Rockchip MPP, fetched at a pinned commit (hash checked) and built encoder-only (no decoder), see mpp/.
RUN apt-get update && apt-get install -y --no-install-recommends cmake make g++-arm-linux-gnueabihf \
 && rm -rf /var/lib/apt/lists/*
COPY mpp /opt/mpp-src
# If the pinned source cannot be fetched or built, the image still builds (the camera daemon falls back to x264); the line says so.
RUN sh /opt/mpp-src/build-mpp.sh /opt/mpp-armhf || { echo "mpp: NOT BUILT, the image will use x264" >&2; rm -rf /opt/mpp-armhf; mkdir -p /opt/mpp-armhf; }
# The updater daemon's toolchain, pinned: rustup 1.28.2 (sha256 checked) installs
# Rust 1.94.1, the version in daemons/updater/rust-toolchain.toml, plus the armhf target.
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN case "$(uname -m)" in \
      x86_64) a=x86_64 h=20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c;; \
      aarch64) a=aarch64 h=e3853c5a252fca15252d07cb23a1bdd9377a8c6f3efa01531109281ae47f841c;; \
      *) echo "no pinned rustup-init for $(uname -m)" >&2; exit 1;; \
    esac \
 && curl -sSfL -o /tmp/rustup-init \
      https://static.rust-lang.org/rustup/archive/1.28.2/$a-unknown-linux-gnu/rustup-init \
 && echo "$h  /tmp/rustup-init" | sha256sum -c - \
 && chmod +x /tmp/rustup-init \
 && /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.94.1 \
      -t armv7-unknown-linux-gnueabihf \
 && rm /tmp/rustup-init
