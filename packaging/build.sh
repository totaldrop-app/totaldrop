#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Build one Linux package in its own container, from the working tree.
#
#   packaging/build.sh deb                 → dist/packages/
#   packaging/build.sh rpm [arch]          → dist/packages/
#   packaging/build.sh opensuse [arch]     → dist/packages/
#   packaging/build.sh arch                → dist/packages/
#   packaging/build.sh appimage [arch]     → dist/packages/
#
# Each format has its own recipe (packaging/debian, packaging/rpm,
# packaging/arch, packaging/appimage) and its own build image
# (packaging/containers), so they never affect each other.
set -eu
format=${1:?usage: packaging/build.sh deb | rpm [arch] | opensuse [arch] | arch | appimage [arch]}
arg2=${2:-}
root=$(cd "$(dirname "$0")/.." && pwd)
"$root/packaging/check-versions.sh" >/dev/null
ver=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/linux/Cargo.toml" | head -1)
# One timestamp for the source tarball and every packager: the last commit's.
SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git -C "$root" log -1 --format=%ct 2>/dev/null || date +%s)}
export SOURCE_DATE_EPOCH
# The recipes themselves keep build times out of the Qt resources
# (CXX_QT_AUTORCC_OPTIONS, #252, #266), so a build straight from a recipe is
# the same as this one; nothing here sets it.
src=totaldrop-linux-v$ver
out=$root/dist/packages; mkdir -p "$out"

target_arch=""
rpm_arch=""
rpm_cross=0
host_arch=$(uname -m)
if [ "$format" = appimage ] && [ -n "$arg2" ]; then
  case "$arg2" in
    x86_64|aarch64|armhf|ppc64le|riscv64|s390x) target_arch=$arg2 ;;
    *) echo "unsupported AppImage/portable architecture: $arg2" >&2; exit 2 ;;
  esac
elif [ "$format" = rpm ] && [ -n "$arg2" ]; then
  case "$arg2" in
    x86_64|aarch64)
      if [ "$arg2" != "$host_arch" ]; then
        echo "native $format RPM architecture '$arg2' requires a matching $arg2 host (current host: $host_arch)" >&2
        exit 2
      fi
      rpm_arch=$arg2 ;;
    ppc64le|s390x)
      rpm_arch=$arg2
      if [ "$rpm_arch" != "$host_arch" ]; then
        rpm_cross=1
      fi ;;
    *) echo "unsupported Fedora RPM architecture: $arg2" >&2; exit 2 ;;
  esac
elif [ "$format" = opensuse ] && [ -n "$arg2" ]; then
  case "$arg2" in
    x86_64|aarch64)
      if [ "$arg2" != "$host_arch" ]; then
        echo "native $format RPM architecture '$arg2' requires a matching $arg2 host (current host: $host_arch)" >&2
        exit 2
      fi
      rpm_arch=$arg2 ;;
    armv7hl|ppc64le|riscv64|s390x)
      rpm_arch=$arg2
      if [ "$rpm_arch" != "$host_arch" ]; then
        rpm_cross=1
      fi ;;
    *) echo "unsupported openSUSE RPM architecture: $arg2" >&2; exit 2 ;;
  esac
fi

work_suffix=${target_arch:-$rpm_arch}
work=$root/dist/work-$format${work_suffix:+-$work_suffix}; rm -rf "$work"; mkdir -p "$work"
image=totaldrop-build-$format
case $format in
  deb) df=debian ;;
  rpm) df=fedora ;;
  opensuse) df=opensuse ;;
  arch) df=arch ;;
  appimage) df=appimage ;;
  *) echo "deb, rpm, opensuse, arch or appimage" >&2; exit 2 ;;
esac

if [ "$format" = appimage ] && [ -n "$target_arch" ] && [ "$target_arch" != "$host_arch" ]; then
  docker build -q --build-arg "TARGET_ARCH=$target_arch" -t "$image" \
    -f "$root/packaging/containers/$df.Dockerfile" "$root/packaging/containers" >/dev/null
elif [ "$rpm_cross" -eq 1 ]; then
  docker build -q --build-arg "RPM_ARCH=$rpm_arch" -t "$image" \
    -f "$root/packaging/containers/$df-cross.Dockerfile" "$root/packaging/containers" >/dev/null
