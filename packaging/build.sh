#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Build one Linux package in its own container, from the working tree.
#
#   packaging/build.sh deb [arch]          → dist/packages/
#   packaging/build.sh rpm [arch]          → dist/packages/
#   packaging/build.sh opensuse [arch]     → dist/packages/
#   packaging/build.sh arch [arch]         → dist/packages/
#   packaging/build.sh appimage [arch]     → dist/packages/
#   packaging/build.sh alpine [arch]       → dist/packages/
#   packaging/build.sh cli <rust-target>   → dist/packages/
#
# Each format has its own recipe (packaging/debian, packaging/rpm,
# packaging/arch, packaging/appimage, packaging/alpine, packaging/cli) and its own build image
# (packaging/containers), so they never affect each other.
set -eu
format=${1:?usage: packaging/build.sh deb [arch] | rpm [arch] | opensuse [arch] | arch [arch] | appimage [arch] | alpine [arch] | cli <rust-target>}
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
case "$SOURCE_DATE_EPOCH" in
  ""|*[!0-9]*) echo "invalid SOURCE_DATE_EPOCH: $SOURCE_DATE_EPOCH" >&2; exit 2 ;;
esac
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
arch_target=""
arch_cross=0
alpine_target=""
alpine_cross=0
if [ "$format" = appimage ] && [ -n "$arg2" ]; then
  case "$arg2" in
    x86_64|aarch64|armhf|ppc64le|riscv64|s390x) target_arch=$arg2 ;;
    *) echo "unsupported AppImage/portable architecture: $arg2" >&2; exit 2 ;;
  esac
elif [ "$format" = arch ] && [ -n "$arg2" ]; then
  case "$arg2" in
    x86_64|aarch64|armv7h|riscv64) arch_target=$arg2 ;;
    *) echo "unsupported Arch architecture: $arg2" >&2; exit 2 ;;
  esac
  if [ "$arch_target" != x86_64 ]; then
    arch_cross=1
  fi
elif [ "$format" = alpine ]; then
  if [ -n "$arg2" ]; then
    case "$arg2" in
      x86_64|aarch64|armv7|ppc64le|riscv64|loongarch64) alpine_target=$arg2 ;;
      *) echo "unsupported Alpine architecture: $arg2" >&2; exit 2 ;;
    esac
  else
    alpine_target=$host_arch
  fi
  if [ "$alpine_target" != "$host_arch" ]; then
    case "$alpine_target" in
      armv7|ppc64le|riscv64|loongarch64) alpine_cross=1 ;;
      *) echo "native runner required for Alpine $alpine_target (host is $host_arch)" >&2; exit 2 ;;
    esac
  fi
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

work_suffix=${target_arch:-${rpm_arch:-${deb_arch:-${arch_target:-$alpine_target}}}}
work=$root/dist/work-$format${work_suffix:+-$work_suffix}; rm -rf "$work"; mkdir -p "$work"
image=totaldrop-build-$format
case $format in
  deb) df=debian ;;
  rpm) df=fedora ;;
  opensuse) df=opensuse ;;
  arch) df=arch ;;
  appimage) df=appimage ;;
  alpine) df=alpine; image="totaldrop-build-alpine-$alpine_target" ;;
  *) echo "deb, rpm, opensuse, arch, appimage, alpine or cli" >&2; exit 2 ;;
esac

if [ "$format" = appimage ] && [ -n "$target_arch" ] && [ "$target_arch" != "$host_arch" ]; then
  image="totaldrop-build-appimage-$target_arch"
  docker build -q --build-arg "TARGET_ARCH=$target_arch" -t "$image" \
    -f "$root/packaging/containers/$df.Dockerfile" "$root/packaging/containers" >/dev/null
elif [ "$format" = alpine ] && [ "$alpine_cross" -eq 1 ]; then
  docker build -q --build-arg "ALPINE_TARGET=$alpine_target" -t "$image" \
    -f "$root/packaging/containers/alpine-cross.Dockerfile" "$root/packaging/containers" >/dev/null
