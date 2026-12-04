#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Build one Linux package in its own container, from the working tree.
#
#   packaging/build.sh deb                 → dist/packages/
#   packaging/build.sh rpm [arch]          → dist/packages/
#   packaging/build.sh opensuse [arch]     → dist/packages/
#   packaging/build.sh arch                → dist/packages/
#
# Each format has its own recipe (packaging/debian, packaging/rpm,
# packaging/arch) and its own build image (packaging/containers), so they
# never affect each other.
set -eu
format=${1:?usage: packaging/build.sh deb | rpm [arch] | opensuse [arch] | arch}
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

rpm_arch=""
rpm_cross=0
host_arch=$(uname -m)
if [ "$format" = rpm ] && [ -n "$arg2" ]; then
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

work=$root/dist/work-$format${rpm_arch:+-$rpm_arch}; rm -rf "$work"; mkdir -p "$work"
image=totaldrop-build-$format
case $format in
  deb) df=debian ;;
  rpm) df=fedora ;;
  opensuse) df=opensuse ;;
  arch) df=arch ;;
  *) echo "deb, rpm, opensuse or arch" >&2; exit 2 ;;
esac

if [ "$rpm_cross" -eq 1 ]; then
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
    -e HOME=/tmp -e SOURCE_DATE_EPOCH \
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
esac
ls -la "$out"
