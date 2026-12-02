# Modern build environment for the Seestar kernel: GCC 13 and Clang/LLD 18
# (ARM 32-bit hard-float). Default for Rockchip develop-6.1 and later.
# Dockerfile.gcc6 is the period-correct alternative for the stock 4.19.111.
FROM ubuntu@sha256:261d8cb462e9e7dba34577fd5e443220b1d9cc650157958bbab4523a5c5124e2

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
        gcc-arm-linux-gnueabihf binutils-arm-linux-gnueabihf \
        clang lld llvm \
        make bc bison flex libssl-dev libelf-dev python3 python-is-python3 lzop lz4 xz-utils kmod cpio \
        u-boot-tools device-tree-compiler git ca-certificates file gcc libc6-dev \
    && rm -rf /var/lib/apt/lists/*

COPY build.sh /usr/local/bin/seestar-kernel-build
WORKDIR /work
