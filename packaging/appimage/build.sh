#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Reproducible recipe for TotalDrop Universal .AppImage (x86_64, aarch64,
# armhf) and Portable Desktop .tar.gz bundles (x86_64, aarch64, armhf,
# ppc64le, riscv64, s390x) bundling Debian 13's Qt 6.8.2 runtime (#761, #726).
#
#   packaging/appimage/build.sh OUT_DIR [TARGET_ARCH]
#
# Runs inside packaging/containers/appimage.Dockerfile.
set -eu

out_dir=${1:?usage: packaging/appimage/build.sh OUT_DIR [TARGET_ARCH]}
host_arch=$(uname -m)
target_arch=${2:-$host_arch}

# No build times in the embedded Qt resources, for the build and the tests
# alike (#252, #266; why: packaging/check-versions.sh).
export CXX_QT_AUTORCC_OPTIONS=--format-version:1:--no-zstd
export CFLAGS="${CFLAGS:--O2 -pipe -fstack-protector-strong -Wformat -Werror=format-security}"
export CXXFLAGS="${CXXFLAGS:--O2 -pipe -fstack-protector-strong -Wformat -Werror=format-security -D_GLIBCXX_ASSERTIONS=1}"
export LDFLAGS="${LDFLAGS:--Wl,-z,relro -Wl,-z,now}"
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C link-arg=-Wl,-z,relro,-z,now"

root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
ver=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/linux/Cargo.toml" | head -1)
[ -n "$ver" ] || { echo "no version in linux/Cargo.toml" >&2; exit 1; }
SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git -C "$root" log -1 --format=%ct 2>/dev/null || date +%s)}
export SOURCE_DATE_EPOCH

case "$target_arch" in
  x86_64)
    gnu_type=x86_64-linux-gnu
    multiarch=x86_64-linux-gnu
    rust_target=x86_64-unknown-linux-gnu ;;
  aarch64)
    gnu_type=aarch64-linux-gnu
    multiarch=aarch64-linux-gnu
    rust_target=aarch64-unknown-linux-gnu ;;
  armhf)
    gnu_type=arm-linux-gnueabihf
    multiarch=arm-linux-gnueabihf
    rust_target=armv7-unknown-linux-gnueabihf ;;
  ppc64le)
    gnu_type=powerpc64le-linux-gnu
    multiarch=powerpc64le-linux-gnu
    rust_target=powerpc64le-unknown-linux-gnu ;;
  riscv64)
    gnu_type=riscv64-linux-gnu
    multiarch=riscv64-linux-gnu
    rust_target=riscv64gc-unknown-linux-gnu ;;
  s390x)
    gnu_type=s390x-linux-gnu
    multiarch=s390x-linux-gnu
    rust_target=s390x-unknown-linux-gnu ;;
  *)
    echo "unsupported AppImage/portable architecture: $target_arch" >&2
    exit 2 ;;
esac

cd "$root"
if [ "$target_arch" = "$host_arch" ]; then
  export QMAKE=/usr/lib/qt6/bin/qmake
  cargo build --release --locked -p totaldrop-linux -p totaldrop-cli
  cargo test --release --locked -p totaldrop-linux -p totaldrop-proto
  bin_dir=target/release
else
  unset PKG_CONFIG_PATH
  qmake_bin=""
  for cand in "/usr/bin/$gnu_type-qmake6" "/usr/bin/$multiarch-qmake6"; do
    if [ -x "$cand" ]; then
      qmake_bin=$cand
      break
    fi
  done
  [ -n "$qmake_bin" ] || { echo "missing cross qmake6 for $gnu_type" >&2; exit 1; }
  export QMAKE="$qmake_bin"
  export PKG_CONFIG="$gnu_type-pkg-config"
  export PKG_CONFIG_ALLOW_CROSS=1
  case "$target_arch" in
    x86_64)
      export CC_x86_64_unknown_linux_gnu="$gnu_type-gcc"
      export CXX_x86_64_unknown_linux_gnu="$gnu_type-g++"
      export AR_x86_64_unknown_linux_gnu="$gnu_type-ar"
      export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="$gnu_type-g++" ;;
    aarch64)
      export CC_aarch64_unknown_linux_gnu="$gnu_type-gcc"
      export CXX_aarch64_unknown_linux_gnu="$gnu_type-g++"
      export AR_aarch64_unknown_linux_gnu="$gnu_type-ar"
      export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$gnu_type-g++" ;;
    armhf)
      export CC_armv7_unknown_linux_gnueabihf="$gnu_type-gcc"
      export CXX_armv7_unknown_linux_gnueabihf="$gnu_type-g++"
      export AR_armv7_unknown_linux_gnueabihf="$gnu_type-ar"
      export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_LINKER="$gnu_type-g++" ;;
    ppc64le)
      export CC_powerpc64le_unknown_linux_gnu="$gnu_type-gcc"
      export CXX_powerpc64le_unknown_linux_gnu="$gnu_type-g++"
      export AR_powerpc64le_unknown_linux_gnu="$gnu_type-ar"
      export CARGO_TARGET_POWERPC64LE_UNKNOWN_LINUX_GNU_LINKER="$gnu_type-g++" ;;
    riscv64)
      export CC_riscv64gc_unknown_linux_gnu="$gnu_type-gcc"
      export CXX_riscv64gc_unknown_linux_gnu="$gnu_type-g++"
      export AR_riscv64gc_unknown_linux_gnu="$gnu_type-ar"
      export CARGO_TARGET_RISCV64GC_UNKNOWN_LINUX_GNU_LINKER="$gnu_type-g++" ;;
    s390x)
      export CC_s390x_unknown_linux_gnu="$gnu_type-gcc"
      export CXX_s390x_unknown_linux_gnu="$gnu_type-g++"
      export AR_s390x_unknown_linux_gnu="$gnu_type-ar"
      export CARGO_TARGET_S390X_UNKNOWN_LINUX_GNU_LINKER="$gnu_type-g++" ;;
  esac
  cargo build --release --locked --target "$rust_target" -p totaldrop-linux -p totaldrop-cli
  bin_dir="target/$rust_target/release"
