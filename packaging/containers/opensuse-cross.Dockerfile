# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Cross-build environment for multi-architecture openSUSE Tumbleweed (Qt 6.12)
# .rpm packages: runs 64-bit host rustc, clang/lld, and native Qt 6 host tools
# (moc, rcc, qmlcachegen) against a GPG-verified openSUSE Tumbleweed Ports
# sysroot (#758). When a Port lags x86_64 by a Qt patch version, target Qt 6
# libexec tools are wrapped under qemu-linux-user.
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
    sed -i 's|^baseurl=http://download\.opensuse\.org/|baseurl=https://download.opensuse.org/|' \
      /etc/zypp/repos.d/repo-oss.repo /etc/zypp/repos.d/repo-update.repo; \
    for attempt in 1 2 3; do \
      zypper --non-interactive refresh && \
      zypper --non-interactive dup --no-recommends && \
      zypper --non-interactive install --no-recommends -y \
        rpm-build cpio gcc-c++ clang lld llvm pkgconf pkgconf-pkg-config curl gpg2 git tar gzip findutils file \
        ca-certificates ca-certificates-mozilla qemu-linux-user \
        qt6-macros qt6-base-devel qt6-core-private-devel qt6-gui-private-devel \
        qt6-declarative-devel qt6-quickcontrols2-devel qt6-declarative-tools \
        wayland-devel wayland-protocols-devel desktop-file-utils appstream-glib && break; \
      [ "$attempt" -lt 3 ] || exit 1; \
      sleep 5; \
    done; \
    S="/sysroot/$RPM_ARCH"; \
    mkdir -p "$S/usr/bin" "$S/usr/sbin" "$S/usr/lib" "$S/usr/lib64" "$S/etc/zypp/repos.d"; \
    ln -s usr/bin "$S/bin"; \
    ln -s usr/sbin "$S/sbin"; \
    ln -s usr/lib "$S/lib"; \
    ln -s usr/lib64 "$S/lib64"; \
    rpm --root "$S" --initdb; \
    for key in /usr/lib/rpm/gnupg/keys/*.asc; do \
      [ -f "$key" ] || continue; \
      rpm --root "$S" --import "$key"; \
    done; \
    [ -n "$(rpm --root "$S" -qa 'gpg-pubkey*')" ] || { echo "failed to seed host openSUSE GPG keys into $S" >&2; exit 1; }; \
    printf '[oss-%s]\nname=openSUSE Tumbleweed %s OSS\nenabled=1\nautorefresh=0\nbaseurl=https://download.opensuse.org/ports/%s/tumbleweed/repo/oss/\ngpgcheck=1\n' \
      "$RPM_ARCH" "$RPM_ARCH" "$port" > "$S/etc/zypp/repos.d/oss.repo"; \
    printf '[main]\narch = %s\n' "$RPM_ARCH" > "$S/etc/zypp/zypp.conf"; \
    for attempt in 1 2 3; do \
      if [ "$port" = "zsystems" ]; then \
        gpg_tmp=$(mktemp -d); \
        if curl -sSfo "$gpg_tmp/zsystems.key" --proto '=https' --tlsv1.2 --connect-timeout 30 --max-time 120 \
            "https://download.opensuse.org/ports/zsystems/tumbleweed/repo/oss/repodata/repomd.xml.key"; then \
          begin_cnt=$( (grep -Fo -- '-----BEGIN PGP PUBLIC KEY BLOCK-----' "$gpg_tmp/zsystems.key" || true) | wc -l ); \
          end_cnt=$( (grep -Fo -- '-----END PGP PUBLIC KEY BLOCK-----' "$gpg_tmp/zsystems.key" || true) | wc -l ); \
          if [ "$begin_cnt" -ne 1 ] || [ "$end_cnt" -ne 1 ]; then \
            rm -rf "$gpg_tmp"; echo "unexpected openSUSE zSystems GPG armor block count: begin=$begin_cnt end=$end_cnt" >&2; exit 1; \
          fi; \
          if ! gpg --homedir "$gpg_tmp" --batch --import "$gpg_tmp/zsystems.key" || \
             ! gpg_out=$(gpg --homedir "$gpg_tmp" --batch --list-keys --with-colons); then \
            rm -rf "$gpg_tmp"; echo "failed to parse openSUSE zSystems GPG key" >&2; exit 1; \
          fi; \
          fps=$(printf '%s\n' "$gpg_out" | sed -n 's/^fpr:::::::::\([0-9A-F]*\):$/\1/p'); \
          case "$fps" in \
            F00C20EF1E1114C9B5F69B2276CA4244F6AB3975|AD485664E901B867051AB15F35A2F86E29B700A4) \
              if ! gpg --homedir "$gpg_tmp" --batch --armor --export "$fps" > "$gpg_tmp/verified.asc" || \
                 [ ! -s "$gpg_tmp/verified.asc" ] || \
                 ! rpm --root "$S" --import "$gpg_tmp/verified.asc"; then \
                rm -rf "$gpg_tmp"; echo "failed to import verified openSUSE zSystems GPG key" >&2; exit 1; \
              fi ;; \
            *) rm -rf "$gpg_tmp"; echo "unexpected openSUSE zSystems GPG key fingerprint: $fps" >&2; exit 1 ;; \
          esac; \
        else \
          rm -rf "$gpg_tmp"; \
          [ "$attempt" -lt 3 ] || exit 1; \
          sleep 5; \
          continue; \
        fi; \
        rm -rf "$gpg_tmp"; \
      fi; \
      libz_cap="libz.so.1()(64bit)"; \
      [ "$libdir" = "lib" ] && libz_cap="libz.so.1"; \
      rm -rf "$S/var/cache/zypp/packages"; \
      ZYPP_CONF="$S/etc/zypp/zypp.conf" zypper --root "$S" --non-interactive refresh && \
      ZYPP_CONF="$S/etc/zypp/zypp.conf" zypper --root "$S" --non-interactive install --no-recommends --download-only -y \
        glibc-devel libstdc++-devel gcc-c++ qt6-base-devel qt6-core-private-devel \
        qt6-gui-private-devel qt6-declarative-devel qt6-quickcontrols2-devel \
        qt6-declarative-tools wayland-devel wayland-protocols-devel "$libz_cap" && break; \
      [ "$attempt" -lt 3 ] || exit 1; \
      sleep 5; \
    done; \
    find "$S/var/cache/zypp/packages" -name '*.rpm' -print0 | \
      xargs -0 rpm --root "$S" -U --nodeps --noscripts --notriggers --ignorearch; \
    find "$S" -type l | while IFS= read -r l; do \
      t=$(readlink "$l"); \
      case "$t" in /*) ln -snf "$S$t" "$l" ;; esac; \
    done; \
    for so in "$S/usr/$libdir"/lib*.so.*; do \
      [ -f "$so" ] && [ ! -L "$so" ] || continue; \
      soname=$(llvm-readelf -d "$so" 2>/dev/null | sed -n 's/.*(SONAME).*Library soname: \[\([^]]*\)\].*/\1/p' | head -1); \
      if [ -n "$soname" ] && [ ! -e "$S/usr/$libdir/$soname" ]; then \
        ln -snf "$(basename "$so")" "$S/usr/$libdir/$soname"; \
      fi; \
    done; \
    if [ ! -e "$S/usr/$libdir/libz.so.1" ]; then \
      found_libz=$(find "$S/usr/$libdir" -name 'libz.so.1*' -type f | head -1); \
      if [ -n "$found_libz" ]; then \
        ln -snf "$(realpath --relative-to="$S/usr/$libdir" "$found_libz")" "$S/usr/$libdir/libz.so.1"; \
      else \
        echo "missing target libz.so.1 in $S/usr/$libdir; installed zlib packages:" >&2; \
        rpm --root "$S" -qa '*z*' >&2 || true; \
        find "$S" -name '*libz*' -ls >&2 || true; \
        exit 1; \
      fi; \
    fi; \
    want_endian="LSB"; [ "$RPM_ARCH" = "s390x" ] && want_endian="MSB"; \
    file -bL "$S/usr/$libdir/libz.so.1" | grep -q "$want_endian" || { \
      echo "unexpected libz.so.1 ELF endianness in $S/usr/$libdir:" >&2; \
      file -bL "$S/usr/$libdir/libz.so.1" >&2; \
      exit 1; \
    }; \
    rm -rf "$S/var/cache"; \
    zypper clean --all; \
    gcc_triple=""; \
    for d in "$S/usr/$libdir/gcc"/*; do \
      [ -d "$d" ] || continue; \
      gcc_triple=$(basename "$d"); \
      break; \
    done; \
    [ -n "$gcc_triple" ] || { echo "missing target GCC runtime in $S/usr/$libdir/gcc" >&2; exit 1; }; \
    case "$S$libdir$gcc_triple$clang_triple$qemu_bin" in \
      *"'"*) echo "unsafe single quote in toolchain path or triple" >&2; exit 1 ;; \
    esac; \
    printf '#!/bin/sh\nunset PKG_CONFIG_PATH\nexport PKG_CONFIG_SYSROOT_DIR='\''%s'\''\nexport PKG_CONFIG_LIBDIR='\''%s/usr/%s/pkgconfig:%s/usr/share/pkgconfig'\''\nexec /usr/bin/pkgconf "$@"\n' \
      "$S" "$S" "$libdir" "$S" > /usr/local/bin/cross-pkg-config; \
    chmod 0755 /usr/local/bin/cross-pkg-config; \
    host_qt=$(pkgconf --modversion Qt6Core); \
    target_qt=$(/usr/local/bin/cross-pkg-config --modversion Qt6Core); \
    host_qml=$(pkgconf --modversion Qt6Qml); \
    target_qml=$(/usr/local/bin/cross-pkg-config --modversion Qt6Qml); \
    qt_libexec=/usr/libexec/qt6; \
    if [ "$host_qt" != "$target_qt" ] || [ "$host_qml" != "$target_qml" ]; then \
      qt_libexec=/usr/local/libexec/cross-qt6; \
      mkdir -p "$qt_libexec" /usr/libexec/qt6 /usr/libexec/qt6.host; \
      guest_ld="/usr/$libdir"; \
      for conf in "$S"/etc/ld.so.conf.d/*.conf; do \
        [ -f "$conf" ] || continue; \
        while IFS= read -r d || [ -n "$d" ]; do \
          d=${d%%#*}; \
          d=${d#"${d%%[![:space:]]*}"}; \
          d=${d%"${d##*[![:space:]]}"}; \
          case "$d" in \
            /*) \
              case "$d" in \
                *"'"*|*,*|*:*|*[[:space:]]*) echo "unsafe ld.so.conf entry in $conf: $d" >&2; exit 1 ;; \
              esac; \
              case ":$guest_ld:" in \
                *":$d:"*) ;; \
                *) guest_ld="$guest_ld:$d" ;; \
              esac ;; \
          esac; \
        done < "$conf"; \
      done; \
      wrapped=0; \
      for tool in "$S"/usr/libexec/qt6/*; do \
        [ -f "$tool" ] && [ -x "$tool" ] || continue; \
        name=$(basename "$tool"); \
        if file -bL "$tool" | grep -q '^ELF '; then \
          case "$tool" in \
            *"'"*) echo "unsafe single quote in Qt tool path: $tool" >&2; exit 1 ;; \
          esac; \
          printf '#!/bin/sh\nexec '\''/usr/bin/%s'\'' -L '\''%s'\'' -E '\''LD_LIBRARY_PATH=%s'\'' '\''%s'\'' "$@"\n' \
            "$qemu_bin" "$S" "$guest_ld" "$tool" > "$qt_libexec/$name"; \
          chmod 0755 "$qt_libexec/$name"; \
          if [ -e "/usr/libexec/qt6/$name" ] || [ -L "/usr/libexec/qt6/$name" ]; then \
            mv "/usr/libexec/qt6/$name" "/usr/libexec/qt6.host/$name"; \
          fi; \
          cp -p "$qt_libexec/$name" "/usr/libexec/qt6/$name"; \
          wrapped=$((wrapped + 1)); \
        else \
          ln -snf "$tool" "$qt_libexec/$name"; \
        fi; \
      done; \
      [ "$wrapped" -gt 0 ] || { echo "no target Qt 6 ELF tools found in $S/usr/libexec/qt6" >&2; exit 1; }; \
      for req in moc rcc qmlcachegen qmltyperegistrar; do \
        [ -x "$qt_libexec/$req" ] && [ -x "/usr/libexec/qt6/$req" ] || { echo "missing wrapped Qt 6 tool: $req" >&2; exit 1; }; \
      done; \
    fi; \
    printf '#!/bin/sh\nexec clang --target='\''%s'\'' --gcc-triple='\''%s'\'' --sysroot='\''%s'\'' -fuse-ld=lld %s "$@"\n' \
      "$clang_triple" "$gcc_triple" "$S" "$extra_flags" > /usr/local/bin/cross-clang; \
    printf '#!/bin/sh\nexec clang++ --target='\''%s'\'' --gcc-triple='\''%s'\'' --sysroot='\''%s'\'' -fuse-ld=lld %s "$@"\n' \
      "$clang_triple" "$gcc_triple" "$S" "$extra_flags" > /usr/local/bin/cross-clang++; \
    printf '#!/bin/sh\nexec llvm-ar "$@"\n' > /usr/local/bin/cross-ar; \
    printf '#!/bin/sh\nset -eu\n[ "$#" -eq 2 ] && [ "$1" = "-query" ] || exec /usr/lib64/qt6/bin/qmake "$@"\ncase "$2" in\n  QT_INSTALL_HEADERS|QT_INSTALL_HEADERS/get)   printf '\''%%s\\n'\'' '\''%s/usr/include/qt6'\'' ;;\n  QT_INSTALL_LIBS|QT_INSTALL_LIBS/get)         printf '\''%%s\\n'\'' '\''%s/usr/%s'\'' ;;\n  QT_INSTALL_PREFIX|QT_INSTALL_PREFIX/get)     printf '\''%%s\\n'\'' '\''%s/usr'\'' ;;\n  QT_INSTALL_PLUGINS|QT_INSTALL_PLUGINS/get)   printf '\''%%s\\n'\'' '\''%s/usr/%s/qt6/plugins'\'' ;;\n  QT_INSTALL_LIBEXECS|QT_INSTALL_LIBEXECS/get) printf '\''%%s\\n'\'' '\''%s'\'' ;;\n  QT_HOST_LIBEXECS|QT_HOST_LIBEXECS/get)       printf '\''%%s\\n'\'' '\''%s'\'' ;;\n  QT_VERSION)                                  exec /usr/local/bin/cross-pkg-config --modversion Qt6Core ;;\n  *) exec /usr/lib64/qt6/bin/qmake "$@" ;;\nesac\n' \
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
      *) echo "unsupported openSUSE RPM architecture: $RPM_ARCH" >&2; exit 1 ;; \
    esac; \
    curl -sSfo /tmp/rustup-init --proto '=https' --tlsv1.2 --connect-timeout 30 --max-time 120 \
      "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$arch-unknown-linux-gnu/rustup-init"; \
    echo "$sum  /tmp/rustup-init" | sha256sum -c -; \
    chmod +x /tmp/rustup-init; \
    /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain 1.99.1 -t "$rust_target"; \
    rm /tmp/rustup-init; \
    chmod -R a+rX,go-w /opt/rustup /opt/cargo
ENV CARGO_HOME=/tmp/cargo