elif [ "$format" = deb ] && [ "$deb_cross" -eq 1 ]; then
  image="totaldrop-build-deb-$deb_arch"
  docker build -q --build-arg "DEB_ARCH=$deb_arch" -t "$image" \
    -f "$root/packaging/containers/debian-cross.Dockerfile" "$root/packaging/containers" >/dev/null
elif [ "$rpm_cross" -eq 1 ]; then
  image="totaldrop-build-$format-$rpm_arch"
  docker build -q --build-arg "RPM_ARCH=$rpm_arch" -t "$image" \
    -f "$root/packaging/containers/$df-cross.Dockerfile" "$root/packaging/containers" >/dev/null
elif [ "$format" = arch ] && [ "$arch_cross" -eq 1 ]; then
  image="totaldrop-build-arch-$arch_target"
  docker build -q --build-arg "ARCH_TARGET=$arch_target" -t "$image" \
    -f "$root/packaging/containers/arch-cross.Dockerfile" "$root/packaging/containers" >/dev/null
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
rpm|opensuse)
  spec=totaldrop.spec
  [ "$format" = opensuse ] && spec=totaldrop-opensuse.spec
  if [ "$format" = opensuse ] && [ "$rpm_cross" -eq 0 ]; then
    # openSUSE pulls in dbus-1-daemon with Qt 6, and dbus-daemon rejects
    # SASL EXTERNAL auth when getpwuid(getuid()) has no passwd entry.
    # Register the caller's numeric UID/GID before dropping privileges with
    # setpriv so %check runs the full D-Bus test suite unprivileged and
    # writes output RPMs owned by the host caller.
    docker run --rm \
      -e HOME=/tmp -e CARGO_HOME=/tmp/cargo -e SOURCE_DATE_EPOCH \
      -e "TD_SRC=$src" -e "TD_SPEC=$spec" \
      -e "TD_UID=$(id -u)" -e "TD_GID=$(id -g)" \
      -v "$work:/w" "$image" sh -ec '
        case "$TD_UID" in
          ""|*[!0-9]*) echo "invalid TD_UID: $TD_UID" >&2; exit 2 ;;
        esac
        case "$TD_GID" in
          ""|*[!0-9]*) echo "invalid TD_GID: $TD_GID" >&2; exit 2 ;;
        esac
        if ! { [ -r /etc/passwd ] && grep -q "^[^:]*:[^:]*:${TD_UID}:" /etc/passwd; } &&
           ! { [ -r /usr/etc/passwd ] && grep -q "^[^:]*:[^:]*:${TD_UID}:" /usr/etc/passwd; }; then
          printf "tdbuilder:x:%s:%s:TotalDrop Builder:/tmp:/bin/sh\n" "$TD_UID" "$TD_GID" >> /etc/passwd
          chmod 0644 /etc/passwd
        fi
        if ! { [ -r /etc/group ] && grep -q "^[^:]*:[^:]*:${TD_GID}:" /etc/group; } &&
           ! { [ -r /usr/etc/group ] && grep -q "^[^:]*:[^:]*:${TD_GID}:" /usr/etc/group; }; then
          printf "tdbuilder:x:%s:\n" "$TD_GID" >> /etc/group
          chmod 0644 /etc/group
        fi
        exec setpriv --reuid="$TD_UID" --regid="$TD_GID" --clear-groups --no-new-privs --inh-caps=-all sh -ec '\''
          mkdir -p /tmp/rpm/SOURCES && cp "/w/$TD_SRC.tar.gz" /tmp/rpm/SOURCES/
          tar xzf "/w/$TD_SRC.tar.gz" -C /tmp "$TD_SRC/packaging/rpm/$TD_SPEC"
          export RUSTUP_TOOLCHAIN=1.99.1
          rpmbuild \
            --define "_topdir /tmp/rpm" \
            --define "use_source_date_epoch_as_buildtime 1" \
            --define "_buildhost reproducible" \
            --define "clamp_mtime_to_source_date_epoch 1" \
            -bb "/tmp/$TD_SRC/packaging/rpm/$TD_SPEC"
          cp /tmp/rpm/RPMS/*/*.rpm /w/
        '\''
      '
  else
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
  fi
  cp "$work"/*.rpm "$out/" ;;
arch)
  cp "$root/packaging/arch/PKGBUILD" "$work/"
  mv "$work/$src.tar.gz" "$work/totaldrop-$ver.tar.gz"
  if [ "$arch_cross" -eq 1 ]; then
    case "$arch_target" in
      aarch64) rust_target=aarch64-unknown-linux-gnu ;;
      armv7h)  rust_target=armv7-unknown-linux-gnueabihf ;;
      riscv64) rust_target=riscv64gc-unknown-linux-gnu ;;
      *) echo "unsupported Arch cross architecture: $arch_target" >&2; exit 2 ;;
    esac
    target_under=$(printf '%s' "$rust_target" | LC_ALL=C tr '-' '_')
    target_upper=$(printf '%s' "$rust_target" | LC_ALL=C tr 'a-z-' 'A-Z_')
    docker run --rm \
      -e SOURCE_DATE_EPOCH \
      -e "TD_ARCH=$arch_target" \
      -e "TD_RUST_TARGET=$rust_target" \
      -e "TD_TARGET_UNDER=$target_under" \
      -e "TD_TARGET_UPPER=$target_upper" \
      -e "TD_UID=$(id -u)" \
      -e "TD_GID=$(id -g)" \
      -v "$work:/w" "$image" sh -ec '
        trap '\''chown -R "$TD_UID:$TD_GID" /w'\'' EXIT
        trap '\''exit 130'\'' INT
        trap '\''exit 143'\'' TERM
        chown -R builder /w && cd /w
        cp /etc/makepkg.conf /tmp/makepkg-cross.conf
        printf "\nCARCH=\"%s\"\nCFLAGS=\"-O2 -pipe -fexceptions -fstack-protector-strong -Wp,-D_FORTIFY_SOURCE=3 -Wformat -Werror=format-security\"\nCXXFLAGS=\"\$CFLAGS -Wp,-D_GLIBCXX_ASSERTIONS\"\nLDFLAGS=\"-Wl,-O1 -Wl,--sort-common -Wl,--as-needed -Wl,-z,relro -Wl,-z,now\"\nOPTIONS=(!strip !docs !libtool !staticlibs emptydirs zipman purge !debug !lto)\n" "$TD_ARCH" >> /tmp/makepkg-cross.conf
        sudo -u builder env \
          TOTALDROP_RUST=1.99.1 \
          TOTALDROP_RUST_TARGET="$TD_RUST_TARGET" \
          RUSTUP_HOME=/opt/rustup \
          CARGO_HOME=/tmp/cargo \
          PATH=/opt/cargo/bin:$PATH \
          SOURCE_DATE_EPOCH="$SOURCE_DATE_EPOCH" \
          QMAKE=/usr/local/bin/cross-qmake6 \
          PKG_CONFIG=/usr/local/bin/cross-pkg-config \
          PKG_CONFIG_ALLOW_CROSS=1 \
          "CC_${TD_TARGET_UNDER}=/usr/local/bin/cross-clang" \
          "CXX_${TD_TARGET_UNDER}=/usr/local/bin/cross-clang++" \
          "AR_${TD_TARGET_UNDER}=/usr/local/bin/cross-ar" \
          "CARGO_TARGET_${TD_TARGET_UPPER}_LINKER=/usr/local/bin/cross-clang++" \
          makepkg --config /tmp/makepkg-cross.conf -sf --nodeps --noconfirm
      '
  else
    docker run --rm -e SOURCE_DATE_EPOCH -e "TD_UID=$(id -u)" -e "TD_GID=$(id -g)" -v "$work:/w" "$image" sh -ec '
      trap '\''chown -R "$TD_UID:$TD_GID" /w'\'' EXIT
      trap '\''exit 130'\'' INT
      trap '\''exit 143'\'' TERM
      chown -R builder /w && cd /w
      sudo -u builder env TOTALDROP_RUST=1.99.1 RUSTUP_HOME=/opt/rustup CARGO_HOME=/tmp/cargo \
        PATH=/opt/cargo/bin:$PATH SOURCE_DATE_EPOCH="$SOURCE_DATE_EPOCH" \
        makepkg -sf --noconfirm'
  fi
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
alpine)
  mkdir -p "$work/pkg"
  cp "$root/packaging/alpine/APKBUILD" "$work/pkg/APKBUILD"
  mv "$work/$src.tar.gz" "$work/pkg/totaldrop-$ver.tar.gz"
  if [ "$alpine_cross" -eq 1 ]; then
    case "$alpine_target" in
      armv7)       rust_target=armv7-unknown-linux-musleabihf;  alpine_chost=armv7-alpine-linux-musleabihf ;;
      ppc64le)     rust_target=powerpc64le-unknown-linux-musl;  alpine_chost=powerpc64le-alpine-linux-musl ;;
      riscv64)     rust_target=riscv64gc-unknown-linux-musl;    alpine_chost=riscv64-alpine-linux-musl ;;
      loongarch64) rust_target=loongarch64-unknown-linux-musl;  alpine_chost=loongarch64-alpine-linux-musl ;;
      *) echo "unsupported Alpine cross architecture: $alpine_target" >&2; exit 2 ;;
    esac
    target_under=$(printf '%s' "$rust_target" | LC_ALL=C tr '-' '_')
    target_upper=$(printf '%s' "$rust_target" | LC_ALL=C tr 'a-z-' 'A-Z_')
    docker run --rm \
      -e SOURCE_DATE_EPOCH \
      -e "TD_ARCH=$alpine_target" \
      -e "TD_CHOST=$alpine_chost" \
      -e "TD_RUST_TARGET=$rust_target" \
      -e "CC_${target_under}=/usr/local/bin/cross-clang" \
      -e "CXX_${target_under}=/usr/local/bin/cross-clang++" \
      -e "AR_${target_under}=/usr/local/bin/cross-ar" \
      -e "CARGO_TARGET_${target_upper}_LINKER=/usr/local/bin/cross-clang++" \
      -e "TD_UID=$(id -u)" \
      -e "TD_GID=$(id -g)" \
      -v "$work:/w" "$image" sh -ec '
        trap '\''chown -R "$TD_UID:$TD_GID" /w'\'' EXIT
        trap '\''exit 130'\'' INT
        trap '\''exit 143'\'' TERM
        mkdir -p /tmp/abuild-keys /tmp/abuild-home/.abuild /tmp/abuild-home/.cargo /tmp/packages
        chmod 0700 /tmp/abuild-keys
        openssl genrsa -out /tmp/abuild-keys/totaldrop-ephemeral.rsa 2048 2>/dev/null
        chmod 0600 /tmp/abuild-keys/totaldrop-ephemeral.rsa
        openssl rsa -in /tmp/abuild-keys/totaldrop-ephemeral.rsa -pubout -out /tmp/abuild-keys/totaldrop-ephemeral.rsa.pub 2>/dev/null
        cp /tmp/abuild-keys/totaldrop-ephemeral.rsa.pub /etc/apk/keys/totaldrop-ephemeral.rsa.pub
        cat > /tmp/abuild-home/.abuild/abuild.conf <<EOF
PACKAGER="TotalDrop <hello@totaldrop.app>"
PACKAGER_PRIVKEY="/tmp/abuild-keys/totaldrop-ephemeral.rsa"
PACKAGER_PUBKEY="/tmp/abuild-keys/totaldrop-ephemeral.rsa.pub"
export CFLAGS="-O2 -pipe -fstack-protector-strong -Wformat -Werror=format-security"
export CXXFLAGS="-O2 -pipe -fstack-protector-strong -Wformat -Werror=format-security -D_GLIBCXX_ASSERTIONS=1"
export LDFLAGS="-Wl,--as-needed,-O1,--sort-common -Wl,-z,relro -Wl,-z,now"
export RUSTFLAGS="-C target-feature=-crt-static"
export CARGO_PROFILE_RELEASE_LTO="false"
EOF
        chown -R builder:abuild /tmp/abuild-keys /tmp/abuild-home /tmp/packages /w
        env \
          HOME=/tmp/abuild-home \
          TOTALDROP_RUST=1.99.1 \
          TOTALDROP_RUST_TARGET="$TD_RUST_TARGET" \
          RUSTUP_HOME=/opt/rustup \
          CARGO_HOME=/tmp/abuild-home/.cargo \
          PATH=/usr/local/bin:/opt/cargo/bin:$PATH \
          SOURCE_DATE_EPOCH="$SOURCE_DATE_EPOCH" \
          ABUILD_LAST_COMMIT="" \
          CARCH="$TD_ARCH" \
          CHOST="$TD_CHOST" \
          CBUILDROOT="/sysroot/$TD_ARCH" \
          QMAKE=/usr/local/bin/cross-qmake6 \
          PKG_CONFIG=/usr/local/bin/cross-pkg-config \
          PKG_CONFIG_ALLOW_CROSS=1 \
          su -s /bin/sh builder -c '\''set -eu; export HOME=/tmp/abuild-home; cd /w/pkg; abuild -d -P /tmp/packages -s /w/pkg checksum; abuild -d -P /tmp/packages -s /w/pkg'\''
        set -- /tmp/packages/w/"$TD_ARCH"/totaldrop-*.apk
        [ "$#" -eq 1 ] && [ -f "$1" ] || { echo "expected one Alpine package for $TD_ARCH" >&2; exit 1; }
        base=$(basename -- "$1" .apk)
        cp "$1" "/w/${base}-${TD_ARCH}.apk"
      '
  else
    docker run --rm \
      -e SOURCE_DATE_EPOCH \
      -e "TD_ARCH=$alpine_target" \
      -e "TD_UID=$(id -u)" \
      -e "TD_GID=$(id -g)" \
      -v "$work:/w" "$image" sh -ec '
        trap '\''chown -R "$TD_UID:$TD_GID" /w'\'' EXIT
        trap '\''exit 130'\'' INT
        trap '\''exit 143'\'' TERM
        mkdir -p /tmp/abuild-keys /tmp/abuild-home/.abuild /tmp/abuild-home/.cargo /tmp/packages
        chmod 0700 /tmp/abuild-keys
        openssl genrsa -out /tmp/abuild-keys/totaldrop-ephemeral.rsa 2048 2>/dev/null
        chmod 0600 /tmp/abuild-keys/totaldrop-ephemeral.rsa
        openssl rsa -in /tmp/abuild-keys/totaldrop-ephemeral.rsa -pubout -out /tmp/abuild-keys/totaldrop-ephemeral.rsa.pub 2>/dev/null
        cp /tmp/abuild-keys/totaldrop-ephemeral.rsa.pub /etc/apk/keys/totaldrop-ephemeral.rsa.pub
        cat > /tmp/abuild-home/.abuild/abuild.conf <<EOF
PACKAGER="TotalDrop <hello@totaldrop.app>"
PACKAGER_PRIVKEY="/tmp/abuild-keys/totaldrop-ephemeral.rsa"
PACKAGER_PUBKEY="/tmp/abuild-keys/totaldrop-ephemeral.rsa.pub"
export RUSTFLAGS="-C target-feature=-crt-static"
export CARGO_PROFILE_RELEASE_LTO="false"
EOF
        chown -R builder:abuild /tmp/abuild-keys /tmp/abuild-home /tmp/packages /w
        env \
          HOME=/tmp/abuild-home \
          TOTALDROP_RUST=1.99.1 \
          RUSTUP_HOME=/opt/rustup \
          CARGO_HOME=/tmp/abuild-home/.cargo \
          PATH=/opt/cargo/bin:$PATH \
          SOURCE_DATE_EPOCH="$SOURCE_DATE_EPOCH" \
          ABUILD_LAST_COMMIT="" \
          su -s /bin/sh builder -c '\''set -eu; export HOME=/tmp/abuild-home; cd /w/pkg; abuild -d -P /tmp/packages -s /w/pkg checksum; abuild -d -P /tmp/packages -s /w/pkg'\''
        set -- /tmp/packages/w/"$TD_ARCH"/totaldrop-*.apk
        [ "$#" -eq 1 ] && [ -f "$1" ] || { echo "expected one Alpine package for $TD_ARCH" >&2; exit 1; }
        base=$(basename -- "$1" .apk)
        cp "$1" "/w/${base}-${TD_ARCH}.apk"
      '
  fi
  cp "$work"/*.apk "$out/" ;;
esac
ls -la "$out"
