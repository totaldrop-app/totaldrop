# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Cross-build environment for multi-architecture Debian 13 (Qt 6.8) .deb
# packages: runs 64-bit host rustc and native Qt host tools (moc, rcc,
# qmlcachegen) against a foreign Debian multiarch Qt 6 sysroot (#727).
FROM debian:trixie@sha256:3cda3ca472ce45507a5109c6a3907093e24d9ae67d55954c9a07a45665dafba2
ARG DEB_ARCH=armhf
RUN set -eu; \
    case "$DEB_ARCH" in \
      amd64|arm64|armhf|ppc64el|riscv64|s390x) ;; \
      *) echo "unsupported Debian architecture: $DEB_ARCH" >&2; exit 1 ;; \
    esac; \
    host_arch=$(dpkg --print-architecture); \
    if [ "$DEB_ARCH" != "$host_arch" ]; then \
      dpkg --add-architecture "$DEB_ARCH"; \
      cross_pkg="crossbuild-essential-$DEB_ARCH"; \
    else \
      cross_pkg=""; \
    fi; \
    apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      build-essential $cross_pkg debhelper devscripts fakeroot lld qemu-user \
      ca-certificates curl git lintian \
      qt6-base-dev-tools qt6-declarative-dev-tools \
      libwayland-bin wayland-protocols \
      "pkgconf:$DEB_ARCH" "libxcb1-dev:$DEB_ARCH" "qt6-base-dev:$DEB_ARCH" \
      "qt6-base-private-dev:$DEB_ARCH" "qt6-declarative-dev:$DEB_ARCH" \
      "libwayland-dev:$DEB_ARCH" \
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
    case "$DEB_ARCH" in \
      amd64) rust_target=x86_64-unknown-linux-gnu ;; \
      arm64) rust_target=aarch64-unknown-linux-gnu ;; \
      armhf) rust_target=armv7-unknown-linux-gnueabihf ;; \
      ppc64el) rust_target=powerpc64le-unknown-linux-gnu ;; \
      riscv64) rust_target=riscv64gc-unknown-linux-gnu ;; \
      s390x) rust_target=s390x-unknown-linux-gnu ;; \
      *) echo "unsupported Debian architecture: $DEB_ARCH" >&2; exit 1 ;; \
    esac; \
    curl --proto '=https' --tlsv1.2 --connect-timeout 30 --max-time 120 -sSfo /tmp/rustup-init "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-gnu/rustup-init"; \
    echo "$sum  /tmp/rustup-init" | sha256sum -c -; \
    chmod +x /tmp/rustup-init; \
    /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.99.1 -t "$rust_target"; \
    rm /tmp/rustup-init; \
    chmod -R a+rX,go-w /opt/rustup /opt/cargo
ENV CARGO_HOME=/tmp/cargo