else
  docker build -q -t "$image" -f "$root/packaging/containers/$df.Dockerfile" "$root/packaging/containers" >/dev/null
fi
tar -C "$root" --exclude=./target --exclude=./dist --exclude=./.git --exclude=./app/build \
    --exclude=./app/.dart_tool --exclude=./fuzz/target \
    --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
    --mode=u+rwX,go=rX --transform "s,^\.,$src," -cf "$work/$src.tar" .
gzip -n "$work/$src.tar"

case $format in
deb)
  docker run --rm -u "$(id -u):$(id -g)" -e HOME=/tmp -e SOURCE_DATE_EPOCH -v "$work:/w" "$image" sh -ec "
    cd /w && tar xzf $src.tar.gz && cd $src && cp -r packaging/debian debian
    export RUSTUP_TOOLCHAIN=1.99.1
    dpkg-buildpackage -b -us -uc
    lintian --no-tag-display-limit ../*.deb || true"
  cp "$work"/*.deb "$out/" ;;
rpm|opensuse)
  spec=totaldrop.spec
  [ "$format" = opensuse ] && spec=totaldrop-opensuse.spec
  docker run --rm -u "$(id -u):$(id -g)" \
    -e HOME=/tmp -e CARGO_HOME=/tmp/cargo -e SOURCE_DATE_EPOCH \
    -e "TD_SRC=$src" -e "TD_SPEC=$spec" \
    -e "TD_CROSS=$rpm_cross" -e "TD_RPM_ARCH=$rpm_arch" \
    -v "$work:/w" "$image" sh -ec '
      mkdir -p /tmp/rpm/SOURCES && cp "/w/$TD_SRC.tar.gz" /tmp/rpm/SOURCES/
      tar xzf "/w/$TD_SRC.tar.gz" -C /tmp "$TD_SRC/packaging/rpm/$TD_SPEC"
      export RUSTUP_TOOLCHAIN=1.99.1
      set -- --define "_topdir /tmp/rpm" \
        --define "use_source_date_epoch_as_buildtime 1" \
        --define "_buildhost reproducible" \
        --define "clamp_mtime_to_source_date_epoch 1"
      if [ "$TD_CROSS" = "1" ]; then
        set -- --target="$TD_RPM_ARCH" --define "totaldrop_cross 1" \
          --define "__strip /usr/bin/llvm-strip" \
          --define "__objdump /usr/bin/llvm-objdump" "$@"
      fi
      rpmbuild "$@" -bb "/tmp/$TD_SRC/packaging/rpm/$TD_SPEC"
      cp /tmp/rpm/RPMS/*/*.rpm /w/
    '
  cp "$work"/*.rpm "$out/" ;;
arch)
  cp "$root/packaging/arch/PKGBUILD" "$work/"
  mv "$work/$src.tar.gz" "$work/totaldrop-$ver.tar.gz"
  docker run --rm -e SOURCE_DATE_EPOCH -v "$work:/w" "$image" sh -ec "
    chown -R builder /w && cd /w
    sudo -u builder env TOTALDROP_RUST=1.99.1 RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo \
      PATH=/opt/cargo/bin:\$PATH SOURCE_DATE_EPOCH=\$SOURCE_DATE_EPOCH \
      makepkg -sf --noconfirm
    chown -R $(id -u):$(id -g) /w"
  cp "$work"/*.pkg.tar.zst "$out/" ;;
appimage)
  docker run --rm -u "$(id -u):$(id -g)" \
    -e HOME=/tmp -e SOURCE_DATE_EPOCH \
    -e "TD_SRC=$src" -e "TD_TARGET_ARCH=$target_arch" \
    -v "$work:/w" "$image" sh -ec '
      cd /w && tar xzf "$TD_SRC.tar.gz"
      export RUSTUP_TOOLCHAIN=1.99.1
      "/w/$TD_SRC/packaging/appimage/build.sh" /w/out "$TD_TARGET_ARCH"
    '
  for f in "$work"/out/*.AppImage "$work"/out/totaldrop-desktop-*.tar.gz; do
    [ -e "$f" ] && cp "$f" "$out/"
  done ;;
esac
ls -la "$out"
