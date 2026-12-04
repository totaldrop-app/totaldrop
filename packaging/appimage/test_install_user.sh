#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Unit tests for packaging/appimage/install-user.sh and uninstall-user.sh.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Exercise spaces, percent, dollar, and equals characters in the bundle path.
bundle="$tmp/TotalDrop 100% \$test=1"
mkdir -p \
  "$bundle/usr/share/applications" \
  "$bundle/usr/share/icons/hicolor/scalable/apps" \
  "$bundle/usr/share/icons/hicolor/symbolic/apps" \
  "$bundle/usr/share/kio/servicemenus" \
  "$bundle/usr/share/nemo/actions" \
  "$bundle/usr/share/nautilus-python/extensions"

cp "$root/packaging/appimage/AppRun" "$bundle/AppRun"
ln -s AppRun "$bundle/totaldrop"
cp "$root/packaging/appimage/install-user.sh" "$bundle/install-user.sh"
cp "$root/packaging/appimage/uninstall-user.sh" "$bundle/uninstall-user.sh"
chmod +x "$bundle/AppRun" "$bundle/install-user.sh" "$bundle/uninstall-user.sh"

cp "$root/packaging/linux/app.totaldrop.TotalDrop.desktop" \
  "$bundle/usr/share/applications/app.totaldrop.TotalDrop.desktop"
cp "$root/packaging/linux/app.totaldrop.TotalDrop.svg" \
  "$bundle/usr/share/icons/hicolor/scalable/apps/app.totaldrop.TotalDrop.svg"
cp "$root/packaging/linux/app.totaldrop.TotalDrop-symbolic.svg" \
  "$bundle/usr/share/icons/hicolor/symbolic/apps/app.totaldrop.TotalDrop-symbolic.svg"
cp "$root/packaging/linux/file-managers/app.totaldrop.TotalDrop.send.desktop" \
  "$bundle/usr/share/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop"
cp "$root/packaging/linux/file-managers/app.totaldrop.TotalDrop.nemo_action" \
  "$bundle/usr/share/nemo/actions/app.totaldrop.TotalDrop.nemo_action"
cp "$root/packaging/linux/file-managers/totaldrop_nautilus.py" \
  "$bundle/usr/share/nautilus-python/extensions/totaldrop_nautilus.py"

data_home="$tmp/xdg-data"
bin_home="$tmp/bin"
desktop="$data_home/applications/app.totaldrop.TotalDrop.desktop"
svg_scalable="$data_home/icons/hicolor/scalable/apps/app.totaldrop.TotalDrop.svg"
svg_symbolic="$data_home/icons/hicolor/symbolic/apps/app.totaldrop.TotalDrop-symbolic.svg"
kio="$data_home/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop"
nemo="$data_home/nemo/actions/app.totaldrop.TotalDrop.nemo_action"
nautilus="$data_home/nautilus-python/extensions/totaldrop_nautilus.py"

# 1. Pre-seed symlinks-to-regular-files at all 6 non-bin destinations;
# install-user.sh must atomically replace every symlink with a 0644 regular
# file and leave every sentinel untouched.
mkdir -p \
  "$data_home/applications" \
  "$data_home/icons/hicolor/scalable/apps" \
  "$data_home/icons/hicolor/symbolic/apps" \
  "$data_home/kio/servicemenus" \
  "$data_home/nemo/actions" \
  "$data_home/nautilus-python/extensions" \
  "$tmp/sentinels-file"

idx=0
for dst in "$desktop" "$svg_scalable" "$svg_symbolic" "$kio" "$nemo" "$nautilus"; do
  idx=$((idx + 1))
  printf 'DO-NOT-CLOBBER-FILE-%s\n' "$idx" > "$tmp/sentinels-file/s$idx"
  ln -s "$tmp/sentinels-file/s$idx" "$dst"
done

XDG_DATA_HOME="$data_home" TOTALDROP_BIN_DIR="$bin_home" \
  "$bundle/install-user.sh" >/dev/null

idx=0
for dst in "$desktop" "$svg_scalable" "$svg_symbolic" "$kio" "$nemo" "$nautilus"; do
  idx=$((idx + 1))
  [ -f "$dst" ] && [ ! -L "$dst" ]
  [ "$(stat -c '%a' "$dst")" = "644" ]
  [ "$(cat "$tmp/sentinels-file/s$idx")" = "DO-NOT-CLOBBER-FILE-$idx" ]
done

