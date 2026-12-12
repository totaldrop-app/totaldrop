#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Check that a built package carries the file-manager menus (#303) and
# only suggests the Nautilus and Caja Python bindings, never requires them (#319).
#
#   packaging/check-package-contents.sh dist/packages/totaldrop-….deb|.rpm|.pkg.tar.zst|.apk|.AppImage|.tar.gz …
#   packaging/check-package-contents.sh --flatpak DIR
#   packaging/check-package-contents.sh --snap FILE
#   packaging/check-package-contents.sh --check deb|rpm|opensuse|arch|alpine|flatpak|appimage|snap|cli FILES DEPS
#
# The first form reads the package with its own distribution's tools, in
# the image packaging/build.sh built it in (totaldrop-build-…), so it runs
# right after build.sh on any machine with Docker. Standalone CLI archives
# (totaldrop-cli-*.tar.gz) are inspected directly with tar. --flatpak checks an
# installed or built Flatpak's files/ folder and --snap checks a .snap
# package via unsquashfs -l: sandboxed packages cannot add to another
# program's menu, so the menus must not be there (and the Snap must also
# carry its binaries/desktop metadata without the build-only opt/rust
# toolchain). --check is the check itself on a list of files (one path per
# line) and the package's dependency fields, for
# packaging/test-check-package-contents.sh.
set -eu
export LC_ALL=C

menus="usr/share/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop
usr/share/nemo/actions/app.totaldrop.TotalDrop.nemo_action
usr/share/nautilus-python/extensions/totaldrop_nautilus.py
usr/share/Thunar/sendto/app.totaldrop.TotalDrop.thunar-sendto.desktop
usr/share/file-manager/actions/app.totaldrop.TotalDrop.pcmanfm-action.desktop
usr/share/contractor/app.totaldrop.TotalDrop.contract
usr/share/caja-python/extensions/totaldrop_caja.py"
snap_required="usr/bin/totaldrop-desktop
usr/bin/totaldrop
meta/gui/totaldrop.desktop
usr/share/metainfo/app.totaldrop.TotalDrop.metainfo.xml
usr/share/icons/hicolor/scalable/apps/app.totaldrop.TotalDrop.svg
usr/share/icons/hicolor/symbolic/apps/app.totaldrop.TotalDrop-symbolic.svg"

appimage_required="AppRun
totaldrop
totaldrop-desktop
install-user.sh
uninstall-user.sh
app.totaldrop.TotalDrop.desktop
app.totaldrop.TotalDrop.svg
.DirIcon
usr/bin/totaldrop
usr/bin/totaldrop-desktop
usr/bin/qt.conf
usr/share/applications/app.totaldrop.TotalDrop.desktop
usr/share/metainfo/app.totaldrop.TotalDrop.metainfo.xml
usr/lib/libQt6Core.so.6
usr/lib/libQt6Qml.so.6
usr/lib/libQt6QuickControls2.so.6
usr/lib/qt6/plugins/platforms/libqxcb.so
usr/lib/qt6/plugins/platforms/libqwayland-generic.so
usr/lib/qt6/plugins/platformthemes/libqxdgdesktopportal.so
usr/lib/qt6/qml/QtQuick/Controls/Fusion/qmldir
usr/lib-compat/libc.so.6
usr/lib-compat/libstdc++.so.6
LICENSES/GPL-3.0-or-later.txt
LICENSES/MIT.txt
LICENSES/Apache-2.0.txt
LICENSING.md"

cli_required="totaldrop
README.md
LICENSING.md
LICENSES/GPL-3.0-or-later.txt
LICENSES/MIT.txt
LICENSES/Apache-2.0.txt"

