# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Reproducible cross-build environment for standalone Linux CLI (.tar.gz)
# archives across all 8 Linux CPU architectures (ADR 0015, #727):
#   x86_64-unknown-linux-musl, aarch64-unknown-linux-musl,
#   i686-unknown-linux-musl, armv7-unknown-linux-musleabihf,
#   riscv64gc-unknown-linux-musl, powerpc64le-unknown-linux-musl,
#   loongarch64-unknown-linux-musl, s390x-unknown-linux-gnu.
FROM debian:trixie@sha256:3cda3ca472ce45507a5109c6a3907093e24d9ae67d55954c9a07a45665dafba2
ARG RUST_TARGET=x86_64-unknown-linux-musl
RUN set -eu; \
    extra=""; \
    case "$RUST_TARGET" in \
      x86_64-unknown-linux-musl) \
        dpkg --add-architecture amd64; extra="musl-dev:amd64" ;; \
      aarch64-unknown-linux-musl) \
        dpkg --add-architecture arm64; extra="musl-dev:arm64" ;; \
      i686-unknown-linux-musl) \
        dpkg --add-architecture i386; extra="musl-dev:i386" ;; \
      armv7-unknown-linux-musleabihf) \
        dpkg --add-architecture armhf; extra="musl-dev:armhf" ;; \
      riscv64gc-unknown-linux-musl) \
        dpkg --add-architecture riscv64; extra="musl-dev:riscv64" ;; \
      powerpc64le-unknown-linux-musl) \
        dpkg --add-architecture ppc64el; extra="musl-dev:ppc64el" ;; \
      loongarch64-unknown-linux-musl) \
        extra="" ;; \
      s390x-unknown-linux-gnu) \
        extra="gcc-s390x-linux-gnu libc6-dev-s390x-cross" ;; \
      *) echo "unsupported Linux CLI target: $RUST_TARGET" >&2; exit 1 ;; \
    esac; \
    apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      clang lld llvm binutils gcc libc6-dev qemu-user ca-certificates curl git xz-utils $extra \
    && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
# rustup-init from a fixed rustup release, checked against its sha256
# before it runs (no curl | sh).
ARG RUSTUP_VERSION=1.29.3
ARG RUSTUP_SHA256_X86_64=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
ARG RUSTUP_SHA256_AARCH64=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282
RUN set -eu; arch=$(uname -m); \
    case "$arch" in \
      x86_64) sum=$RUSTUP_SHA256_X86_64 ;; \
      aarch64) sum=$RUSTUP_SHA256_AARCH64 ;; \
      *) echo "no rustup-init checksum for $arch" >&2; exit 1 ;; \
    esac; \
    curl --proto '=https' --tlsv1.2 --connect-timeout 30 --max-time 120 -sSfo /tmp/rustup-init "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-gnu/rustup-init"; \
    echo "$sum  /tmp/rustup-init" | sha256sum -c -; \
    chmod +x /tmp/rustup-init; \
    /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.99.1 -t "$RUST_TARGET"; \
    rm /tmp/rustup-init; \
    chmod -R a+rX,go-w /opt/rustup /opt/cargo
ENV CARGO_HOME=/tmp/cargo