# 2. Pre-seed symlinks-to-DIRECTORIES (each containing a same-named sentinel
# file) at all 6 non-bin destinations; install-user.sh must replace every
# symlink with a 0644 regular file without writing into or clobbering any
# victim directory.
symdir_xdg="$tmp/xdg-symdir"
symdir_bin="$tmp/bin-symdir"
mkdir -p \
  "$symdir_xdg/applications" \
  "$symdir_xdg/icons/hicolor/scalable/apps" \
  "$symdir_xdg/icons/hicolor/symbolic/apps" \
  "$symdir_xdg/kio/servicemenus" \
  "$symdir_xdg/nemo/actions" \
  "$symdir_xdg/nautilus-python/extensions"

idx=0
for rel in \
  "applications/app.totaldrop.TotalDrop.desktop" \
  "icons/hicolor/scalable/apps/app.totaldrop.TotalDrop.svg" \
  "icons/hicolor/symbolic/apps/app.totaldrop.TotalDrop-symbolic.svg" \
  "kio/servicemenus/app.totaldrop.TotalDrop.send.desktop" \
  "nemo/actions/app.totaldrop.TotalDrop.nemo_action" \
  "nautilus-python/extensions/totaldrop_nautilus.py"; do
  idx=$((idx + 1))
  vdir="$tmp/victim-dir-$idx"
  base=$(basename -- "$rel")
  mkdir -p "$vdir"
  printf 'DO-NOT-CLOBBER-DIR-%s\n' "$idx" > "$vdir/$base"
  ln -s "$vdir" "$symdir_xdg/$rel"
done

XDG_DATA_HOME="$symdir_xdg" TOTALDROP_BIN_DIR="$symdir_bin" \
  "$bundle/install-user.sh" >/dev/null

idx=0
for rel in \
  "applications/app.totaldrop.TotalDrop.desktop" \
  "icons/hicolor/scalable/apps/app.totaldrop.TotalDrop.svg" \
  "icons/hicolor/symbolic/apps/app.totaldrop.TotalDrop-symbolic.svg" \
  "kio/servicemenus/app.totaldrop.TotalDrop.send.desktop" \
  "nemo/actions/app.totaldrop.TotalDrop.nemo_action" \
  "nautilus-python/extensions/totaldrop_nautilus.py"; do
  idx=$((idx + 1))
  dst="$symdir_xdg/$rel"
  vdir="$tmp/victim-dir-$idx"
  base=$(basename -- "$rel")
  [ -f "$dst" ] && [ ! -L "$dst" ]
  [ "$(stat -c '%a' "$dst")" = "644" ]
  [ "$(cat "$vdir/$base")" = "DO-NOT-CLOBBER-DIR-$idx" ]
  [ "$(ls -A "$vdir")" = "$base" ]
done
[ -z "$(find "$symdir_xdg" -name '.totaldrop.*')" ]

# 3. Pre-existing real directory at a destination must fail non-zero and leak
# zero .totaldrop.* temp files.
realdir_xdg="$tmp/xdg-realdir"
realdir_bin="$tmp/bin-realdir"
mkdir -p "$realdir_xdg/applications/app.totaldrop.TotalDrop.desktop"
if XDG_DATA_HOME="$realdir_xdg" TOTALDROP_BIN_DIR="$realdir_bin" \
  "$bundle/install-user.sh" >/dev/null 2>&1; then
  echo "FAIL install-user.sh succeeded over real directory destination" >&2
  exit 1
fi
[ -z "$(find "$realdir_xdg" -name '.totaldrop.*')" ]

# Pre-existing real directory at a bin symlink destination must also fail.
realbin_xdg="$tmp/xdg-realbin"
realbin_bin="$tmp/bin-realbin"
mkdir -p "$realbin_bin/totaldrop-desktop"
if XDG_DATA_HOME="$realbin_xdg" TOTALDROP_BIN_DIR="$realbin_bin" \
  "$bundle/install-user.sh" >/dev/null 2>&1; then
  echo "FAIL install-user.sh succeeded over real directory in BIN_HOME" >&2
  exit 1
fi

# 4. Verify idempotent re-run succeeds without leaving temp files behind.
XDG_DATA_HOME="$data_home" TOTALDROP_BIN_DIR="$bin_home" \
  "$bundle/install-user.sh" >/dev/null
[ -z "$(find "$data_home" -name '.totaldrop.*')" ]

# Verify symlinks and installed files exist with 0644 permissions.
[ -L "$bin_home/totaldrop-desktop" ]
[ -L "$bin_home/totaldrop" ]
[ "$(readlink "$bin_home/totaldrop-desktop")" = "$bundle/AppRun" ]
[ "$(readlink "$bin_home/totaldrop")" = "$bundle/totaldrop" ]

