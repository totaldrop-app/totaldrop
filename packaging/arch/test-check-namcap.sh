#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Tests for packaging/arch/check-namcap.sh (#34).
#
#   dash packaging/arch/test-check-namcap.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
check=$here/check-namcap.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0

# expect pass|fail NAME KIND CONTENT [EXPECTED_ERR_SUBSTR]
expect() {
  want=$1 name=$2 kind=$3 content=$4 msg=${5:-}
  printf '%s' "$content" > "$tmp/out.txt"
  if sh "$check" --check-output "$kind" "$tmp/out.txt" > "$tmp/res" 2>&1; then
    got=pass
  else
    got=fail
  fi
  if [ "$got" = "$want" ] && { [ -z "$msg" ] || grep -qF -- "$msg" "$tmp/res"; }; then
    echo "ok   $name"
  else
    echo "FAIL $name: wanted $want${msg:+ with \"$msg\"}, got $got"
    sed 's/^/     /' "$tmp/res"
    failed=1
  fi
}

# PKGBUILD checks: must be completely clean.
expect pass "empty PKGBUILD output" pkgbuild ""
expect pass "whitespace-only PKGBUILD output" pkgbuild "
"
expect fail "PKGBUILD hardcoded arch warning" pkgbuild \
  "PKGBUILD (totaldrop-bin) W: Reference to x86_64 should be changed to \$CARCH
" "Reference to x86_64"
expect fail "PKGBUILD missing checksum error" pkgbuild \
  "PKGBUILD (totaldrop) E: Missing checksums
" "Missing checksums"
expect fail "PKGBUILD unexpected crash output" pkgbuild \
  "Traceback (most recent call last):
" "Traceback"

# Package checks: exact allowlisted output from totaldrop and totaldrop-bin.
clean_pkg="totaldrop W: Referenced python module 'gi.repository.GLib' is an uninstalled dependency (needed in files ['usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
totaldrop W: Referenced python module 'gi.repository.Nautilus' is an uninstalled dependency (needed in files ['usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
totaldrop W: Referenced python module 'gi.repository.Gio' is an uninstalled dependency (needed in files ['usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
totaldrop W: Referenced python module 'gi.repository.Gdk' is an uninstalled dependency (needed in files ['usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
totaldrop W: Referenced python module 'gi.repository.GObject' is an uninstalled dependency (needed in files ['usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
totaldrop W: Referenced python module 'gi' is an uninstalled dependency (needed in files ['usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
totaldrop W: Referenced QML module 'app.totaldrop' is an uninstalled dependency (needed in files ['usr/bin/totaldrop-desktop'])
totaldrop E: Dependency python detected and not included (python modules ['sys'] needed in files ['usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
totaldrop W: Dependency glib2 detected and implicitly satisfied (python modules ['gi.repository.GObject', 'gi.repository.GLib', 'gi.repository.Gio'] needed in files ['usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
totaldrop W: Dependency included, but may not be needed ('qt6-wayland')
totaldrop W: Dependency included, but may not be needed ('qt6-svg')
totaldrop W: Dependency included, but may not be needed ('xdg-desktop-portal')
totaldrop W: Dependency included, but may not be needed ('ttf-font')
"
clean_bin=$(printf '%s' "$clean_pkg" | sed 's/^totaldrop /totaldrop-bin /')

expect pass "empty package output" pkg ""
expect pass "allowlisted totaldrop package output" pkg "$clean_pkg"
expect pass "allowlisted totaldrop-bin package output" pkg "$clean_bin"
expect pass "reordered glib2 GI module list" pkg \
  "totaldrop W: Dependency glib2 detected and implicitly satisfied (python modules ['gi.repository.Gio', 'gi.repository.GObject', 'gi.repository.GLib'] needed in files ['usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
"
expect pass "combined Nautilus and Caja extension allowlist" pkg \
  "totaldrop W: Referenced python module 'gi.repository.Caja' is an uninstalled dependency (needed in files ['usr/share/caja-python/extensions/totaldrop_caja.py'])
totaldrop W: Referenced python module 'gi' is an uninstalled dependency (needed in files ['usr/share/caja-python/extensions/totaldrop_caja.py', 'usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
totaldrop E: Dependency python detected and not included (python modules ['sys'] needed in files ['usr/share/caja-python/extensions/totaldrop_caja.py', 'usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
totaldrop W: Dependency glib2 detected and implicitly satisfied (python modules ['gi.repository.GLib', 'gi.repository.GObject', 'gi.repository.Gio'] needed in files ['usr/share/caja-python/extensions/totaldrop_caja.py', 'usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
"

# Real issues MUST fail.
expect fail "unused legacy gcc-libs warning" pkg \
  "totaldrop W: Dependency included, but may not be needed ('gcc-libs')
" "gcc-libs"
expect fail "implicitly satisfied libgcc warning" pkg \
  "totaldrop W: Dependency libgcc detected and implicitly satisfied (libraries ['usr/lib/libgcc_s.so.1'] needed in files ['usr/bin/totaldrop-desktop'])
" "libgcc"
expect fail "missing ELF dependency error" pkg \
  "totaldrop E: Dependency libxcb detected and not included (libraries ['usr/lib/libxcb.so.1'] needed in files ['usr/bin/totaldrop-desktop'])
" "libxcb"
expect fail "python dependency from another file" pkg \
  "totaldrop E: Dependency python detected and not included (python modules ['sys'] needed in files ['usr/bin/totaldrop'])
" "usr/bin/totaldrop"
expect fail "unexpected python module in Nautilus extension" pkg \
  "totaldrop W: Referenced python module 'requests' is an uninstalled dependency (needed in files ['usr/share/nautilus-python/extensions/totaldrop_nautilus.py'])
" "requests"
expect fail "unexpected QML module" pkg \
  "totaldrop W: Referenced QML module 'QtQuick.Dialogs' is an uninstalled dependency (needed in files ['usr/bin/totaldrop-desktop'])
" "QtQuick.Dialogs"
expect fail "unstripped ELF error" pkg \
  "totaldrop E: ELF file ('usr/bin/totaldrop') is unstripped
" "unstripped"
expect fail "missing license file error" pkg \
  "totaldrop E: Missing custom license directory (usr/share/licenses/totaldrop)
" "Missing custom license"
expect fail "unrelated package prefix rejected" pkg \
  "other W: Dependency included, but may not be needed ('qt6-svg')
" "other W:"

# Bad CLI invocations fail cleanly.
if sh "$check" > "$tmp/res" 2>&1; then
  echo "FAIL no arguments passed"; failed=1
else
  echo "ok   no arguments rejected"
fi
if sh "$check" --check-output bogus "$tmp/out.txt" > "$tmp/res" 2>&1; then
  echo "FAIL unknown kind passed"; failed=1
else
  echo "ok   unknown kind rejected"
fi
if sh "$check" --check-output pkg "$tmp/missing" > "$tmp/res" 2>&1; then
  echo "FAIL missing file passed"; failed=1
else
  echo "ok   missing file rejected"
fi

exit "$failed"
