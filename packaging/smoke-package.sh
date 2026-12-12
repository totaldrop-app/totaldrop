#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Run an offline (--network none) end-to-end smoke test against a built Linux
# package or standalone CLI archive using the build container that produced it
# and qemu-user when the target architecture differs from the host (#726).
#
# Usage:
#   packaging/smoke-package.sh <format> <arch-or-target> <package-file>
#
# Supported formats:
#   cli       <rust-target>   dist/packages/totaldrop-cli-<ver>-<target>.tar.gz
#   deb       <deb-arch>      dist/packages/totaldrop_<ver>_<arch>.deb
#   rpm       <rpm-arch>      dist/packages/totaldrop-<ver>.<arch>.rpm
#   opensuse  <rpm-arch>      dist/packages/totaldrop-<ver>.opensuse.<arch>.rpm
#   appimage  <target-arch>   dist/packages/totaldrop-desktop-<ver>-<arch>.tar.gz
#   arch      <arch>          dist/packages/totaldrop-<ver>-<arch>.pkg.tar.zst
#   alpine    <alpine-arch>   dist/packages/totaldrop-<ver>-r<rel>-<arch>.apk
set -eu

format=${1:?usage: packaging/smoke-package.sh <format> <arch-or-target> <package-file>}
target=${2:?usage: packaging/smoke-package.sh <format> <arch-or-target> <package-file>}
pkg=${3:?usage: packaging/smoke-package.sh <format> <arch-or-target> <package-file>}

[ -f "$pkg" ] || { echo "smoke-package: package file not found: $pkg" >&2; exit 2; }
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd -P)
pkg_dir=$(CDPATH= cd -- "$(dirname -- "$pkg")" && pwd -P)
pkg_base=$(basename -- "$pkg")
pkg_abs="$pkg_dir/$pkg_base"