# check FORMAT FILES DEPS: FILES lists the package's paths, DEPS holds its
# dependency fields, one "field: value" per line, field names lowercase:
# depends, recommends, suggests (deb, rpm) or depend, optdepend (arch, alpine).
check() {
  format=$1 files=$2 deps=$3 bad=0
  if [ "$format" = cli ]; then
    # Validate raw archive entries BEFORE stripping leading "/" or "./" so
    # absolute paths, "./", traversal (".."), stray directories, duplicates,
    # and filenames with spaces or globs can never slip past.
    raw=$(grep . "$files" || true)
    [ -n "$raw" ] || { echo "empty CLI archive" >&2; return 1; }
    if printf '%s\n' "$raw" | grep -Eq '^(/|\./)'; then
      echo "CLI archive contains absolute or ./-prefixed path" >&2
      return 1
    fi
    if printf '%s\n' "$raw" | grep -Eq '(^|/)\.\.(/|$)'; then
      echo "CLI archive contains parent-directory traversal" >&2
      return 1
    fi
    all_roots=$(printf '%s\n' "$raw" | cut -d/ -f1 | sort -u)
    if [ "$(printf '%s\n' "$all_roots" | grep -c . || true)" -ne 1 ] ||
       ! printf '%s\n' "$all_roots" | grep -Eq '^totaldrop-cli-[A-Za-z0-9._-]+$'; then
      echo "CLI archive must unpack into one totaldrop-cli-* directory" >&2
      return 1
    fi
    entries=$(printf '%s\n' "$raw" | grep -v '/$' || true)
    [ -n "$entries" ] || { echo "empty CLI archive" >&2; return 1; }
    if printf '%s\n' "$entries" | grep -qv '/'; then
      echo "CLI archive has files outside its top-level directory" >&2
      return 1
    fi
    rel=$(printf '%s\n' "$entries" | sed 's,^[^/]*/,,')
    expected_count=$(printf '%s\n' "$cli_required" | grep -c .)
    actual_count=$(printf '%s\n' "$rel" | grep -c .)
    if [ "$actual_count" -ne "$expected_count" ]; then
      echo "CLI archive file count mismatch: expected $expected_count, got $actual_count" >&2
      bad=1
    fi
    while IFS= read -r req; do
      [ -n "$req" ] || continue
      if ! printf '%s\n' "$rel" | grep -qxF "$req"; then
        echo "missing $req in CLI archive" >&2; bad=1
      fi
    done <<EOF
$cli_required
EOF
    while IFS= read -r got; do
      [ -n "$got" ] || continue
      if ! printf '%s\n' "$cli_required" | grep -qxF "$got"; then
        echo "unexpected file $got in CLI archive" >&2; bad=1
      fi
    done <<EOF
$rel
EOF
    [ "$bad" = 0 ] && echo "CLI archive contents ok"
    return "$bad"
  fi
  # Paths without a leading "squashfs-root/", "/" or "./", so every format reads the same.
  paths=$(sed -e 's,^squashfs-root/,,' -e 's,^\./,,' -e 's,^/,,' "$files")
  for m in $menus; do
    if [ "$format" = flatpak ]; then
      # A Flatpak's files/ folder is its /app; the menus go nowhere in it.
      rel=${m#usr/}
      if printf '%s\n' "$paths" | grep -qxF "$rel"; then
        echo "the Flatpak must not carry /app/$rel" >&2; bad=1
      fi
    elif [ "$format" = snap ]; then
      if printf '%s\n' "$paths" | grep -qxF "$m"; then
        echo "the Snap must not carry /$m" >&2; bad=1
      fi
    elif ! printf '%s\n' "$paths" | grep -qxF "$m"; then
      echo "missing /$m" >&2; bad=1
    fi
  done
  if [ "$format" = snap ]; then
    for r in $snap_required; do
      if ! printf '%s\n' "$paths" | grep -qxF "$r"; then
        echo "missing /$r in Snap" >&2; bad=1
      fi
    done
    if printf '%s\n' "$paths" | grep -qE '^usr/share/(kio|nemo|nautilus-python|Thunar|file-manager|contractor|caja-python)(/|$)'; then
      echo "the Snap must not carry host file-manager menus" >&2; bad=1
    fi
    if printf '%s\n' "$paths" | grep -qE '(^|/)opt/rust(/|$)'; then
      echo "the Snap must not carry the build-only Rust toolchain (opt/rust)" >&2; bad=1
    fi
  fi
  case $format in
  deb) bindings="python3-nautilus python3-caja"; weak='recommends|suggests'; hard=depends ;;
  rpm) bindings="nautilus-python python3-caja"; weak='recommends|suggests'; hard=depends ;;
  opensuse) bindings=python3-nautilus; weak='recommends|suggests'; hard=depends ;;
  arch) bindings="nautilus-python python-caja"; weak=optdepend; hard=depend ;;
  alpine)
    # Alpine does not package nautilus-python or python-caja and .apk has no
    # weak-dependency field; verify hard dependencies were read and never pull
    # in Nautilus or Caja Python bindings (#319, #783).
    if ! grep -Eqi '^depend:' "$deps"; then
      echo "no depend field was read from the package" >&2; bad=1
    fi
    if grep -Ei '^depend:' "$deps" | grep -Eq '(^|[^A-Za-z0-9_.+-])(nautilus-python|python3-nautilus|python-caja|python3-caja)([^A-Za-z0-9_.+-]|$)'; then
      echo "nautilus/caja python bindings are required (depend); they must not be required" >&2; bad=1
    fi
    [ "$bad" = 0 ] && echo "file-manager menus installed, no hard Nautilus or Caja Python binding dependency"
    return "$bad" ;;
  flatpak) [ "$bad" = 0 ] && echo "no file-manager menus, as expected"; return "$bad" ;;
  appimage)
    for req in $appimage_required; do
      if ! printf '%s\n' "$paths" | grep -qxF "$req"; then
        echo "missing $req" >&2; bad=1
      fi
    done
    if ! printf '%s\n' "$paths" | grep -Eq '^usr/lib-compat/(ld-linux[^/]*\.so\.|ld64\.so\.|ld\.so\.)'; then
      echo "missing dynamic linker in usr/lib-compat/" >&2; bad=1
    fi
    # Host GPU/windowing/system libraries and core glibc/libstdc++ must stay out
    # of usr/lib/ (glibc/libstdc++ belong strictly in usr/lib-compat/ for LTS
    # fallback). The alternation is COMPAT_SONAME_PATTERNS + HOST_ONLY_PATTERNS
    # from packaging/appimage/bundle_runtime.py translated 1:1 (fnmatch '*' as
    # [^/]*); test_bundle_runtime.py fails if the two drift apart.
    if printf '%s\n' "$paths" | grep -Eq '^usr/lib/(ld-linux[^/]*\.so\.[^/]*|ld64\.so\.[^/]*|ld\.so\.[^/]*|libc\.so\.[^/]*|libm\.so\.[^/]*|libmvec\.so\.[^/]*|libdl\.so\.[^/]*|libpthread\.so\.[^/]*|librt\.so\.[^/]*|libresolv\.so\.[^/]*|libanl\.so\.[^/]*|libutil\.so\.[^/]*|libstdc\+\+\.so\.[^/]*|libgcc_s\.so\.[^/]*|libGL\.so[^/]*|libGLX\.so[^/]*|libGLdispatch\.so[^/]*|libEGL\.so[^/]*|libvulkan\.so[^/]*|libdrm\.so[^/]*|libdrm_[^/]*\.so[^/]*|libgbm\.so[^/]*|libwayland-client\.so[^/]*|libwayland-cursor\.so[^/]*|libwayland-egl\.so[^/]*|libwayland-server\.so[^/]*|libX11\.so[^/]*|libX11-xcb\.so[^/]*|libxcb\.so\.1[^/]*|libXau\.so[^/]*|libXdmcp\.so[^/]*|libICE\.so[^/]*|libSM\.so[^/]*|libdbus-1\.so[^/]*|libfontconfig\.so[^/]*|libfreetype\.so[^/]*|libexpat\.so[^/]*|libz\.so\.1[^/]*|libuuid\.so[^/]*|libcap\.so[^/]*|libsystemd\.so[^/]*|libudev\.so[^/]*|libnss_[^/]*\.so[^/]*|libasound\.so[^/]*|libpipewire-[^/]*\.so[^/]*|libpulse[^/]*\.so[^/]*)$'; then
      echo "forbidden host-only or compat library leaked into usr/lib/" >&2; bad=1
    fi
    [ "$bad" = 0 ] && echo "portable/AppImage layout, Qt 6 runtime, compat fallback, and file-manager menus ok"
    return "$bad" ;;
  snap) [ "$bad" = 0 ] && echo "Snap contents ok (binaries, metadata, no file-manager menus or opt/rust)"; return "$bad" ;;
  *) echo "unknown format $format" >&2; return 2 ;;
  esac
  for b in $bindings; do
    word="(^|[^A-Za-z0-9_.+-])$b([^A-Za-z0-9_.+-]|\$)"
    if ! grep -Ei "^($weak):" "$deps" | grep -Eq "$word"; then
      echo "$b is not suggested ($(echo "$weak" | tr '|' '/'))" >&2; bad=1
    fi
    if grep -Ei "^($hard):" "$deps" | grep -Eq "$word"; then
      echo "$b is required ($hard); it must only be suggested" >&2; bad=1
    fi
  done
  # Every real package has hard dependencies (Qt at least): none read means
  # the fields were not read, and the check below would pass on nothing.
  if ! grep -Eqi "^($hard):" "$deps"; then
    echo "no $hard field was read from the package" >&2; bad=1
  fi
  [ "$bad" = 0 ] && echo "file-manager menus installed, $bindings suggested"
  return "$bad"
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

