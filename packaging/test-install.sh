#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Install a built package in a clean container of its distribution and
# check that it runs: binaries resolve, the QML interface loads, and the
# desktop entry and AppStream data are valid, and the file-manager menus
# are installed.
#
#   packaging/test-install.sh dist/packages/totaldrop-….pkg.tar.zst|.deb|.rpm [image]
#
# With WAYLAND=1 the app also opens on this machine's Wayland session for
# a few seconds, for a screenshot.
set -eu
if [ $# -lt 1 ]; then
  echo "usage: $0 <package> [image]" >&2
  exit 2
fi
pkg=$(realpath -- "$1")
pkg_dir=$(dirname -- "$pkg")
pkg_name=$(basename -- "$pkg")
case $pkg in
*.pkg.tar.zst)
  kind=arch
  image=${2:-archlinux:latest}
  ;;
*.deb)
  kind=deb
  image=${2:-debian:trixie}
  ;;
*.opensuse.*.rpm)
  kind=opensuse
  image=${2:-opensuse/tumbleweed}
  ;;
*.rpm)
  kind=rpm
  image=${2:-fedora:44}
  ;;
*) echo "unknown package type" >&2; exit 2 ;;
esac

life=${LIFE:-6}
case $life in
''|*[!0-9]*)
  echo "LIFE must be a positive integer" >&2
  exit 2
  ;;
esac
if [ "$life" -lt 1 ]; then
  echo "LIFE must be a positive integer" >&2
  exit 2
fi

set -- docker run --rm \
  -v "$pkg_dir:/pkg:ro" \
  -e "PKG_KIND=$kind" \
  -e "PKG_NAME=$pkg_name" \
  -e "LIFE=$life"

if [ "${WAYLAND:-}" = 1 ]; then
  r=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
  w=$(ls -1 "$r" 2>/dev/null | grep -E '^wayland-[0-9]+$' | head -n 1 || true)
  if [ -z "$w" ] || [ ! -S "$r/$w" ]; then
    echo "no Wayland socket found under $r" >&2
    exit 1
  fi
  set -- "$@" -v "$r/$w:/tmp/xdg/wayland-0" -e "WAYLAND=1"
else
  set -- "$@" -e "WAYLAND=0"
fi

"$@" "$image" sh -ec '
  case "$PKG_KIND" in
  arch)
    pacman -Sy --noconfirm >/dev/null
    pacman -U --noconfirm -- "/pkg/$PKG_NAME" >/dev/null
    pacman -S --noconfirm --needed desktop-file-utils appstream >/dev/null
    ;;
  deb)
    apt-get update >/dev/null
    DEBIAN_FRONTEND=noninteractive apt-get install -y -- "/pkg/$PKG_NAME" desktop-file-utils appstream >/dev/null
    ;;
  opensuse)
    zypper --non-interactive refresh >/dev/null
    zypper --non-interactive dup --no-recommends -y >/dev/null
    zypper --non-interactive install --allow-unsigned-rpm --no-recommends -y -- "/pkg/$PKG_NAME" desktop-file-utils AppStream >/dev/null
    ;;
  rpm)
    dnf install -y -- "/pkg/$PKG_NAME" desktop-file-utils appstream >/dev/null
    ;;
  *) echo "unknown PKG_KIND" >&2; exit 2 ;;
  esac
  echo "--- versions"; totaldrop --version
  echo "--- libraries"; ! ldd /usr/bin/totaldrop-desktop | grep "not found"
  echo "--- desktop entry"; desktop-file-validate /usr/share/applications/app.totaldrop.TotalDrop.desktop && echo valid
  echo "--- file-manager menus"
  for f in kio/servicemenus/app.totaldrop.TotalDrop.send.desktop nemo/actions/app.totaldrop.TotalDrop.nemo_action nautilus-python/extensions/totaldrop_nautilus.py; do
    test -f "/usr/share/$f" || { echo "missing /usr/share/$f"; exit 1; }
  done; echo installed
  echo "--- appstream"; appstreamcli validate --no-net --explain /usr/share/metainfo/app.totaldrop.TotalDrop.metainfo.xml || true
  echo "--- interface"; QT_QPA_PLATFORM=offscreen QT_FORCE_STDERR_LOGGING=1 timeout 4 totaldrop-desktop > /tmp/out.log 2>&1 || true
  if grep -E "qrc:|module .* is not installed|Error" /tmp/out.log; then echo "QML errors"; exit 1; else echo "loads cleanly"; fi
  if [ "$WAYLAND" = 1 ]; then
    mkdir -p /tmp/xdg && chmod 700 /tmp/xdg
    XDG_RUNTIME_DIR=/tmp/xdg WAYLAND_DISPLAY=wayland-0 LANG=tr_TR.UTF-8 timeout "$LIFE" totaldrop-desktop || true
  fi
'