rust_ver=$(sed -n 's/^channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$root/rust-toolchain.toml" | head -1)
[ -n "$rust_ver" ] || { echo "smoke-package: missing channel in rust-toolchain.toml" >&2; exit 1; }

cli_ver=$(awk '
  /^\[/ { in_ws = ($0 == "[workspace.package]") }
  in_ws && /^version[[:space:]]*=/ { sub(/^version[[:space:]]*=[[:space:]]*"/, ""); sub(/".*/, ""); print; exit }
' "$root/Cargo.toml")
[ -n "$cli_ver" ] || { echo "smoke-package: missing workspace version in Cargo.toml" >&2; exit 1; }

desktop_ver=$(sed -n 's/^version[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$root/linux/Cargo.toml" | head -1)
[ -n "$desktop_ver" ] || { echo "smoke-package: missing version in linux/Cargo.toml" >&2; exit 1; }

host_m=$(uname -m)
qarch=""
sysroot=""
ld_path=""
multiarch=""
image=""

case "$format" in
  cli)
    image="totaldrop-build-cli-$target"
    case "$target" in
      x86_64-unknown-linux-musl)       [ "$host_m" = x86_64 ]  || qarch=x86_64 ;;
      aarch64-unknown-linux-musl)      [ "$host_m" = aarch64 ] || qarch=aarch64 ;;
      i686-unknown-linux-musl)         qarch=i386 ;;
      armv7-unknown-linux-musleabihf)  qarch=arm ;;
      riscv64gc-unknown-linux-musl)    qarch=riscv64 ;;
      powerpc64le-unknown-linux-musl)  qarch=ppc64le ;;
      loongarch64-unknown-linux-musl)  qarch=loongarch64 ;;
      s390x-unknown-linux-gnu)         qarch=s390x; sysroot=/usr/s390x-linux-gnu ;;
      *) echo "smoke-package: unsupported CLI target: $target" >&2; exit 2 ;;
    esac ;;
  deb)
    image="totaldrop-build-deb"
    case "$target" in
      amd64)   multiarch=x86_64-linux-gnu;      [ "$host_m" = x86_64 ]  || { qarch=x86_64;  image="totaldrop-build-deb-$target"; } ;;
      arm64)   multiarch=aarch64-linux-gnu;     [ "$host_m" = aarch64 ] || { qarch=aarch64; image="totaldrop-build-deb-$target"; } ;;
      armhf)   multiarch=arm-linux-gnueabihf;   qarch=arm;     image="totaldrop-build-deb-$target" ;;
      ppc64el) multiarch=powerpc64le-linux-gnu; qarch=ppc64le; image="totaldrop-build-deb-$target" ;;
      riscv64) multiarch=riscv64-linux-gnu;     [ "$host_m" = riscv64 ] || { qarch=riscv64; image="totaldrop-build-deb-$target"; } ;;
      s390x)   multiarch=s390x-linux-gnu;       [ "$host_m" = s390x ]   || { qarch=s390x;   image="totaldrop-build-deb-$target"; } ;;
      *) echo "smoke-package: unsupported Debian architecture: $target" >&2; exit 2 ;;
    esac
    ld_path="/usr/lib/$multiarch" ;;
  rpm)
    image="totaldrop-build-rpm"
    case "$target" in
      x86_64)  [ "$host_m" = x86_64 ]  || qarch=x86_64 ;;
      aarch64) [ "$host_m" = aarch64 ] || qarch=aarch64 ;;
      ppc64le) [ "$host_m" = ppc64le ] || { image="totaldrop-build-rpm-$target"; qarch=ppc64le; sysroot=/sysroot/ppc64le; ld_path=/usr/lib64:/lib64; } ;;
      s390x)   [ "$host_m" = s390x ]   || { image="totaldrop-build-rpm-$target"; qarch=s390x;   sysroot=/sysroot/s390x;   ld_path=/usr/lib64:/lib64; } ;;
      *) echo "smoke-package: unsupported Fedora RPM architecture: $target" >&2; exit 2 ;;
    esac ;;
  opensuse)
    image="totaldrop-build-opensuse"
    case "$target" in
      x86_64)  [ "$host_m" = x86_64 ]  || qarch=x86_64 ;;
      aarch64) [ "$host_m" = aarch64 ] || qarch=aarch64 ;;
      armv7hl) [ "$host_m" = armv7hl ] || { image="totaldrop-build-opensuse-$target"; qarch=arm;     sysroot=/sysroot/armv7hl; ld_path=/usr/lib:/lib; } ;;
      ppc64le) [ "$host_m" = ppc64le ] || { image="totaldrop-build-opensuse-$target"; qarch=ppc64le; sysroot=/sysroot/ppc64le; ld_path=/usr/lib64:/lib64; } ;;
      riscv64) [ "$host_m" = riscv64 ] || { image="totaldrop-build-opensuse-$target"; qarch=riscv64; sysroot=/sysroot/riscv64; ld_path=/usr/lib64:/lib64; } ;;
      s390x)   [ "$host_m" = s390x ]   || { image="totaldrop-build-opensuse-$target"; qarch=s390x;   sysroot=/sysroot/s390x;   ld_path=/usr/lib64:/lib64; } ;;
      *) echo "smoke-package: unsupported openSUSE RPM architecture: $target" >&2; exit 2 ;;
    esac ;;
  appimage)
    image="totaldrop-build-appimage"
    case "$target" in
      x86_64)  multiarch=x86_64-linux-gnu;      [ "$host_m" = x86_64 ]  || { qarch=x86_64;  image="totaldrop-build-appimage-$target"; } ;;
      aarch64) multiarch=aarch64-linux-gnu;     [ "$host_m" = aarch64 ] || { qarch=aarch64; image="totaldrop-build-appimage-$target"; } ;;
      armhf)   multiarch=arm-linux-gnueabihf;   [ "$host_m" = armhf ]   || { qarch=arm;     image="totaldrop-build-appimage-$target"; } ;;
      ppc64le) multiarch=powerpc64le-linux-gnu; [ "$host_m" = ppc64le ] || { qarch=ppc64le; image="totaldrop-build-appimage-$target"; } ;;
      riscv64) multiarch=riscv64-linux-gnu;     [ "$host_m" = riscv64 ] || { qarch=riscv64; image="totaldrop-build-appimage-$target"; } ;;
      s390x)   multiarch=s390x-linux-gnu;       [ "$host_m" = s390x ]   || { qarch=s390x;   image="totaldrop-build-appimage-$target"; } ;;
      *) echo "smoke-package: unsupported AppImage/portable architecture: $target" >&2; exit 2 ;;
    esac ;;
  arch)
    case "$target" in
      x86_64)  image="totaldrop-build-arch"; [ "$host_m" = x86_64 ] || qarch=x86_64 ;;
      aarch64) image="totaldrop-build-arch-aarch64"; qarch=aarch64; sysroot=/sysroot/aarch64; ld_path=/usr/lib ;;
      armv7h)  image="totaldrop-build-arch-armv7h";  qarch=arm;     sysroot=/sysroot/armv7h;  ld_path=/usr/lib ;;
      riscv64) image="totaldrop-build-arch-riscv64"; qarch=riscv64; sysroot=/sysroot/riscv64; ld_path=/usr/lib ;;
      *) echo "smoke-package: unsupported Arch architecture: $target" >&2; exit 2 ;;
    esac ;;
  alpine)
    image="totaldrop-build-alpine-$target"
    case "$target" in
      x86_64)      [ "$host_m" = x86_64 ]  || qarch=x86_64 ;;
      aarch64)     [ "$host_m" = aarch64 ] || qarch=aarch64 ;;
      armv7)       qarch=arm;         sysroot=/sysroot/armv7;       ld_path=/lib:/usr/lib ;;
      ppc64le)     qarch=ppc64le;     sysroot=/sysroot/ppc64le;     ld_path=/lib:/usr/lib ;;
      riscv64)     qarch=riscv64;     sysroot=/sysroot/riscv64;     ld_path=/lib:/usr/lib ;;
      loongarch64) qarch=loongarch64; sysroot=/sysroot/loongarch64; ld_path=/lib:/usr/lib ;;
      *) echo "smoke-package: unsupported Alpine architecture: $target" >&2; exit 2 ;;
    esac ;;
  *)
    echo "smoke-package: unsupported format: $format" >&2
    exit 2 ;;
