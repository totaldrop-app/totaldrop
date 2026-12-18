#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Lint an Arch Linux PKGBUILD and/or built .pkg.tar.zst package with namcap
# (#34). namcap exits 0 even when it reports errors ("E:"), so this wrapper
# parses its output and fails on any unexpected error or warning.
#
#   packaging/arch/check-namcap.sh [--local] PKGBUILD|PKG.pkg.tar.zst ...
#   packaging/arch/check-namcap.sh --check-output pkgbuild|pkg FILE
#
# By default, namcap runs in the totaldrop-build-arch image built by
# packaging/build.sh arch (with --pull=never). Pass --local on an Arch host
# that already has namcap installed. --check-output checks captured namcap
# output directly, for packaging/arch/test-check-namcap.sh.
#
# Policy:
# - PKGBUILD files must produce zero namcap errors and zero warnings.
# - Built packages (totaldrop or totaldrop-bin) must produce zero unexpected
#   errors or warnings. The only allowlisted messages are documented namcap
#   false positives in the minimal build container:
#     1. usr/share/nautilus-python/extensions/totaldrop_nautilus.py and
#        usr/share/caja-python/extensions/totaldrop_caja.py:
#        nautilus-python and python-caja are intentionally optdepends (#319)
#        and are not installed in the minimal container, so namcap cannot
#        resolve their transitive python/gi/glib2 dependencies from the local
#        pacman DB.
#     2. app.totaldrop QML module in usr/bin/totaldrop-desktop:
#        embedded inside the binary by cxx-qt, not a separate system QML package.
#     3. qt6-wayland, qt6-svg, xdg-desktop-portal, ttf-font:
#        dynamically loaded Qt plugins, D-Bus portal service, and virtual font
#        package that ELF NEEDED scanning cannot detect.
set -eu

usage() {
  echo "Usage: $0 [--local] PKGBUILD|PKG.pkg.tar.zst ..." >&2
  echo "       $0 --check-output pkgbuild|pkg FILE" >&2
  exit 2
}

# check_output KIND FILE: KIND is "pkgbuild" or "pkg".
check_output() {
  kind=$1 file=$2
  [ -f "$file" ] || { echo "not a file: $file" >&2; return 2; }
  case $kind in
  pkgbuild)
    bad=$(grep -E '[^[:space:]]' "$file" || true)
    if [ -n "$bad" ]; then
      echo "unexpected namcap output for PKGBUILD:" >&2
      printf '%s\n' "$bad" >&2
      return 1
    fi
    return 0
    ;;
  pkg)
    # Match only exact allowlisted lines; any other non-empty line fails.
    bad=$(awk '
      /^[[:space:]]*$/ { next }
      /^(totaldrop|totaldrop-bin) E: Dependency python detected and not included \(python modules \[\047sys\047\] needed in files \[\047usr\/share\/(nautilus-python\/extensions\/totaldrop_nautilus|caja-python\/extensions\/totaldrop_caja)\.py\047(, \047usr\/share\/(nautilus-python\/extensions\/totaldrop_nautilus|caja-python\/extensions\/totaldrop_caja)\.py\047)?\]\)$/ { next }
      /^(totaldrop|totaldrop-bin) W: Referenced python module \047gi(\.repository\.(GLib|GObject|Gdk|Gio|Nautilus|Caja))?\047 is an uninstalled dependency \(needed in files \[\047usr\/share\/(nautilus-python\/extensions\/totaldrop_nautilus|caja-python\/extensions\/totaldrop_caja)\.py\047(, \047usr\/share\/(nautilus-python\/extensions\/totaldrop_nautilus|caja-python\/extensions\/totaldrop_caja)\.py\047)?\]\)$/ { next }
      /^(totaldrop|totaldrop-bin) W: Dependency glib2 detected and implicitly satisfied \(python modules \[\047gi\.repository\.(GLib|Gio|GObject)\047(, \047gi\.repository\.(GLib|Gio|GObject)\047)*\] needed in files \[\047usr\/share\/(nautilus-python\/extensions\/totaldrop_nautilus|caja-python\/extensions\/totaldrop_caja)\.py\047(, \047usr\/share\/(nautilus-python\/extensions\/totaldrop_nautilus|caja-python\/extensions\/totaldrop_caja)\.py\047)?\]\)$/ { next }
      /^(totaldrop|totaldrop-bin) W: Referenced QML module \047app\.totaldrop\047 is an uninstalled dependency \(needed in files \[\047usr\/bin\/totaldrop-desktop\047\]\)$/ { next }
      /^(totaldrop|totaldrop-bin) W: Dependency included, but may not be needed \(\047(qt6-wayland|qt6-svg|xdg-desktop-portal|ttf-font)\047\)$/ { next }
      { print }
    ' "$file")
    if [ -n "$bad" ]; then
      echo "unexpected namcap output for package:" >&2
      printf '%s\n' "$bad" >&2
      return 1
    fi
    return 0
    ;;
  *)
    echo "unknown check kind: $kind" >&2
    return 2
    ;;
  esac
}

if [ "${1:-}" = --check-output ]; then
  [ $# -eq 3 ] || usage
  check_output "$2" "$3"
  exit
fi

local_mode=0
if [ "${1:-}" = --local ]; then
  local_mode=1
  shift
fi

[ $# -ge 1 ] || usage

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

run_namcap() {
  target=$1 out=$2
  if [ "$local_mode" -eq 1 ]; then
    namcap "$target" > "$out" 2>&1
  else
    dir=$(dirname "$target")
    base=$(basename "$target")
    # Pass the target path via $1, never interpolated into the shell string.
    # shellcheck disable=SC2016
    docker run --rm --pull=never \
      --mount "type=bind,src=$dir,dst=/target,readonly" \
      totaldrop-build-arch sh -ec 'namcap "$1"' sh "/target/$base" > "$out" 2>&1
  fi
}

failed=0
for arg in "$@"; do
  [ -f "$arg" ] || { echo "not a file: $arg" >&2; exit 2; }
  target=$(realpath "$arg")
  base=$(basename "$target")
  case $base in
  PKGBUILD) kind=pkgbuild ;;
  *.pkg.tar.zst) kind=pkg ;;
  *) echo "expected PKGBUILD or *.pkg.tar.zst, got: $arg" >&2; exit 2 ;;
  esac
  out="$tmp/namcap.out"
  if ! run_namcap "$target" "$out"; then
    echo "--- $base" >&2
    cat "$out" >&2
    echo "namcap failed to run on $arg" >&2
    failed=1
    continue
  fi
  if check_output "$kind" "$out"; then
    echo "namcap ok: $arg"
  else
    failed=1
  fi
done

exit "$failed"