# Verify Exec lines were rewritten with proper FreeDesktop escaping (% -> %%, $ -> \\$).
want_exec="Exec=\"$tmp/TotalDrop 100%% \\\\\$test=1/AppRun\""
grep -qF "$want_exec %U" "$desktop"
grep -qF "$want_exec --screen=send" "$desktop"
grep -qF "$want_exec --screen=clipboard" "$desktop"
grep -qF "$want_exec --screen=receive" "$desktop"
grep -qF "$want_exec %U" "$kio"
grep -qF "$want_exec %U" "$nemo"

# Verify Nemo Dependencies=totaldrop-desktop; was rewritten to the bundle AppRun path.
grep -qxF "Dependencies=$bundle/AppRun;" "$nemo"
! grep -qxF "Dependencies=totaldrop-desktop;" "$nemo"

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "$desktop"
fi

# 5. Also verify GKeyFile escaping for ';' and '\' in Nemo Dependencies=.
semi_bundle="$tmp/semi;dir\\sub"
cp -R "$bundle" "$semi_bundle"
XDG_DATA_HOME="$tmp/xdg-semi" TOTALDROP_BIN_DIR="$tmp/bin-semi" \
  "$semi_bundle/install-user.sh" >/dev/null
semi_nemo="$tmp/xdg-semi/nemo/actions/app.totaldrop.TotalDrop.nemo_action"
grep -qxF "Dependencies=$tmp/semi\\;dir\\\\sub/AppRun;" "$semi_nemo"
! grep -qxF "Dependencies=totaldrop-desktop;" "$semi_nemo"

# 6. Verify leading-dash XDG_DATA_HOME="-xdg" and TOTALDROP_BIN_DIR="-bin"
# work cleanly for BOTH install-user.sh and uninstall-user.sh.
dash_work="$tmp/dash-work"
mkdir -p "$dash_work"
(
  cd "$dash_work"
  XDG_DATA_HOME="-xdg" TOTALDROP_BIN_DIR="-bin" "$bundle/install-user.sh" >/dev/null
  [ -L "./-bin/totaldrop-desktop" ]
  [ -L "./-bin/totaldrop" ]
  [ -f "./-xdg/applications/app.totaldrop.TotalDrop.desktop" ]
  [ -f "./-xdg/icons/hicolor/scalable/apps/app.totaldrop.TotalDrop.svg" ]
  [ -f "./-xdg/icons/hicolor/symbolic/apps/app.totaldrop.TotalDrop-symbolic.svg" ]
  [ -f "./-xdg/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop" ]
  [ -f "./-xdg/nemo/actions/app.totaldrop.TotalDrop.nemo_action" ]
  [ -f "./-xdg/nautilus-python/extensions/totaldrop_nautilus.py" ]
  XDG_DATA_HOME="-xdg" TOTALDROP_BIN_DIR="-bin" "$bundle/uninstall-user.sh" >/dev/null
  for p in \
    "./-bin/totaldrop-desktop" \
    "./-bin/totaldrop" \
    "./-xdg/applications/app.totaldrop.TotalDrop.desktop" \
    "./-xdg/icons/hicolor/scalable/apps/app.totaldrop.TotalDrop.svg" \
    "./-xdg/icons/hicolor/symbolic/apps/app.totaldrop.TotalDrop-symbolic.svg" \
    "./-xdg/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop" \
    "./-xdg/nemo/actions/app.totaldrop.TotalDrop.nemo_action" \
    "./-xdg/nautilus-python/extensions/totaldrop_nautilus.py"; do
    [ ! -e "$p" ] && [ ! -L "$p" ]
  done
)

# 7. Trailing newline in bundle path — both directly and via a clean symlink
# pointing to the trailing-newline directory (even when a sibling directory
# without the trailing newline exists) — must exit non-zero, install nothing,
# and never let AppRun execute the sibling directory.
nl='
'
trail_dir="$tmp/trail$nl"
trail_sibling="$tmp/trail"
trail_sym="$tmp/sym_to_trail"
cp -R "$bundle" "$trail_dir"
cp -R "$bundle" "$trail_sibling"
ln -s "trail$nl" "$trail_sym"
mkdir -p "$trail_sibling/usr/bin"
cat > "$trail_sibling/usr/bin/totaldrop-desktop" <<EOF
#!/bin/sh
: > "$tmp/sibling-hijacked"
exit 0
EOF
chmod +x "$trail_sibling/usr/bin/totaldrop-desktop"
if XDG_DATA_HOME="$tmp/xdg-trail" TOTALDROP_BIN_DIR="$tmp/bin-trail" \
  "$trail_dir/install-user.sh" >/dev/null 2>&1; then
  echo "FAIL install-user.sh accepted trailing newline in bundle path" >&2
  exit 1