esac

if ! docker image inspect "$image" >/dev/null 2>&1; then
  echo "smoke-package: build image '$image' not found; run packaging/build.sh first" >&2
  exit 2
fi

tmp=$(mktemp -d)
cleanup() {
  trap - EXIT INT TERM
  rm -rf -- "$tmp"
}
trap cleanup EXIT
trap 'cleanup; exit 130' INT
trap 'cleanup; exit 143' TERM

# Build a native host totaldrop-rendezvous binary inside the build image
# before entering the --network none sandbox so the smoke test itself has
# zero external network access.
echo "=== Building native totaldrop-rendezvous in $image ==="
rv_rustflags=""
if [ "$format" = opensuse ] && [ "$host_m" = aarch64 ]; then
  # openSUSE aarch64 GCC lacks lld's --fix-cortex-a53-835769 flag (see totaldrop-opensuse.spec).
  rv_rustflags="-C link-arg=-fuse-ld=bfd"
fi
docker run --rm --pull=never -u "$(id -u):$(id -g)" \
  -e HOME=/tmp \
  -e CARGO_HOME=/w/cargo \
  -e "RUSTUP_TOOLCHAIN=$rust_ver" \
  -e "RUSTFLAGS=$rv_rustflags" \
  -v "$root:/src:ro" \
  -v "$tmp:/w" \
  "$image" sh -ec '
    cd /src
    cargo build --locked -p totaldrop-rendezvous --target-dir /w/rv-target
    cp /w/rv-target/debug/totaldrop-rendezvous /w/totaldrop-rendezvous
    chmod +x /w/totaldrop-rendezvous
  '

