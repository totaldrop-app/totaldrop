# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Cross-build environment for multi-architecture Alpine Linux 3.23 (musl +
# Qt 6.10) .apk packages: runs 64-bit host rustc, clang/lld, and native Qt 6
# host tools against RSA-verified Alpine 3.23 foreign sysroots (armv7,
# ppc64le, riscv64, loongarch64) and verifies every built .apk offline under
# qemu-user (#783, #726).
FROM alpine:3.23@sha256:469c9ea410b9215eaee7976ba6c0639039b444be8e5d638f7abbada189971eb2
ARG ALPINE_TARGET=armv7
RUN set -eu; \
    extra_flags=""; \
    case "$ALPINE_TARGET" in \
      armv7) \
        rust_target=armv7-unknown-linux-musleabihf; \
        clang_triple=armv7a-alpine-linux-musleabihf; \
        alpine_chost=armv7-alpine-linux-musleabihf; \
        qemu_pkg=qemu-arm; \
        qemu_bin=qemu-arm; \
        extra_flags="-march=armv7-a -mfpu=vfpv3-d16 -mfloat-abi=hard" ;; \
      ppc64le) \
        rust_target=powerpc64le-unknown-linux-musl; \
        clang_triple=powerpc64le-alpine-linux-musl; \
        alpine_chost=powerpc64le-alpine-linux-musl; \
        qemu_pkg=qemu-ppc64le; \
        qemu_bin=qemu-ppc64le ;; \
      riscv64) \
        rust_target=riscv64gc-unknown-linux-musl; \
        clang_triple=riscv64-alpine-linux-musl; \
        alpine_chost=riscv64-alpine-linux-musl; \
        qemu_pkg=qemu-riscv64; \
        qemu_bin=qemu-riscv64 ;; \
      loongarch64) \
        rust_target=loongarch64-unknown-linux-musl; \
        clang_triple=loongarch64-alpine-linux-musl; \
        alpine_chost=loongarch64-alpine-linux-musl; \
        qemu_pkg=qemu-loongarch64; \
        qemu_bin=qemu-loongarch64 ;; \
      *) echo "unsupported Alpine cross architecture: $ALPINE_TARGET" >&2; exit 1 ;; \
    esac; \
    apk add --no-cache \
      abuild alpine-sdk bash ca-certificates clang curl file git \
      hicolor-icon-theme libarchive-tools libxcb-dev lld llvm pkgconf \
      qt6-qtbase-dev qt6-qtdeclarative-dev qt6-qtsvg-dev qt6-qtwayland-dev \
      xdg-desktop-portal "$qemu_pkg"; \
    S="/sysroot/$ALPINE_TARGET"; \
    mkdir -p "$S/etc/apk/keys"; \
    cp /usr/share/apk/keys/"$ALPINE_TARGET"/*.pub "$S/etc/apk/keys/"; \
    cp /etc/apk/repositories "$S/etc/apk/repositories"; \
    for attempt in 1 2 3; do \
      apk --arch "$ALPINE_TARGET" --root "$S" --initdb --no-scripts --no-cache add \
        musl-dev g++ libxcb-dev qt6-qtbase-dev qt6-qtdeclarative-dev qt6-qtsvg-dev qt6-qtwayland-dev && break; \
      [ "$attempt" -lt 3 ] || exit 1; \
      sleep 5; \
    done; \
    find "$S" -type l | while IFS= read -r l; do \
      t=$(readlink "$l"); \
      case "$t" in /*) ln -snf "$S$t" "$l" ;; esac; \
    done; \
    [ -d "$S/usr/lib/gcc/$alpine_chost" ] || { echo "missing target GCC runtime in $S/usr/lib/gcc/$alpine_chost" >&2; exit 1; }; \
    case "$S$alpine_chost$clang_triple$qemu_bin" in \
      *"'"*) echo "unsafe single quote in toolchain path or triple" >&2; exit 1 ;; \
    esac; \
    printf '#!/bin/sh\nunset PKG_CONFIG_PATH\nexport PKG_CONFIG_SYSROOT_DIR='\''%s'\''\nexport PKG_CONFIG_LIBDIR='\''%s/usr/lib/pkgconfig:%s/usr/share/pkgconfig'\''\nexec /usr/bin/pkgconf "$@"\n' \
      "$S" "$S" "$S" > /usr/local/bin/cross-pkg-config; \
    chmod 0755 /usr/local/bin/cross-pkg-config; \
    host_qt=$(pkgconf --modversion Qt6Core); \
    target_qt=$(/usr/local/bin/cross-pkg-config --modversion Qt6Core); \
    host_qml=$(pkgconf --modversion Qt6Qml); \
    target_qml=$(/usr/local/bin/cross-pkg-config --modversion Qt6Qml); \
    qt_libexec=/usr/lib/qt6/libexec; \
    if [ "$host_qt" != "$target_qt" ] || [ "$host_qml" != "$target_qml" ]; then \
      qt_libexec=/usr/local/libexec/cross-qt6; \
      mkdir -p "$qt_libexec" /usr/lib/qt6/libexec.host; \
      wrapped=0; \
      for tool in "$S"/usr/lib/qt6/libexec/*; do \
        [ -f "$tool" ] && [ -x "$tool" ] || continue; \
        name=$(basename "$tool"); \
        if file -bL "$tool" | grep -q '^ELF '; then \
          case "$tool" in \
            *"'"*) echo "unsafe single quote in Qt tool path: $tool" >&2; exit 1 ;; \
          esac; \
          printf '#!/bin/sh\nexec '\''/usr/bin/%s'\'' -L '\''%s'\'' -E '\''LD_LIBRARY_PATH=/lib:/usr/lib'\'' '\''%s'\'' "$@"\n' \
            "$qemu_bin" "$S" "$tool" > "$qt_libexec/$name"; \
          chmod 0755 "$qt_libexec/$name"; \
          if [ -e "/usr/lib/qt6/libexec/$name" ] || [ -L "/usr/lib/qt6/libexec/$name" ]; then \
            mv "/usr/lib/qt6/libexec/$name" "/usr/lib/qt6/libexec.host/$name"; \
          fi; \
          cp -p "$qt_libexec/$name" "/usr/lib/qt6/libexec/$name"; \
          wrapped=$((wrapped + 1)); \
        fi; \
      done; \
      [ "$wrapped" -gt 0 ] || { echo "no target Qt 6 ELF tools found in $S/usr/lib/qt6/libexec" >&2; exit 1; }; \
      for req in moc rcc qmlcachegen qmltyperegistrar; do \
        [ -x "$qt_libexec/$req" ] && [ -x "/usr/lib/qt6/libexec/$req" ] || { echo "missing wrapped Qt 6 tool: $req" >&2; exit 1; }; \
      done; \
    fi; \
    printf '#!/bin/sh\nexec clang --target='\''%s'\'' --gcc-triple='\''%s'\'' --sysroot='\''%s'\'' -fuse-ld=lld %s "$@"\n' \
      "$clang_triple" "$alpine_chost" "$S" "$extra_flags" > /usr/local/bin/cross-clang; \
    printf '#!/bin/sh\nexec clang++ --target='\''%s'\'' --gcc-triple='\''%s'\'' --sysroot='\''%s'\'' -fuse-ld=lld %s "$@"\n' \
      "$clang_triple" "$alpine_chost" "$S" "$extra_flags" > /usr/local/bin/cross-clang++; \
    printf '#!/bin/sh\nexec llvm-ar "$@"\n' > /usr/local/bin/cross-ar; \
    printf '#!/bin/sh\nexec llvm-strip "$@"\n' > "/usr/local/bin/${alpine_chost}-strip"; \
    printf '#!/bin/sh\nset -eu\n[ "$#" -eq 2 ] && [ "$1" = "-query" ] || exec /usr/bin/qmake6 "$@"\ncase "$2" in\n  QT_INSTALL_HEADERS|QT_INSTALL_HEADERS/get)   printf '\''%%s\\n'\'' '\''%s/usr/include/qt6'\'' ;;\n  QT_INSTALL_LIBS|QT_INSTALL_LIBS/get)         printf '\''%%s\\n'\'' '\''%s/usr/lib'\'' ;;\n  QT_INSTALL_PREFIX|QT_INSTALL_PREFIX/get)     printf '\''%%s\\n'\'' '\''%s/usr'\'' ;;\n  QT_INSTALL_PLUGINS|QT_INSTALL_PLUGINS/get)   printf '\''%%s\\n'\'' '\''%s/usr/lib/qt6/plugins'\'' ;;\n  QT_INSTALL_LIBEXECS|QT_INSTALL_LIBEXECS/get) printf '\''%%s\\n'\'' '\''%s'\'' ;;\n  QT_HOST_LIBEXECS|QT_HOST_LIBEXECS/get)       printf '\''%%s\\n'\'' '\''%s'\'' ;;\n  QT_INSTALL_BINS|QT_INSTALL_BINS/get)         printf '\''%%s\\n'\'' '\''/usr/lib/qt6/bin'\'' ;;\n  QT_VERSION)                                  exec /usr/local/bin/cross-pkg-config --modversion Qt6Core ;;\n  *) exec /usr/bin/qmake6 "$@" ;;\nesac\n' \
      "$S" "$S" "$S" "$S" "$qt_libexec" "$qt_libexec" > /usr/local/bin/cross-qmake6; \
    chmod 0755 /usr/local/bin/cross-clang /usr/local/bin/cross-clang++ \
      /usr/local/bin/cross-ar "/usr/local/bin/${alpine_chost}-strip" /usr/local/bin/cross-qmake6
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
# rustup-init from a fixed rustup release, checked against its sha256
# before it runs (no curl | sh).
ARG RUSTUP_VERSION=1.29.3
ARG RUSTUP_SHA256_X86_64=1552169aba2836777136ccff7a381e95c17233b5d8250cd5e10ae3cb971bfcfc
ARG RUSTUP_SHA256_AARCH64=956deacdc27ab82ae7ac821d5d3e9e95e4795d476d17efe99743bb8531ca1031
RUN set -eu; arch=$(uname -m); \
    case "$arch" in \
      x86_64) sum=$RUSTUP_SHA256_X86_64 ;; \
      aarch64) sum=$RUSTUP_SHA256_AARCH64 ;; \
      *) echo "no rustup-init checksum for $arch" >&2; exit 1 ;; \
    esac; \
    case "$ALPINE_TARGET" in \
      armv7)       rust_target=armv7-unknown-linux-musleabihf ;; \
      ppc64le)     rust_target=powerpc64le-unknown-linux-musl ;; \
      riscv64)     rust_target=riscv64gc-unknown-linux-musl ;; \
      loongarch64) rust_target=loongarch64-unknown-linux-musl ;; \
      *) echo "unsupported Alpine cross architecture: $ALPINE_TARGET" >&2; exit 1 ;; \
    esac; \
    curl -sSfL --proto '=https' --tlsv1.2 --connect-timeout 30 --max-time 120 -o /tmp/rustup-init \
      "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-musl/rustup-init"; \
    echo "$sum  /tmp/rustup-init" | sha256sum -c -; \
    chmod +x /tmp/rustup-init; \
    /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.99.1; \
    rm /tmp/rustup-init; \
    rustup target add "$rust_target"; \
    chmod -R a+rX,go-w /opt/rustup /opt/cargo
ENV CARGO_HOME=/tmp/cargo
RUN adduser -D -G abuild builder
