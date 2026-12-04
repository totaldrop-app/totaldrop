# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Cross-build environment for multi-architecture openSUSE Tumbleweed (Qt 6.12)
# .rpm packages: runs 64-bit host rustc, clang/lld, and native Qt 6 host tools
# (moc, rcc, qmlcachegen) against a GPG-verified openSUSE Tumbleweed Ports
# sysroot (#758).
FROM opensuse/tumbleweed:latest@sha256:733d0aa60a8495a4e68c3e67dd0384a762d852b5a00812714dd1f187efed8dd4
ARG RPM_ARCH=riscv64
RUN set -eu; \
    extra_flags=""; \
    libdir="lib64"; \
    case "$RPM_ARCH" in \
      armv7hl) \
        port=armv7hl; libdir=lib; qemu_bin=qemu-arm; \
        clang_triple=armv7-suse-linux-gnueabihf; \
        extra_flags="-march=armv7-a -mfpu=vfpv3-d16 -mfloat-abi=hard" ;; \
      ppc64le) \
        port=ppc; qemu_bin=qemu-ppc64le; \
        clang_triple=powerpc64le-suse-linux-gnu ;; \
      riscv64) \
        port=riscv; qemu_bin=qemu-riscv64; \
        clang_triple=riscv64-suse-linux-gnu ;; \
      s390x) \
        port=zsystems; qemu_bin=qemu-s390x; \
        clang_triple=s390x-suse-linux-gnu ;; \
      *) echo "unsupported openSUSE cross architecture: $RPM_ARCH" >&2; exit 1 ;; \
    esac; \
    zypper --non-interactive mr -d repo-openh264 repo-non-oss || true; \
    for attempt in 1 2 3; do \
      zypper --non-interactive --gpg-auto-import-keys refresh && \
      zypper --non-interactive install --no-recommends -y \
        rpm-build gcc-c++ clang lld llvm pkgconf pkgconf-pkg-config curl git tar gzip findutils file \
        ca-certificates ca-certificates-mozilla qemu-linux-user \
        qt6-macros qt6-base-devel qt6-declarative-devel qt6-quickcontrols2-devel \
        qt6-declarative-tools desktop-file-utils appstream-glib && break; \
      [ "$attempt" -lt 3 ] || exit 1; \
      sleep 5; \
    done; \
    S="/sysroot/$RPM_ARCH"; \
    mkdir -p "$S/usr/bin" "$S/usr/sbin" "$S/usr/lib" "$S/usr/lib64" "$S/etc/zypp/repos.d"; \
    ln -s usr/bin "$S/bin"; \
    ln -s usr/sbin "$S/sbin"; \
    ln -s usr/lib "$S/lib"; \
    ln -s usr/lib64 "$S/lib64"; \
    printf '[oss-%s]\nname=openSUSE Tumbleweed %s OSS\nenabled=1\nautorefresh=0\nbaseurl=https://download.opensuse.org/ports/%s/tumbleweed/repo/oss/\ngpgcheck=1\n' \
      "$RPM_ARCH" "$RPM_ARCH" "$port" > "$S/etc/zypp/repos.d/oss.repo"; \
    printf '[main]\narch = %s\n' "$RPM_ARCH" > "$S/etc/zypp/zypp.conf"; \
    for attempt in 1 2 3; do \
      ZYPP_CONF="$S/etc/zypp/zypp.conf" zypper --root "$S" --non-interactive --gpg-auto-import-keys refresh && \
      ZYPP_CONF="$S/etc/zypp/zypp.conf" zypper --root "$S" --non-interactive install --no-recommends --download-only -y \
        glibc-devel libstdc++-devel gcc-c++ qt6-base-devel qt6-declarative-devel \
        qt6-quickcontrols2-devel qt6-declarative-tools && break; \
      [ "$attempt" -lt 3 ] || exit 1; \
      sleep 5; \
    done; \
    rpm --root "$S" --initdb; \
    find "$S/var/cache/zypp/packages" -name '*.rpm' -print0 | \
      xargs -0 rpm --root "$S" -U --nodeps --noscripts --notriggers --ignorearch; \
    find "$S" -type l | while IFS= read -r l; do \
      t=$(readlink "$l"); \
      case "$t" in /*) ln -snf "$S$t" "$l" ;; esac; \
    done; \
    rm -rf "$S/var/cache"; \
    zypper --non-interactive clean --all; \
    gcc_triple=$(ls "$S/usr/$libdir/gcc/" | head -1); \
    [ -n "$gcc_triple" ] || { echo "missing target GCC runtime in $S/usr/$libdir/gcc" >&2; exit 1; }; \
    printf '#!/bin/sh\nunset PKG_CONFIG_PATH\nexport PKG_CONFIG_SYSROOT_DIR=%s\nexport PKG_CONFIG_LIBDIR=%s/usr/%s/pkgconfig:%s/usr/share/pkgconfig\nexec pkgconf "$@"\n' \
      "$S" "$S" "$libdir" "$S" > /usr/local/bin/cross-pkg-config; \
    chmod 0755 /usr/local/bin/cross-pkg-config; \
    host_qt=$(pkgconf --modversion Qt6Core); \
    target_qt=$(/usr/local/bin/cross-pkg-config --modversion Qt6Core); \
    qt_libexec=/usr/libexec/qt6; \
    if [ "$host_qt" != "$target_qt" ]; then \
      qt_libexec=/usr/local/libexec/cross-qt6; \
      mkdir -p "$qt_libexec"; \
      guest_ld="/usr/$libdir"; \
      for d in $(grep -hvE '^[[:space:]]*(#|$)' "$S"/etc/ld.so.conf.d/*.conf 2>/dev/null || true); do \
        guest_ld="$guest_ld:$d"; \
      done; \
      for tool in "$S"/usr/libexec/qt6/*; do \
        [ -f "$tool" ] && [ -x "$tool" ] || continue; \
        name=$(basename "$tool"); \
        if file -L "$tool" | grep -q ELF; then \
          printf '#!/bin/sh\nexec /usr/bin/%s -L %s -E LD_LIBRARY_PATH=%s %s "$@"\n' \
            "$qemu_bin" "$S" "$guest_ld" "$tool" > "$qt_libexec/$name"; \
          chmod 0755 "$qt_libexec/$name"; \
        else \
          ln -snf "$tool" "$qt_libexec/$name"; \
        fi; \
      done; \
    fi; \
    printf '#!/bin/sh\nexec clang --target=%s --gcc-triple=%s --sysroot=%s -fuse-ld=lld %s "$@"\n' \
      "$clang_triple" "$gcc_triple" "$S" "$extra_flags" > /usr/local/bin/cross-clang; \
    printf '#!/bin/sh\nexec clang++ --target=%s --gcc-triple=%s --sysroot=%s -fuse-ld=lld %s "$@"\n' \
      "$clang_triple" "$gcc_triple" "$S" "$extra_flags" > /usr/local/bin/cross-clang++; \
    printf '#!/bin/sh\nexec llvm-ar "$@"\n' > /usr/local/bin/cross-ar; \
    printf '#!/bin/sh\nset -eu\n[ "${1:-}" = "-query" ] || exec /usr/lib64/qt6/bin/qmake "$@"\ncase "${2:-}" in\n  QT_INSTALL_HEADERS)  echo "%s/usr/include/qt6" ;;\n  QT_INSTALL_LIBS)     echo "%s/usr/%s" ;;\n  QT_INSTALL_PREFIX)   echo "%s/usr" ;;\n  QT_INSTALL_PLUGINS)  echo "%s/usr/%s/qt6/plugins" ;;\n  QT_INSTALL_LIBEXECS) echo "%s" ;;\n  QT_HOST_LIBEXECS)    echo "%s" ;;\n  QT_VERSION)          exec /usr/local/bin/cross-pkg-config --modversion Qt6Core ;;\n  *) exec /usr/lib64/qt6/bin/qmake "$@" ;;\nesac\n' \
      "$S" "$S" "$libdir" "$S" "$S" "$libdir" "$qt_libexec" "$qt_libexec" > /usr/local/bin/cross-qmake6; \
    chmod 0755 /usr/local/bin/cross-clang /usr/local/bin/cross-clang++ \
      /usr/local/bin/cross-ar /usr/local/bin/cross-qmake6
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
      armv7hl) rust_target=armv7-unknown-linux-gnueabihf ;; \
      ppc64le) rust_target=powerpc64le-unknown-linux-gnu ;; \
      riscv64) rust_target=riscv64gc-unknown-linux-gnu ;; \
      s390x)   rust_target=s390x-unknown-linux-gnu ;; \
    esac; \
    curl -sSfo /tmp/rustup-init "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-gnu/rustup-init"; \
    echo "$sum  /tmp/rustup-init" | sha256sum -c -; \
    chmod +x /tmp/rustup-init; \
    /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.99.1 -t "$rust_target"; \
    rm /tmp/rustup-init; \
    chmod -R a+rwX /opt/rustup /opt/cargo