echo "=== Running offline loopback smoke test ($format / $target${qarch:+ via qemu-$qarch}) ==="
docker run --rm --pull=never --network none -u "$(id -u):$(id -g)" \
  -e HOME=/tmp \
  -e "TD_FORMAT=$format" \
  -e "TD_PKG=/pkg/package" \
  -e "TD_QARCH=$qarch" \
  -e "TD_SYSROOT=$sysroot" \
  -e "TD_LD_PATH=$ld_path" \
  -e "TD_MULTIARCH=$multiarch" \
  -e "TD_CLI_VER=$cli_ver" \
  -e "TD_DESKTOP_VER=$desktop_ver" \
  -v "$root/packaging/smoke-loopback.sh:/smoke-loopback.sh:ro" \
  -v "$pkg_abs:/pkg/package:ro" \
  -v "$tmp/totaldrop-rendezvous:/rv/totaldrop-rendezvous:ro" \
  "$image" sh -eu -c '
    mkdir -p /tmp/ext
    cli=""
    desktop=""
    loader=""
    ld_path="$TD_LD_PATH"

    case "$TD_FORMAT" in
      cli)
        tar -xzf "$TD_PKG" -C /tmp/ext
        set -- /tmp/ext/totaldrop-cli-*/totaldrop
        [ "$#" -eq 1 ] && [ -f "$1" ] && [ -x "$1" ] || { echo "expected one CLI binary in archive" >&2; exit 1; }
        cli=$1 ;;
      deb)
        dpkg-deb -x "$TD_PKG" /tmp/ext
        cli=/tmp/ext/usr/bin/totaldrop
        desktop=/tmp/ext/usr/bin/totaldrop-desktop ;;
      rpm|opensuse)
        # Stage the cpio archive so rpm2cpio failures are never masked by a pipeline.
        rpm2cpio "$TD_PKG" > /tmp/pkg.cpio
        (cd /tmp/ext && cpio -idm --no-absolute-filenames --quiet < /tmp/pkg.cpio)
        rm -f /tmp/pkg.cpio
        cli=/tmp/ext/usr/bin/totaldrop
        desktop=/tmp/ext/usr/bin/totaldrop-desktop
        if [ -n "$TD_SYSROOT" ]; then
          for conf in "$TD_SYSROOT"/etc/ld.so.conf.d/*.conf; do
            [ -f "$conf" ] || continue
            while IFS= read -r d || [ -n "$d" ]; do
              d=${d%%#*}
              d=${d#"${d%%[![:space:]]*}"}
              d=${d%"${d##*[![:space:]]}"}
              case "$d" in
                /*)
                  case "$d" in
                    *,*|*:*|*[[:space:]]*)
                      echo "unsafe ld.so.conf entry in $conf: $d" >&2
                      exit 1 ;;
                  esac
                  case ":$ld_path:" in
                    *":$d:"*) ;;
                    *) ld_path="${ld_path:+$ld_path:}$d" ;;
                  esac ;;
              esac
            done < "$conf"
          done
        fi ;;
      appimage)
        tar -xzf "$TD_PKG" -C /tmp/ext
        set -- /tmp/ext/totaldrop-desktop-*
        [ "$#" -eq 1 ] && [ -d "$1" ] || { echo "expected one portable directory in archive" >&2; exit 1; }
        bundle=$1
        cli="$bundle/usr/bin/totaldrop"
        desktop="$bundle/usr/bin/totaldrop-desktop"
        for cand in "$bundle"/usr/lib-compat/ld-linux*.so.* "$bundle"/usr/lib-compat/ld64.so.* "$bundle"/usr/lib-compat/ld.so.*; do
          if [ -f "$cand" ] && [ -x "$cand" ]; then
            loader=$cand
            break
          fi
        done
        [ -n "$loader" ] || { echo "missing dynamic loader in portable bundle" >&2; exit 1; }
        ld_path="$bundle/usr/lib:$bundle/usr/lib-compat:/usr/lib/$TD_MULTIARCH" ;;
      arch|alpine)
        bsdtar -xf "$TD_PKG" -C /tmp/ext
        cli=/tmp/ext/usr/bin/totaldrop
        desktop=/tmp/ext/usr/bin/totaldrop-desktop ;;
      *)
        echo "unsupported format: $TD_FORMAT" >&2; exit 2 ;;
    esac

    qemu=""
    if [ -n "$TD_QARCH" ]; then
      if command -v -- "qemu-$TD_QARCH" >/dev/null 2>&1; then
        qemu="qemu-$TD_QARCH"
      elif command -v -- "qemu-$TD_QARCH-static" >/dev/null 2>&1; then
        qemu="qemu-$TD_QARCH-static"
      else
        echo "missing qemu user emulator for $TD_QARCH" >&2
        exit 1
      fi
    fi

    set -- --cli "$cli" --expected-cli-ver "$TD_CLI_VER" --rendezvous /rv/totaldrop-rendezvous --timeout 120
    [ -z "$desktop" ] || set -- "$@" --desktop "$desktop" --expected-desktop-ver "$TD_DESKTOP_VER"
    [ -z "$qemu" ] || set -- "$@" --qemu "$qemu"
    [ -z "$TD_SYSROOT" ] || set -- "$@" --sysroot "$TD_SYSROOT"
    [ -z "$loader" ] || set -- "$@" --loader "$loader"
    [ -z "$ld_path" ] || set -- "$@" --ld-library-path "$ld_path"

    exec sh /smoke-loopback.sh "$@"
  '