fi

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
bundle_name="totaldrop-desktop-$ver-$target_arch"
appdir="$stage/$bundle_name"
mkdir -p "$appdir"

packaging/linux/install.sh "$appdir" /usr "$bin_dir"
desktop-file-validate "$appdir/usr/share/applications/app.totaldrop.TotalDrop.desktop"
appstreamcli validate --no-net "$appdir/usr/share/metainfo/app.totaldrop.TotalDrop.metainfo.xml"

python3 -I "$root/packaging/appimage/bundle_runtime.py" \
  --appdir "$appdir" \
  --multiarch-dir "/usr/lib/$multiarch"

# Top-level AppImage & Portable bundle metadata and entrypoints.
install -Dm755 "$root/packaging/appimage/AppRun" "$appdir/AppRun"
ln -s AppRun "$appdir/totaldrop-desktop"
ln -s AppRun "$appdir/totaldrop"
install -Dm755 "$root/packaging/appimage/install-user.sh" "$appdir/install-user.sh"
install -Dm755 "$root/packaging/appimage/uninstall-user.sh" "$appdir/uninstall-user.sh"
install -Dm644 "$appdir/usr/share/applications/app.totaldrop.TotalDrop.desktop" \
  "$appdir/app.totaldrop.TotalDrop.desktop"
install -Dm644 "$appdir/usr/share/icons/hicolor/scalable/apps/app.totaldrop.TotalDrop.svg" \
  "$appdir/app.totaldrop.TotalDrop.svg"
ln -s app.totaldrop.TotalDrop.svg "$appdir/.DirIcon"

# License texts and project docs.
install -Dm644 "$root/LICENSES/GPL-3.0-or-later.txt" "$appdir/LICENSES/GPL-3.0-or-later.txt"
install -Dm644 "$root/LICENSES/MIT.txt" "$appdir/LICENSES/MIT.txt"
install -Dm644 "$root/LICENSES/Apache-2.0.txt" "$appdir/LICENSES/Apache-2.0.txt"
install -Dm644 "$root/LICENSING.md" "$appdir/LICENSING.md"
install -Dm644 "$root/README.md" "$appdir/README.md"
install -Dm644 "$root/CHANGELOG.md" "$appdir/CHANGELOG.md"

# Clamp all timestamps inside the AppDir for reproducible SquashFS and tar.gz output.
find "$appdir" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +

mkdir -p "$out_dir"

# 1. Portable Desktop .tar.gz (all 6 architectures).
tar -C "$stage" \
  --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
  -cf "$stage/$bundle_name.tar" "$bundle_name"
gzip -n -9 "$stage/$bundle_name.tar"
mv "$stage/$bundle_name.tar.gz" "$out_dir/$bundle_name.tar.gz"

# 2. Universal .AppImage (x86_64, aarch64, armhf — where upstream type2-runtime
# ships a statically linked runtime binary).
runtime_bin="/opt/appimage/runtime-$target_arch"
if [ -f "$runtime_bin" ]; then
  # squashfs-tools 4.6+ reads SOURCE_DATE_EPOCH directly (setting -mkfs-time
  # or -all-time alongside SOURCE_DATE_EPOCH is an error).
  mksquashfs "$appdir" "$stage/app.sqfs" \
    -root-owned -noappend -comp zstd -Xcompression-level 15 \
    -processors 1 >/dev/null
  appimage="$out_dir/totaldrop-$ver-$target_arch.AppImage"
  cat "$runtime_bin" "$stage/app.sqfs" > "$appimage"
  chmod 0755 "$appimage"
fi

ls -lh "$out_dir"