case ${1:-} in
--check)
  [ $# = 4 ] || { echo "--check FORMAT FILES DEPS" >&2; exit 2; }
  check "$2" "$3" "$4"; exit ;;
--flatpak)
  [ $# = 2 ] && [ -d "$2" ] || { echo "--flatpak DIR (a Flatpak's files/ folder)" >&2; exit 2; }
  # Only absence is checked below, so first make sure this is TotalDrop's
  # Flatpak, not an empty or wrong folder that would pass.
  [ -x "$2/bin/totaldrop-desktop" ] || { echo "$2 is not TotalDrop's Flatpak files/ folder" >&2; exit 2; }
  (cd "$2" && find . -type f -o -type l) > "$tmp/files"
  : > "$tmp/deps"
  check flatpak "$tmp/files" "$tmp/deps"; exit ;;
--snap)
  [ $# = 2 ] && [ -f "$2" ] || { echo "--snap FILE (a .snap package)" >&2; exit 2; }
  command -v unsquashfs >/dev/null 2>&1 || { echo "unsquashfs is required for --snap" >&2; exit 2; }
  case "$2" in
    -*) snap_arg="./$2" ;;
    *) snap_arg="$2" ;;
  esac
  unsquashfs -l "$snap_arg" > "$tmp/unsquashfs.out"
  sed -n 's,^squashfs-root/,,p' "$tmp/unsquashfs.out" > "$tmp/files"
  : > "$tmp/deps"
  check snap "$tmp/files" "$tmp/deps"; exit ;;