fi
[ ! -e "$tmp/xdg-trail" ]
[ ! -e "$tmp/bin-trail" ]
if XDG_DATA_HOME="$tmp/xdg-trail-sym" TOTALDROP_BIN_DIR="$tmp/bin-trail-sym" \
  "$trail_sym/install-user.sh" >/dev/null 2>&1; then
  echo "FAIL install-user.sh accepted symlink to trailing-newline bundle path" >&2
  exit 1
fi
[ ! -e "$tmp/xdg-trail-sym" ]
[ ! -e "$tmp/bin-trail-sym" ]
if "$trail_sym/AppRun" --version >/dev/null 2>&1; then
  echo "FAIL AppRun accepted symlink to trailing-newline bundle path" >&2
  exit 1
fi
if "$trail_dir/AppRun" --version >/dev/null 2>&1; then
  echo "FAIL AppRun accepted trailing-newline bundle path" >&2
  exit 1
fi
[ ! -e "$tmp/sibling-hijacked" ]

# 7b. A ':' in the bundle path must never reach Qt's ':'-split path lists
# (fast path relies on the bundled qt.conf instead), and the ld.so
# compatibility fallback must refuse ':' or ';' paths, since --library-path
# cannot escape either separator.
mk_fake_bundle() {
  mkdir -p "$1/usr/bin" "$1/usr/lib-compat"
  cp "$root/packaging/appimage/AppRun" "$1/AppRun"
  cat > "$1/usr/bin/totaldrop-desktop" <<EOF
#!/bin/sh
if [ -n "\${LD_BIND_NOW:-}" ] && [ "$2" = fallback ]; then exit 1; fi
printf '%s|%s|%s\n' "\${QT_PLUGIN_PATH-unset}" "\${QML_IMPORT_PATH-unset}" "\${QML2_IMPORT_PATH-unset}" > "$3"
exit 0
EOF
  cat > "$1/usr/lib-compat/ld-linux-x86-64.so.2" <<EOF
#!/bin/sh
: > "$3.loader"
exit 0
EOF
  chmod +x "$1/AppRun" "$1/usr/bin/totaldrop-desktop" "$1/usr/lib-compat/ld-linux-x86-64.so.2"
}
mk_fake_bundle "$tmp/plain/td" fast "$tmp/qt-plain"
QT_PLUGIN_PATH=/hostile QML_IMPORT_PATH=/hostile QML2_IMPORT_PATH=/hostile \
  "$tmp/plain/td/AppRun" >/dev/null
qml_plain="$tmp/plain/td/usr/lib/qt6/qml"
[ "$(cat "$tmp/qt-plain")" = "$tmp/plain/td/usr/lib/qt6/plugins|$qml_plain|$qml_plain" ]
mk_fake_bundle "$tmp/colon:dir/td" fast "$tmp/qt-colon"
QT_PLUGIN_PATH=/hostile QML_IMPORT_PATH=/hostile QML2_IMPORT_PATH=/hostile \
  "$tmp/colon:dir/td/AppRun" >/dev/null
[ "$(cat "$tmp/qt-colon")" = "unset|unset|unset" ]
mk_fake_bundle "$tmp/fb-plain/td" fallback "$tmp/fb-plain-out"
"$tmp/fb-plain/td/AppRun" >/dev/null
[ -e "$tmp/fb-plain-out.loader" ]
for sep_dir in "colon:fb" "semi;fb" "semi;;fb" "colon::fb"; do
  mk_fake_bundle "$tmp/$sep_dir/td" fallback "$tmp/fb-out"
  if "$tmp/$sep_dir/td/AppRun" >/dev/null 2>&1; then
    echo "FAIL AppRun fallback accepted bundle path $sep_dir" >&2
    exit 1
  fi
  [ ! -e "$tmp/fb-out.loader" ]
done

# 8. Verify uninstall removes every installed file and symlink cleanly.
XDG_DATA_HOME="$data_home" TOTALDROP_BIN_DIR="$bin_home" \
  "$bundle/uninstall-user.sh" >/dev/null

for p in \
  "$bin_home/totaldrop-desktop" \
  "$bin_home/totaldrop" \
  "$desktop" \
  "$svg_scalable" \
  "$svg_symbolic" \
  "$kio" \
  "$nemo" \
  "$nautilus"; do
  [ ! -e "$p" ] && [ ! -L "$p" ]
done

echo "install-user.sh tests ok"
