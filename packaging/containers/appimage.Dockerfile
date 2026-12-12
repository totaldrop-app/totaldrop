# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Build environment for Universal Linux .AppImage (x86_64, aarch64, armhf)
# and Portable Desktop .tar.gz bundles (x86_64, aarch64, armhf, ppc64le,
# riscv64, s390x) bundling Debian 13's Qt 6.8.2 runtime (#761, #726).
#
# Leave TARGET_ARCH empty for a native build (x86_64 or aarch64), or pass
# --build-arg TARGET_ARCH=armhf|ppc64le|riscv64|s390x for a zero-QEMU
# Debian multiarch cross-build.
FROM debian:trixie@sha256:3cda3ca472ce45507a5109c6a3907093e24d9ae67d55954c9a07a45665dafba2
ARG TARGET_ARCH=""
RUN set -eu; \
    host_arch=$(uname -m); \
    target_arch=${TARGET_ARCH:-$host_arch}; \
    case "$target_arch" in \
      x86_64)  deb_arch=amd64 ;; \
      aarch64) deb_arch=arm64 ;; \
      armhf)   deb_arch=armhf ;; \
      ppc64le) deb_arch=ppc64el ;; \
      riscv64) deb_arch=riscv64 ;; \
      s390x)   deb_arch=s390x ;; \
      *) echo "unsupported AppImage/portable architecture: $target_arch" >&2; exit 1 ;; \
    esac; \
    host_deb=$(dpkg --print-architecture); \
    if [ "$deb_arch" != "$host_deb" ]; then \
      dpkg --add-architecture "$deb_arch"; \
      cross_pkg="crossbuild-essential-$deb_arch qemu-user"; \
      suf=":$deb_arch"; \
    else \
      cross_pkg=""; \
      suf=""; \
    fi; \
    apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      build-essential $cross_pkg lld ca-certificates curl git file binutils \
      patchelf squashfs-tools desktop-file-utils appstream python3 \
      qt6-base-dev-tools qt6-declarative-dev-tools \
      libwayland-bin wayland-protocols \
      "pkgconf$suf" "libxcb1-dev$suf" "qt6-base-dev$suf" "qt6-base-private-dev$suf" \
      "qt6-declarative-dev$suf" "libwayland-dev$suf" \
      "qml6-module-qtqml-workerscript$suf" "qml6-module-qtquick$suf" \
      "qml6-module-qtquick-controls$suf" "qml6-module-qtquick-layouts$suf" \
      "qml6-module-qtquick-shapes$suf" "qml6-module-qtquick-templates$suf" \
      "qml6-module-qtquick-window$suf" "qt6-svg-plugins$suf" "qt6-wayland$suf" \
      "qt6-xdgdesktopportal-platformtheme$suf" \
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
    target_arch=${TARGET_ARCH:-$arch}; \
    case "$target_arch" in \
      x86_64)  rust_target=x86_64-unknown-linux-gnu ;; \
      aarch64) rust_target=aarch64-unknown-linux-gnu ;; \
      armhf)   rust_target=armv7-unknown-linux-gnueabihf ;; \
      ppc64le) rust_target=powerpc64le-unknown-linux-gnu ;; \
      riscv64) rust_target=riscv64gc-unknown-linux-gnu ;; \
      s390x)   rust_target=s390x-unknown-linux-gnu ;; \
    esac; \
    curl -sSfo /tmp/rustup-init "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-gnu/rustup-init"; \
    echo "$sum  /tmp/rustup-init" | sha256sum -c -; \
    chmod +x /tmp/rustup-init; \
    if [ "$target_arch" != "$arch" ]; then \
      /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.99.1 -t "$rust_target"; \
    else \
      /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.99.1; \
    fi; \
    rm /tmp/rustup-init; \
    chmod -R a+rX,go-w /opt/rustup /opt/cargo
ENV CARGO_HOME=/tmp/cargo
# AppImage type2-runtime (statically linked musl + libfuse3, no libfuse2
# dependency) from a fixed immutable release tag, checked against its sha256.
ARG APPIMAGE_RUNTIME_VERSION=20251108
ARG APPIMAGE_RUNTIME_SHA256_X86_64=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
ARG APPIMAGE_RUNTIME_SHA256_AARCH64=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
ARG APPIMAGE_RUNTIME_SHA256_ARMHF=e9060d37577b8a29914ec12d8740add24e19ff29012fb1fa0f60daf62db0688d
RUN set -eu; \
    target_arch=${TARGET_ARCH:-$(uname -m)}; \
    rt_sum=""; \
    case "$target_arch" in \
      x86_64)  rt_sum=$APPIMAGE_RUNTIME_SHA256_X86_64 ;; \
      aarch64) rt_sum=$APPIMAGE_RUNTIME_SHA256_AARCH64 ;; \
      armhf)   rt_sum=$APPIMAGE_RUNTIME_SHA256_ARMHF ;; \
      ppc64le|riscv64|s390x) rt_sum="" ;; \
      *) echo "unsupported AppImage architecture: $target_arch" >&2; exit 1 ;; \
    esac; \
    mkdir -p /opt/appimage; \
    if [ -n "$rt_sum" ]; then \
      curl -sSLfo "/opt/appimage/runtime-$target_arch" \
        "https://github.com/AppImage/type2-runtime/releases/download/$APPIMAGE_RUNTIME_VERSION/runtime-$target_arch"; \
      echo "$rt_sum  /opt/appimage/runtime-$target_arch" | sha256sum -c -; \
      chmod 0644 "/opt/appimage/runtime-$target_arch"; \
    fi