esac

# run COMMAND: COMMAND in the image build.sh built (never a same-named one
# from a registry), with the package as "$1", never pasted into its text.
run() {
  docker run --rm --pull=never \
    --mount "type=bind,src=$(dirname "$pkg"),dst=/pkg,readonly" \
    "$image" sh -ec "$1" sh "/pkg/$name"
}

# resolve_image PREFERRED FALLBACK: use the arch-suffixed cross image when
# present, falling back to the native tag.
resolve_image() {
  if docker image inspect "$1" >/dev/null 2>&1; then
    image=$1
  else
    image=$2
  fi
}

[ $# -ge 1 ] || { echo "one or more .deb, .rpm, .pkg.tar.zst, .apk, .AppImage, .snap or .tar.gz packages" >&2; exit 2; }
failed=0
for arg in "$@"; do
  [ -f "$arg" ] || { echo "not a file: $arg" >&2; exit 2; }
  pkg=$(realpath "$arg")
  name=$(basename "$pkg")
  # The commands are single-quoted on purpose: "$1" is the container's.
  # shellcheck disable=SC2016
  strip=""
  case $name in
  *.deb) format=deb image=totaldrop-build-deb
    case $name in
      *_amd64.deb)   resolve_image totaldrop-build-deb-amd64 totaldrop-build-deb ;;
      *_arm64.deb)   resolve_image totaldrop-build-deb-arm64 totaldrop-build-deb ;;
      *_armhf.deb)   resolve_image totaldrop-build-deb-armhf totaldrop-build-deb ;;
      *_ppc64el.deb) resolve_image totaldrop-build-deb-ppc64el totaldrop-build-deb ;;
      *_riscv64.deb) resolve_image totaldrop-build-deb-riscv64 totaldrop-build-deb ;;
      *_s390x.deb)   resolve_image totaldrop-build-deb-s390x totaldrop-build-deb ;;
    esac
    list='dpkg-deb --fsys-tarfile "$1" | tar -t'
    # Prints "Field: value" for each field present, nothing for the rest.
    fields='dpkg-deb -f "$1" Depends Pre-Depends Recommends Suggests | sed "s/^Pre-Depends:/Depends:/"' ;;
  *.opensuse.*.rpm) format=opensuse image=totaldrop-build-opensuse
    case $name in
      *.armv7hl.rpm) resolve_image totaldrop-build-opensuse-armv7hl totaldrop-build-opensuse ;;
      *.ppc64le.rpm) resolve_image totaldrop-build-opensuse-ppc64le totaldrop-build-opensuse ;;
      *.riscv64.rpm) resolve_image totaldrop-build-opensuse-riscv64 totaldrop-build-opensuse ;;
      *.s390x.rpm)   resolve_image totaldrop-build-opensuse-s390x totaldrop-build-opensuse ;;
    esac
    list='rpm -qlp "$1"'
    fields='r=$(rpm -qp --requires "$1"); m=$(rpm -qp --recommends "$1"); s=$(rpm -qp --suggests "$1")
      printf "%s\n" "$r" | sed "s/^/depends: /"
      [ -z "$m" ] || printf "%s\n" "$m" | sed "s/^/recommends: /"
      [ -z "$s" ] || printf "%s\n" "$s" | sed "s/^/suggests: /"' ;;
  *.rpm) format=rpm image=totaldrop-build-rpm
    case $name in
      *.ppc64le.rpm) resolve_image totaldrop-build-rpm-ppc64le totaldrop-build-rpm ;;
      *.s390x.rpm)   resolve_image totaldrop-build-rpm-s390x totaldrop-build-rpm ;;
    esac
    list='rpm -qlp "$1"'
    fields='r=$(rpm -qp --requires "$1"); m=$(rpm -qp --recommends "$1"); s=$(rpm -qp --suggests "$1")
      printf "%s\n" "$r" | sed "s/^/depends: /"
      [ -z "$m" ] || printf "%s\n" "$m" | sed "s/^/recommends: /"
      [ -z "$s" ] || printf "%s\n" "$s" | sed "s/^/suggests: /"' ;;
  *.pkg.tar.zst) format=arch image=totaldrop-build-arch
    case $name in
      *-aarch64.pkg.tar.zst) resolve_image totaldrop-build-arch-aarch64 totaldrop-build-arch ;;
      *-armv7h.pkg.tar.zst)  resolve_image totaldrop-build-arch-armv7h totaldrop-build-arch ;;
      *-riscv64.pkg.tar.zst) resolve_image totaldrop-build-arch-riscv64 totaldrop-build-arch ;;
    esac
    list='bsdtar -tf "$1"'
    # .PKGINFO says "depend = …" and "optdepend = …: why".
    fields='bsdtar -xOf "$1" .PKGINFO | sed -n "s/^\(depend\|optdepend\) = /\1: /p"' ;;
  *.AppImage) format=appimage image=totaldrop-build-appimage
    case $name in
      *-x86_64.AppImage)  resolve_image totaldrop-build-appimage-x86_64 totaldrop-build-appimage ;;
      *-aarch64.AppImage) resolve_image totaldrop-build-appimage-aarch64 totaldrop-build-appimage ;;
      *-armhf.AppImage)   resolve_image totaldrop-build-appimage-armhf totaldrop-build-appimage ;;
    esac
    list='off=$(python3 -I -c "import struct,sys; f=open(sys.argv[1],\"rb\"); h=f.read(64); assert h[:4]==b\"\x7fELF\"; c=h[4]; e=\"<\" if h[5]==1 else \">\"; shoff,shent,shnum=(struct.unpack(e+\"IHH\",h[32:36]+h[46:50]) if c==1 else struct.unpack(e+\"QHH\",h[40:48]+h[58:62])); off=shoff+shent*shnum; f.seek(off); assert f.read(4)==b\"hsqs\"; print(off)" "$1")
      unsquashfs -o "$off" -l "$1"'
    strip='s|^squashfs-root/||p'
    fields=':' ;;
  totaldrop-desktop-*.tar.gz) format=appimage image=totaldrop-build-appimage
    case $name in
      *-x86_64.tar.gz)  resolve_image totaldrop-build-appimage-x86_64 totaldrop-build-appimage ;;
      *-aarch64.tar.gz) resolve_image totaldrop-build-appimage-aarch64 totaldrop-build-appimage ;;
      *-armhf.tar.gz)   resolve_image totaldrop-build-appimage-armhf totaldrop-build-appimage ;;
      *-ppc64le.tar.gz) resolve_image totaldrop-build-appimage-ppc64le totaldrop-build-appimage ;;
      *-riscv64.tar.gz) resolve_image totaldrop-build-appimage-riscv64 totaldrop-build-appimage ;;
      *-s390x.tar.gz)   resolve_image totaldrop-build-appimage-s390x totaldrop-build-appimage ;;
    esac
    list='tar -tzf "$1"'
    strip='s|^[^/]*/||p'
    fields=':' ;;
  totaldrop-cli-*.tar.gz) format=cli
    tar -tzf "$pkg" > "$tmp/files"
    : > "$tmp/deps"
    echo "--- $name"
    check "$format" "$tmp/files" "$tmp/deps" || failed=1
    continue ;;
  *.apk) format=alpine image=totaldrop-build-alpine
    case $name in
      *-x86_64.apk)      image=totaldrop-build-alpine-x86_64 ;;
      *-aarch64.apk)     image=totaldrop-build-alpine-aarch64 ;;
      *-armv7.apk)       image=totaldrop-build-alpine-armv7 ;;
      *-ppc64le.apk)     image=totaldrop-build-alpine-ppc64le ;;
      *-riscv64.apk)     image=totaldrop-build-alpine-riscv64 ;;
      *-loongarch64.apk) image=totaldrop-build-alpine-loongarch64 ;;
    esac
    if ! docker image inspect "$image" >/dev/null 2>&1; then
      image="totaldrop-build-alpine-$(uname -m)"
    fi
    list='bsdtar -tf "$1"'
    # Alpine .PKGINFO lists each runtime dependency on a "depend = …" line.
    fields='bsdtar -xOf "$1" .PKGINFO | sed -n "s/^depend = /depend: /p"' ;;
  *) echo "unknown package type: $name" >&2; exit 2 ;;
  esac
  run "$list" > "$tmp/files.raw"
  if [ -n "$strip" ]; then
    sed -n "$strip" "$tmp/files.raw" > "$tmp/files"
  else
    mv "$tmp/files.raw" "$tmp/files"
  fi
  run "$fields" > "$tmp/deps"
  echo "--- $name"
  check "$format" "$tmp/files" "$tmp/deps" || failed=1
done
exit "$failed"
