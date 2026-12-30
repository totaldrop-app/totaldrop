# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Cross-build environment for multi-architecture Arch Linux (Qt 6.12)
# .pkg.tar.zst packages: runs 64-bit host rustc, clang/lld, and native Qt 6
# host tools (moc, rcc, qmlcachegen) against GPG-verified Arch Linux ARM
# (aarch64, armv7h) or Arch RISC-V (riscv64) sysroots (#782, #726). When a
# port lags x86_64 by a Qt patch version, target Qt 6 libexec tools are
# wrapped under qemu-user.
FROM archlinux:latest@sha256:41533ff3bb032b592d715e3b9cb77853bb2135778af096eb618cec6e80eac08c
ARG ARCH_TARGET=aarch64
# Keyring & signature trust model:
# - Arch RISC-V (riscv64) packages are signed with the archriscv key
#   (B5971F2C5C10A9A08C60030F786C63F330D7CB92) already included in upstream
#   archlinux-keyring populated via `pacman-key --populate archlinux`.
# - Arch Linux ARM (aarch64, armv7h) packages are signed with the ALARM primary
#   key (68B3537F39A313B3E574D06777193F152BDBE6A6), imported and strictly
#   verified below from HTTPS-only fallback mirrors.
# - `SigLevel = Required DatabaseOptional` enforces OpenPGP signatures on every
#   downloaded package archive; Arch Linux ARM does not publish detached sync
#   database (.db.sig) signatures upstream (leaving a mirror-level sync-DB
#   freeze/rollback assumption mitigated by HTTPS-only mirrors and pinned
#   source commits in CI).
RUN set -eu; \
    extra_flags=""; \
    need_alarm_key=0; \
    alarm_mirrors="https://fl.us.mirror.archlinuxarm.org https://nj.us.mirror.archlinuxarm.org https://de.mirror.archlinuxarm.org"; \
    case "$ARCH_TARGET" in \
      aarch64) \
        clang_triple=aarch64-unknown-linux-gnu; \
        qemu_bin=qemu-aarch64; \
        need_alarm_key=1 ;; \
      armv7h) \
        clang_triple=armv7a-unknown-linux-gnueabihf; \
        qemu_bin=qemu-arm; \
        extra_flags="-march=armv7-a -mfpu=vfpv3-d16 -mfloat-abi=hard"; \
        need_alarm_key=1 ;; \
      riscv64) \
        clang_triple=riscv64-unknown-linux-gnu; \
        qemu_bin=qemu-riscv64; \
        repo_core=https://archriscv.felixc.at/repo/core; \
        repo_extra=https://archriscv.felixc.at/repo/extra ;; \
      *) echo "unsupported Arch cross architecture: $ARCH_TARGET" >&2; exit 1 ;; \
    esac; \
    pacman -Syu --noconfirm --needed base-devel git rustup clang lld llvm pkgconf curl file \
      qemu-user qt6-base qt6-declarative qt6-wayland qt6-svg wayland wayland-protocols xdg-desktop-portal \
      hicolor-icon-theme namcap; \
    S="/sysroot/$ARCH_TARGET"; \
    mkdir -p "$S/var/lib/pacman" "$S/var/cache/pacman/pkg" /etc/pacman-cross.d/hooks; \
    pacman-key --gpgdir /etc/pacman-cross.d/gnupg --init; \
    pacman-key --gpgdir /etc/pacman-cross.d/gnupg --populate archlinux; \
    if [ "$need_alarm_key" = "1" ]; then \
      alarm_fpr="68B3537F39A313B3E574D06777193F152BDBE6A6"; \
      gpg_tmp=$(mktemp -d); \
      chmod 0700 "$gpg_tmp"; \
      key_ok=0; \
      for attempt in 1 2 3; do \
        for mirror in $alarm_mirrors; do \
          mirror_core="$mirror/$ARCH_TARGET/core"; \
          rm -f "$gpg_tmp/core.db" "$gpg_tmp/raw.gpg" "$gpg_tmp/verified.gpg" "$gpg_tmp"/archlinuxarm-keyring-*.pkg.tar.*; \
          if curl -sSfL --proto '=https' --tlsv1.2 --connect-timeout 30 --max-time 120 \
               -o "$gpg_tmp/core.db" "$mirror_core/core.db"; then \
            kr_desc=$(bsdtar -tf "$gpg_tmp/core.db" 2>/dev/null | grep -E '^archlinuxarm-keyring-[^/]+/desc$' | head -1 || true); \
            kr_file=""; \
            if [ -n "$kr_desc" ]; then \
              kr_file=$(bsdtar -xOf "$gpg_tmp/core.db" "$kr_desc" 2>/dev/null | awk '/^%FILENAME%$/{getline; print; exit}' || true); \
            fi; \
            if printf '%s\n' "$kr_file" | grep -qE '^archlinuxarm-keyring-[A-Za-z0-9._+-]+\.pkg\.tar\.[A-Za-z0-9]+$' && \
               ! printf '%s\n' "$kr_file" | grep -qF '..' && \
               curl -sSfL --proto '=https' --tlsv1.2 --connect-timeout 30 --max-time 120 \
                 -o "$gpg_tmp/$kr_file" "$mirror_core/$kr_file" && \
               bsdtar -xOf "$gpg_tmp/$kr_file" usr/share/pacman/keyrings/archlinuxarm.gpg > "$gpg_tmp/raw.gpg" && \
               gpg_ring=$(mktemp -d "$gpg_tmp/ring.XXXXXX") && chmod 0700 "$gpg_ring" && \
               gpg --homedir "$gpg_ring" --batch --import "$gpg_tmp/raw.gpg" && \
               gpg --homedir "$gpg_ring" --batch --export "$alarm_fpr" > "$gpg_tmp/verified.gpg" && \
               [ -s "$gpg_tmp/verified.gpg" ] && \
               gpg --homedir "$gpg_ring" --batch --show-keys --with-colons "$gpg_tmp/verified.gpg" | \
                 awk -F: -v want="$alarm_fpr" ' \
                   $1 == "pub" { pub++; if ($2 == "r" || $2 == "e" || $2 == "d" || $2 == "i") bad = 1; expect_fpr = 1; next } \
                   $1 == "fpr" && expect_fpr { primary_fpr = $10; expect_fpr = 0; next } \
                   { expect_fpr = 0 } \
                   END { exit !(pub == 1 && bad == 0 && primary_fpr == want) } \
                 '; then \
              pacman-key --gpgdir /etc/pacman-cross.d/gnupg --add "$gpg_tmp/verified.gpg"; \
              pacman-key --gpgdir /etc/pacman-cross.d/gnupg --lsign-key "$alarm_fpr"; \
              key_ok=1; \
              break 2; \
            fi; \
          fi; \
        done; \
        [ "$attempt" -lt 3 ] && sleep 5; \
      done; \
      rm -rf "$gpg_tmp"; \
      [ "$key_ok" = "1" ] || { echo "failed to verify Arch Linux ARM primary key $alarm_fpr" >&2; exit 1; }; \
    fi; \
    { \
      printf '[options]\nArchitecture = %s\nGPGDir = /etc/pacman-cross.d/gnupg\nHookDir = /etc/pacman-cross.d/hooks/\nSigLevel = Required DatabaseOptional\n[core]\n' "$ARCH_TARGET"; \
      if [ "$need_alarm_key" = "1" ]; then \
        for mirror in $alarm_mirrors; do printf 'Server = %s/%s/core\n' "$mirror" "$ARCH_TARGET"; done; \
      else \
        printf 'Server = %s\n' "$repo_core"; \
      fi; \
      printf '[extra]\n'; \
      if [ "$need_alarm_key" = "1" ]; then \
        for mirror in $alarm_mirrors; do printf 'Server = %s/%s/extra\n' "$mirror" "$ARCH_TARGET"; done; \
      else \
        printf 'Server = %s\n' "$repo_extra"; \
      fi; \
    } > /etc/pacman-cross.conf; \
    for attempt in 1 2 3; do \
      pacman --config /etc/pacman-cross.conf --root "$S" --cachedir "$S/var/cache/pacman/pkg" \
        --noconfirm --noscriptlet -Sy glibc libgcc libstdc++ gcc qt6-base qt6-declarative wayland wayland-protocols && break; \
      [ "$attempt" -lt 3 ] || exit 1; \
      sleep 5; \
    done; \
    find "$S" -type l | while IFS= read -r l; do \
      t=$(readlink "$l"); \
      case "$t" in /*) ln -snf "$S$t" "$l" ;; esac; \
    done; \
    rm -rf "$S/var/cache/pacman/pkg"; \
    pacman -Scc --noconfirm; \
    gcc_triple=""; \
    for d in "$S/usr/lib/gcc"/*; do \
      [ -d "$d" ] || continue; \
      gcc_triple=$(basename "$d"); \
      break; \
    done; \
    [ -n "$gcc_triple" ] || { echo "missing target GCC runtime in $S/usr/lib/gcc" >&2; exit 1; }; \
    case "$S$gcc_triple$clang_triple$qemu_bin" in \
      *"'"*) echo "unsafe single quote in toolchain path or triple" >&2; exit 1 ;; \
    esac; \
    printf '#!/bin/sh\nunset PKG_CONFIG_PATH\nexport PKG_CONFIG_SYSROOT_DIR='\''%s'\''\nexport PKG_CONFIG_LIBDIR='\''%s/usr/lib/pkgconfig:%s/usr/share/pkgconfig'\''\nexec /usr/bin/pkgconf "$@"\n' \
      "$S" "$S" "$S" > /usr/local/bin/cross-pkg-config; \
    chmod 0755 /usr/local/bin/cross-pkg-config; \
    host_qt=$(pkgconf --modversion Qt6Core); \
    target_qt=$(/usr/local/bin/cross-pkg-config --modversion Qt6Core); \
    host_qml=$(pkgconf --modversion Qt6Qml); \
    target_qml=$(/usr/local/bin/cross-pkg-config --modversion Qt6Qml); \
    qt_libexec=/usr/lib/qt6; \
    if [ "$host_qt" != "$target_qt" ] || [ "$host_qml" != "$target_qml" ]; then \
      qt_libexec=/usr/local/libexec/cross-qt6; \
      mkdir -p "$qt_libexec" /usr/lib/qt6.host; \
      wrapped=0; \
      for tool in "$S"/usr/lib/qt6/*; do \
        [ -f "$tool" ] && [ -x "$tool" ] || continue; \
        name=$(basename "$tool"); \
        if file -bL "$tool" | grep -q '^ELF '; then \
          case "$tool" in \
            *"'"*) echo "unsafe single quote in Qt tool path: $tool" >&2; exit 1 ;; \
          esac; \
          printf '#!/bin/sh\nexec '\''/usr/bin/%s'\'' -L '\''%s'\'' -E '\''LD_LIBRARY_PATH=/usr/lib'\'' '\''%s'\'' "$@"\n' \
            "$qemu_bin" "$S" "$tool" > "$qt_libexec/$name"; \
          chmod 0755 "$qt_libexec/$name"; \
          if [ -e "/usr/lib/qt6/$name" ] || [ -L "/usr/lib/qt6/$name" ]; then \
            mv "/usr/lib/qt6/$name" "/usr/lib/qt6.host/$name"; \
          fi; \
          cp -p "$qt_libexec/$name" "/usr/lib/qt6/$name"; \
          wrapped=$((wrapped + 1)); \
        fi; \
      done; \
      [ "$wrapped" -gt 0 ] || { echo "no target Qt 6 ELF tools found in $S/usr/lib/qt6" >&2; exit 1; }; \
      for req in moc rcc qmlcachegen qmltyperegistrar; do \
        [ -x "$qt_libexec/$req" ] && [ -x "/usr/lib/qt6/$req" ] || { echo "missing wrapped Qt 6 tool: $req" >&2; exit 1; }; \
      done; \
    fi; \
    printf '#!/bin/sh\nexec clang --target='\''%s'\'' --gcc-triple='\''%s'\'' --sysroot='\''%s'\'' -fuse-ld=lld %s "$@"\n' \
      "$clang_triple" "$gcc_triple" "$S" "$extra_flags" > /usr/local/bin/cross-clang; \
    printf '#!/bin/sh\nexec clang++ --target='\''%s'\'' --gcc-triple='\''%s'\'' --sysroot='\''%s'\'' -fuse-ld=lld %s "$@"\n' \
      "$clang_triple" "$gcc_triple" "$S" "$extra_flags" > /usr/local/bin/cross-clang++; \
    printf '#!/bin/sh\nexec llvm-ar "$@"\n' > /usr/local/bin/cross-ar; \
    printf '#!/bin/sh\nset -eu\n[ "$#" -eq 2 ] && [ "$1" = "-query" ] || exec /usr/bin/qmake6 "$@"\ncase "$2" in\n  QT_INSTALL_HEADERS|QT_INSTALL_HEADERS/get)   printf '\''%%s\\n'\'' '\''%s/usr/include/qt6'\'' ;;\n  QT_INSTALL_LIBS|QT_INSTALL_LIBS/get)         printf '\''%%s\\n'\'' '\''%s/usr/lib'\'' ;;\n  QT_INSTALL_PREFIX|QT_INSTALL_PREFIX/get)     printf '\''%%s\\n'\'' '\''%s/usr'\'' ;;\n  QT_INSTALL_PLUGINS|QT_INSTALL_PLUGINS/get)   printf '\''%%s\\n'\'' '\''%s/usr/lib/qt6/plugins'\'' ;;\n  QT_INSTALL_LIBEXECS|QT_INSTALL_LIBEXECS/get) printf '\''%%s\\n'\'' '\''%s'\'' ;;\n  QT_HOST_LIBEXECS|QT_HOST_LIBEXECS/get)       printf '\''%%s\\n'\'' '\''%s'\'' ;;\n  QT_VERSION)                                  exec /usr/local/bin/cross-pkg-config --modversion Qt6Core ;;\n  *) exec /usr/bin/qmake6 "$@" ;;\nesac\n' \
      "$S" "$S" "$S" "$S" "$qt_libexec" "$qt_libexec" > /usr/local/bin/cross-qmake6; \
    chmod 0755 /usr/local/bin/cross-clang /usr/local/bin/cross-clang++ \
      /usr/local/bin/cross-ar /usr/local/bin/cross-qmake6
# The same Rust as every other build (rust-toolchain.toml), not Arch's.
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN set -eu; \
    case "$ARCH_TARGET" in \
      aarch64) rust_target=aarch64-unknown-linux-gnu ;; \
      armv7h)  rust_target=armv7-unknown-linux-gnueabihf ;; \
      riscv64) rust_target=riscv64gc-unknown-linux-gnu ;; \
      *) echo "unsupported Arch cross architecture: $ARCH_TARGET" >&2; exit 1 ;; \
    esac; \
    mkdir -p /opt/rustup /opt/cargo && \
    rustup toolchain install 1.99.1 --profile minimal --target "$rust_target" && \
    rustup default 1.99.1 && \
    chmod -R a+rX,go-w /opt/rustup /opt/cargo
ENV CARGO_HOME=/tmp/cargo
RUN useradd -m builder
