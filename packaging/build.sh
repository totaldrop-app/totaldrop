#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Build one Linux package in its own container, from the working tree.
#
#   packaging/build.sh deb [arch]        -> dist/packages/
#   packaging/build.sh rpm               -> dist/packages/
#   packaging/build.sh arch              -> dist/packages/
#   packaging/build.sh appimage [arch]   -> dist/packages/
#   packaging/build.sh cli <rust-target> -> dist/packages/
#
# Each format has its own recipe (packaging/debian, packaging/rpm,
# packaging/arch, packaging/appimage, packaging/cli) and its own build image
# (packaging/containers), so they never affect each other.
set -eu
format=${1:?usage: packaging/build.sh deb [arch] | rpm | arch | appimage [arch] | cli <rust-target>}
arg2=${2:-}
root=$(cd "$(dirname "$0")/.." && pwd)

if [ "$format" = cli ]; then
  [ -n "$arg2" ] || { echo "usage: packaging/build.sh cli <rust-target>" >&2; exit 2; }
  exec "$root/packaging/cli/build-linux-cli.sh" "$arg2"
fi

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
host_arch=$(uname -m)
if [ "$format" = appimage ] && [ -n "$arg2" ]; then
  case "$arg2" in
    x86_64|aarch64|armhf|ppc64le|riscv64|s390x) target_arch=$arg2 ;;
    *) echo "unsupported AppImage/portable architecture: $arg2" >&2; exit 2 ;;
  esac
fi

deb_arch=""
deb_cross=0
if [ "$format" = deb ] && [ -n "$arg2" ]; then
  case "$arg2" in
    amd64|arm64|armhf|ppc64el|riscv64|s390x) deb_arch=$arg2 ;;
    *) echo "unsupported Debian architecture: $arg2" >&2; exit 2 ;;
  esac
  host_deb_arch=$(case "$host_arch" in x86_64) echo amd64 ;; aarch64) echo arm64 ;; *) echo "$host_arch" ;; esac)
  if [ "$deb_arch" != "$host_deb_arch" ]; then
    deb_cross=1
  fi
fi

work=$root/dist/work-$format${target_arch:+-$target_arch}${deb_arch:+-$deb_arch}; rm -rf "$work"; mkdir -p "$work"
image=totaldrop-build-$format
case $format in
  deb) df=debian ;;
  rpm) df=fedora ;;
  arch) df=arch ;;
  appimage) df=appimage ;;
  *) echo "deb, rpm, arch, appimage or cli" >&2; exit 2 ;;
esac

if [ "$format" = appimage ] && [ -n "$target_arch" ] && [ "$target_arch" != "$host_arch" ]; then
  docker build -q --build-arg "TARGET_ARCH=$target_arch" -t "$image" \
    -f "$root/packaging/containers/$df.Dockerfile" "$root/packaging/containers" >/dev/null
elif [ "$format" = deb ] && [ "$deb_cross" -eq 1 ]; then
  docker build -q --build-arg "DEB_ARCH=$deb_arch" -t "$image" \
    -f "$root/packaging/containers/debian-cross.Dockerfile" "$root/packaging/containers" >/dev/null
else
  docker build -q -t "$image" -f "$root/packaging/containers/$df.Dockerfile" "$root/packaging/containers" >/dev/null
fi
tar -C "$root" --exclude=./target --exclude=./dist --exclude=./.git --exclude=./app/build \
    --exclude=./app/.dart_tool --exclude=./app/android --exclude=./app/ios --exclude=./site \
    --exclude=./fuzz/target --exclude=./.flatpak-builder --exclude=./flatpak-build \
    --exclude=./flatpak-repo \
    --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
    --mode=u+rwX,go=rX --transform "s,^\.,$src," -cf "$work/$src.tar" .
gzip -n "$work/$src.tar"

case $format in
deb)
  docker run --rm -u "$(id -u):$(id -g)" \
    -e HOME=/tmp -e CARGO_HOME=/tmp/cargo -e SOURCE_DATE_EPOCH \
    -e "TD_SRC=$src" -e "TD_DEB_CROSS=$deb_cross" -e "TD_DEB_ARCH=$deb_arch" \
    -v "$work:/w" "$image" sh -ec '
    cd /w && tar xzf "$TD_SRC.tar.gz" && cd "$TD_SRC" && cp -r packaging/debian debian
    export RUSTUP_TOOLCHAIN=1.99.1
    if [ "$TD_DEB_CROSS" -eq 1 ]; then
      dpkg-buildpackage -b -us -uc "-a$TD_DEB_ARCH"
    else
      dpkg-buildpackage -b -us -uc
    fi
    lintian --no-tag-display-limit --fail-on error ../*.deb'
  cp "$work"/*.deb "$out/" ;;
rpm)
  docker run --rm -u "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/tmp/cargo -e SOURCE_DATE_EPOCH -e "SRC=$src" -v "$work:/w" "$image" sh -ec '
    mkdir -p /tmp/rpm/SOURCES && cp "/w/$SRC.tar.gz" /tmp/rpm/SOURCES/
    tar xzf "/w/$SRC.tar.gz" -C /tmp "$SRC/packaging/rpm/totaldrop.spec"
    export RUSTUP_TOOLCHAIN=1.99.1
    rpmbuild --define "_topdir /tmp/rpm" --define "use_source_date_epoch_as_buildtime 1" \
      --define "_buildhost reproducible" \
      --define "clamp_mtime_to_source_date_epoch 1" -bb "/tmp/$SRC/packaging/rpm/totaldrop.spec"
    cp /tmp/rpm/RPMS/*/*.rpm /w/'
  cp "$work"/*.rpm "$out/" ;;
arch)
  cp "$root/packaging/arch/PKGBUILD" "$work/"
  mv "$work/$src.tar.gz" "$work/totaldrop-$ver.tar.gz"
  docker run --rm -e SOURCE_DATE_EPOCH -e "HOST_UID=$(id -u)" -e "HOST_GID=$(id -g)" -v "$work:/w" "$image" sh -ec '
    trap '\''chown -R "$HOST_UID:$HOST_GID" /w'\'' EXIT
    chown -R builder /w && cd /w
    sudo -u builder env TOTALDROP_RUST=1.99.1 RUSTUP_HOME=/opt/rustup CARGO_HOME=/tmp/cargo \
      PATH=/opt/cargo/bin:$PATH SOURCE_DATE_EPOCH="$SOURCE_DATE_EPOCH" \
      makepkg -sf --noconfirm'
  cp "$work"/*.pkg.tar.zst "$out/" ;;
appimage)
  docker run --rm -u "$(id -u):$(id -g)" \
    -e HOME=/tmp -e CARGO_HOME=/tmp/cargo -e SOURCE_DATE_EPOCH \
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
