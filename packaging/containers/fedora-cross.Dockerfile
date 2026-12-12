# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Cross-build environment for multi-architecture Fedora 44 (Qt 6.11) .rpm
# packages: runs 64-bit host rustc, clang/lld, and native Qt 6 host tools
# (moc, rcc, qmlcachegen) against a GPG-verified foreign Fedora 44 sysroot
# (#758).
FROM fedora:44@sha256:15da97ed9aa94dd3d92c3925eb89520f6c80e07ea7ee24cba848d1f8b6912b3e
ARG RPM_ARCH=ppc64le
RUN set -eu; \
    case "$RPM_ARCH" in \
      ppc64le) clang_triple=powerpc64le-redhat-linux-gnu; qemu_pkg=qemu-user-static-ppc ;; \
      s390x)   clang_triple=s390x-redhat-linux-gnu;       qemu_pkg=qemu-user-static-s390x ;; \
      *) echo "unsupported Fedora cross architecture: $RPM_ARCH" >&2; exit 1 ;; \
    esac; \
    for attempt in 1 2 3; do \
      dnf --setopt=gpgcheck=1 --setopt=localpkg_gpgcheck=1 install -y \
        rpm-build rpmdevtools cpio "$qemu_pkg" gcc-c++ clang lld llvm pkgconf curl git file \
        libxcb-devel qt6-qtbase-devel qt6-qtbase-private-devel qt6-qtdeclarative-devel \
        wayland-devel wayland-protocols-devel desktop-file-utils libappstream-glib && break; \
      [ "$attempt" -lt 3 ] || exit 1; \
      sleep 5; \
    done; \
    S="/sysroot/$RPM_ARCH"; \
    mkdir -p "$S/usr/bin" "$S/usr/lib" "$S/usr/lib64"; \
    ln -s usr/bin "$S/bin"; \
    ln -s usr/bin "$S/sbin"; \
    ln -s bin "$S/usr/sbin"; \
    ln -s usr/lib "$S/lib"; \
    ln -s usr/lib64 "$S/lib64"; \
    for attempt in 1 2 3; do \
      dnf --forcearch="$RPM_ARCH" --use-host-config --installroot="$S" \
        --setopt=gpgcheck=1 --setopt=localpkg_gpgcheck=1 \
        --setopt=tsflags=noscripts --setopt=install_weak_deps=False --releasever=44 \
        install -y glibc-devel libstdc++-devel gcc-c++ libxcb-devel \
        qt6-qtbase-devel qt6-qtbase-private-devel qt6-qtdeclarative-devel wayland-devel && break; \
      [ "$attempt" -lt 3 ] || exit 1; \
      sleep 5; \
    done; \
    find "$S" -type l | while IFS= read -r l; do \
      t=$(readlink "$l"); \
      case "$t" in /*) ln -snf "$S$t" "$l" ;; esac; \
    done; \
    dnf clean all; \
    rm -rf "$S/var/cache" "$S/var/lib/dnf"; \
    printf '#!/bin/sh\nunset PKG_CONFIG_PATH\nexport PKG_CONFIG_SYSROOT_DIR='\''%s'\''\nexport PKG_CONFIG_LIBDIR='\''%s/usr/lib64/pkgconfig:%s/usr/share/pkgconfig'\''\nexec /usr/bin/pkgconf "$@"\n' \
      "$S" "$S" "$S" > /usr/local/bin/cross-pkg-config; \
    printf '#!/bin/sh\nexec clang --target='\''%s'\'' --sysroot='\''%s'\'' -fuse-ld=lld "$@"\n' \
      "$clang_triple" "$S" > /usr/local/bin/cross-clang; \
    printf '#!/bin/sh\nexec clang++ --target='\''%s'\'' --sysroot='\''%s'\'' -fuse-ld=lld "$@"\n' \
      "$clang_triple" "$S" > /usr/local/bin/cross-clang++; \
    printf '#!/bin/sh\nexec llvm-ar "$@"\n' > /usr/local/bin/cross-ar; \
    printf '#!/bin/sh\nset -eu\n[ "$#" -eq 2 ] && [ "$1" = "-query" ] || exec /usr/lib64/qt6/bin/qmake "$@"\ncase "$2" in\n  QT_INSTALL_HEADERS|QT_INSTALL_HEADERS/get) printf '\''%%s\\n'\'' '\''%s/usr/include/qt6'\'' ;;\n  QT_INSTALL_LIBS|QT_INSTALL_LIBS/get)       printf '\''%%s\\n'\'' '\''%s/usr/lib64'\'' ;;\n  QT_INSTALL_PREFIX|QT_INSTALL_PREFIX/get)   printf '\''%%s\\n'\'' '\''%s/usr'\'' ;;\n  QT_INSTALL_PLUGINS|QT_INSTALL_PLUGINS/get) printf '\''%%s\\n'\'' '\''%s/usr/lib64/qt6/plugins'\'' ;;\n  QT_VERSION)                                exec /usr/local/bin/cross-pkg-config --modversion Qt6Core ;;\n  *) exec /usr/lib64/qt6/bin/qmake "$@" ;;\nesac\n' \
      "$S" "$S" "$S" "$S" > /usr/local/bin/cross-qmake6; \
    chmod 0755 /usr/local/bin/cross-clang /usr/local/bin/cross-clang++ \
      /usr/local/bin/cross-ar /usr/local/bin/cross-qmake6 /usr/local/bin/cross-pkg-config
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
    case "$RPM_ARCH" in \
      ppc64le) rust_target=powerpc64le-unknown-linux-gnu ;; \
      s390x)   rust_target=s390x-unknown-linux-gnu ;; \
      *) echo "unsupported Fedora RPM architecture: $RPM_ARCH" >&2; exit 1 ;; \
    esac; \
    curl -sSfo /tmp/rustup-init --proto '=https' --tlsv1.2 --connect-timeout 30 --max-time 120 \
      "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-gnu/rustup-init"; \
    echo "$sum  /tmp/rustup-init" | sha256sum -c -; \
    chmod +x /tmp/rustup-init; \
    /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.99.1 -t "$rust_target"; \
    rm /tmp/rustup-init; \
    chmod -R a+rX,go-w /opt/rustup /opt/cargo
ENV CARGO_HOME=/tmp/cargo
