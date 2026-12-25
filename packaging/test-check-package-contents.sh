#!/bin/sh
# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Tests for check-package-contents.sh: the check on package listings and
# dependency fields written the way each distribution's tools print them.
#
#   packaging/test-check-package-contents.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
check=$here/check-package-contents.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0

# expect pass|fail NAME FORMAT FILES DEPS
expect() {
  want=$1 name=$2
  shift 2
  printf '%s\n' "$2" > "$tmp/files"
  printf '%s\n' "$3" > "$tmp/deps"
  if sh "$check" --check "$1" "$tmp/files" "$tmp/deps" > "$tmp/out" 2>&1; then got=pass; else got=fail; fi
  if [ "$got" = "$want" ]; then
    echo "ok   $name"
  else
    echo "FAIL $name: wanted $want, got $got"; sed 's/^/     /' "$tmp/out"; failed=1
  fi
}

# As dpkg-deb --fsys-tarfile | tar -t, rpm -qlp and bsdtar -tf print them.
deb_files='./
./usr/bin/totaldrop
./usr/share/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop
./usr/share/nemo/actions/app.totaldrop.TotalDrop.nemo_action
./usr/share/nautilus-python/extensions/totaldrop_nautilus.py
./usr/share/Thunar/sendto/app.totaldrop.TotalDrop.thunar-sendto.desktop
./usr/share/file-manager/actions/app.totaldrop.TotalDrop.pcmanfm-action.desktop
./usr/share/contractor/app.totaldrop.TotalDrop.contract
./usr/share/caja-python/extensions/totaldrop_caja.py'
rpm_files=$(printf '%s\n' "$deb_files" | sed -n 's,^\./usr,/usr,p')
arch_files='.BUILDINFO
.MTREE
.PKGINFO
usr/
usr/bin/totaldrop
usr/share/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop
usr/share/nemo/actions/app.totaldrop.TotalDrop.nemo_action
usr/share/nautilus-python/extensions/totaldrop_nautilus.py
usr/share/Thunar/sendto/app.totaldrop.TotalDrop.thunar-sendto.desktop
usr/share/file-manager/actions/app.totaldrop.TotalDrop.pcmanfm-action.desktop
usr/share/contractor/app.totaldrop.TotalDrop.contract
usr/share/caja-python/extensions/totaldrop_caja.py'
alpine_files='.SIGN.RSA.totaldrop-ephemeral.rsa.pub
.PKGINFO
usr/
usr/bin/totaldrop
usr/share/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop
usr/share/nemo/actions/app.totaldrop.TotalDrop.nemo_action
usr/share/nautilus-python/extensions/totaldrop_nautilus.py
usr/share/Thunar/sendto/app.totaldrop.TotalDrop.thunar-sendto.desktop
usr/share/file-manager/actions/app.totaldrop.TotalDrop.pcmanfm-action.desktop
usr/share/contractor/app.totaldrop.TotalDrop.contract
usr/share/caja-python/extensions/totaldrop_caja.py'

deb_deps='Depends: libc6 (>= 2.38), qt6-base-dev (>= 6.8) | libqt6core6t64, hicolor-icon-theme
Recommends: xdg-desktop-portal-gtk | xdg-desktop-portal-kde, fonts-noto-core
Suggests: fonts-noto-cjk, qml6-module-org-kde-desktop, python3-nautilus, python3-caja'
rpm_deps='depends: libc.so.6()(64bit)
depends: qt6-qtbase >= 6.8
recommends: (kf6-qqc2-desktop-style if plasma-workspace)
recommends: (nautilus-python if nautilus)
recommends: (python3-caja if caja)
suggests: google-noto-sans-cjk-fonts'
arch_deps='depend: qt6-base
depend: qt6-declarative
optdepend: qqc2-desktop-style: Breeze controls under KDE Plasma
optdepend: nautilus-python: "Send with TotalDrop" in the Nautilus menu
optdepend: python-caja: "Send with TotalDrop" in the Caja menu'
alpine_deps='depend: qt6-qtbase
depend: qt6-qtdeclarative
depend: so:libQt6Core.so.6
depend: so:libc.musl-x86_64.so.1'

# Each format as it is built today.
expect pass "deb as built" deb "$deb_files" "$deb_deps"
expect pass "rpm as built" rpm "$rpm_files" "$rpm_deps"
expect pass "arch as built" arch "$arch_files" "$arch_deps"
expect pass "alpine as built" alpine "$alpine_files" "$alpine_deps"

# A menu dropped from the package.
for m in kio/servicemenus/app.totaldrop.TotalDrop.send.desktop \
  nemo/actions/app.totaldrop.TotalDrop.nemo_action \
  nautilus-python/extensions/totaldrop_nautilus.py \
  Thunar/sendto/app.totaldrop.TotalDrop.thunar-sendto.desktop \
  file-manager/actions/app.totaldrop.TotalDrop.pcmanfm-action.desktop \
  contractor/app.totaldrop.TotalDrop.contract \
  caja-python/extensions/totaldrop_caja.py; do
  expect fail "deb without $m" deb "$(printf '%s\n' "$deb_files" | grep -vF "$m")" "$deb_deps"
  expect fail "rpm without $m" rpm "$(printf '%s\n' "$rpm_files" | grep -vF "$m")" "$rpm_deps"
  expect fail "arch without $m" arch "$(printf '%s\n' "$arch_files" | grep -vF "$m")" "$arch_deps"
  expect fail "alpine without $m" alpine "$(printf '%s\n' "$alpine_files" | grep -vF "$m")" "$alpine_deps"
done
# A menu only in a folder of the same name somewhere else.
expect fail "menu in the wrong folder" rpm \
  "$(printf '%s\n' "$rpm_files" | sed 's,/usr/share/nemo/,/usr/lib/nemo/,')" "$rpm_deps"

# The bindings no longer suggested.
expect fail "deb without python3-nautilus suggestion" deb "$deb_files" \
  "$(printf '%s\n' "$deb_deps" | sed 's/python3-nautilus, //')"
expect fail "deb without python3-caja suggestion" deb "$deb_files" \
  "$(printf '%s\n' "$deb_deps" | sed 's/, python3-caja//')"
expect fail "rpm without nautilus-python suggestion" rpm "$rpm_files" \
  "$(printf '%s\n' "$rpm_deps" | grep -v nautilus-python)"
expect fail "rpm without python3-caja suggestion" rpm "$rpm_files" \
  "$(printf '%s\n' "$rpm_deps" | grep -v python3-caja)"
expect fail "arch without nautilus-python suggestion" arch "$arch_files" \
  "$(printf '%s\n' "$arch_deps" | grep -v nautilus-python)"
expect fail "arch without python-caja suggestion" arch "$arch_files" \
  "$(printf '%s\n' "$arch_deps" | grep -v python-caja)"
# A longer name that only starts with the bindings' name is not them.
expect fail "deb suggests only a longer name" deb "$deb_files" \
  "$(printf '%s\n' "$deb_deps" | sed 's/python3-nautilus/python3-nautilus-extra/')"
expect fail "rpm recommends only a longer name" rpm "$rpm_files" \
  "$(printf '%s\n' "$rpm_deps" | sed 's/(nautilus-python if/(nautilus-python3 if/')"

# The bindings required: Dolphin, Thunar, and PCManFM users would have to
# install Nautilus's or Caja's Python bindings.
expect fail "deb depends on python3-nautilus" deb "$deb_files" \
  "$(printf '%s\n' "$deb_deps" | sed 's/^Depends: /Depends: python3-nautilus, /')"
expect fail "deb depends on python3-caja" deb "$deb_files" \
  "$(printf '%s\n' "$deb_deps" | sed 's/^Depends: /Depends: python3-caja, /')"
expect fail "rpm requires nautilus-python" rpm "$rpm_files" \
  "$(printf '%s\ndepends: nautilus-python\n' "$rpm_deps")"
expect fail "rpm requires python3-caja" rpm "$rpm_files" \
  "$(printf '%s\ndepends: python3-caja\n' "$rpm_deps")"
expect fail "arch depends on nautilus-python" arch "$arch_files" \
  "$(printf '%s\ndepend: nautilus-python\n' "$arch_deps")"
expect fail "arch depends on python-caja" arch "$arch_files" \
  "$(printf '%s\ndepend: python-caja\n' "$arch_deps")"
expect fail "alpine depends on nautilus-python" alpine "$alpine_files" \
  "$(printf '%s\ndepend: nautilus-python\n' "$alpine_deps")"
expect fail "alpine depends on python3-nautilus" alpine "$alpine_files" \
  "$(printf '%s\ndepend: python3-nautilus\n' "$alpine_deps")"
expect fail "alpine depends on python-caja" alpine "$alpine_files" \
  "$(printf '%s\ndepend: python-caja\n' "$alpine_deps")"
expect fail "alpine depends on python3-caja" alpine "$alpine_files" \
  "$(printf '%s\ndepend: python3-caja\n' "$alpine_deps")"

# No hard dependency read: the fields were not read at all, and the
# "required" check would pass on nothing.
expect fail "deb with no Depends read" deb "$deb_files" \
  "$(printf '%s\n' "$deb_deps" | grep -v '^Depends:')"
expect fail "rpm with no requires read" rpm "$rpm_files" \
  "$(printf '%s\n' "$rpm_deps" | grep -v '^depends:')"
expect fail "arch with no depend read" arch "$arch_files" \
  "$(printf '%s\n' "$arch_deps" | grep -v '^depend:')"
expect fail "alpine with no depend read" alpine "$alpine_files" \
  "$(printf '%s\n' "$alpine_deps" | grep -v '^depend:')"

# The Flatpak: its files/ folder is /app, and the menus must not be in it.
flatpak_files='./bin/totaldrop
./share/applications/app.totaldrop.TotalDrop.desktop
./share/metainfo/app.totaldrop.TotalDrop.metainfo.xml'
expect pass "flatpak as built" flatpak "$flatpak_files" ""
expect fail "flatpak with a service menu" flatpak \
  "$(printf '%s\n./share/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop\n' "$flatpak_files")" ""
expect fail "flatpak with the Nautilus extension" flatpak \
  "$(printf '%s\n./share/nautilus-python/extensions/totaldrop_nautilus.py\n' "$flatpak_files")" ""
expect fail "flatpak with Thunar sendto" flatpak \
  "$(printf '%s\n./share/Thunar/sendto/app.totaldrop.TotalDrop.thunar-sendto.desktop\n' "$flatpak_files")" ""
expect fail "flatpak with PCManFM action" flatpak \
  "$(printf '%s\n./share/file-manager/actions/app.totaldrop.TotalDrop.pcmanfm-action.desktop\n' "$flatpak_files")" ""
expect fail "flatpak with Contractor file" flatpak \
  "$(printf '%s\n./share/contractor/app.totaldrop.TotalDrop.contract\n' "$flatpak_files")" ""
expect fail "flatpak with Caja extension" flatpak \
  "$(printf '%s\n./share/caja-python/extensions/totaldrop_caja.py\n' "$flatpak_files")" ""

# --flatpak reads a real folder, and only TotalDrop's: an empty or wrong
# folder has no menus either, and must not pass.
mkdir -p "$tmp/app/bin" "$tmp/app/share/nemo/actions"
if sh "$check" --flatpak "$tmp/app" > /dev/null 2>&1; then
  echo "FAIL --flatpak on a folder without TotalDrop passed"; failed=1
else
  echo "ok   --flatpak on a folder without TotalDrop"
fi
: > "$tmp/app/bin/totaldrop-desktop"
chmod +x "$tmp/app/bin/totaldrop-desktop"
if sh "$check" --flatpak "$tmp/app" > /dev/null 2>&1; then
  echo "ok   --flatpak without menus"
else
  echo "FAIL --flatpak without menus"; failed=1
fi
: > "$tmp/app/share/nemo/actions/app.totaldrop.TotalDrop.nemo_action"
if sh "$check" --flatpak "$tmp/app" > /dev/null 2>&1; then
  echo "FAIL --flatpak with the Nemo action passed"; failed=1
else
  echo "ok   --flatpak with the Nemo action"
fi

# AppImage and portable desktop .tar.gz bundles (#761).
appimage_files='AppRun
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
usr/share/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop
usr/share/nemo/actions/app.totaldrop.TotalDrop.nemo_action
usr/share/nautilus-python/extensions/totaldrop_nautilus.py
usr/share/Thunar/sendto/app.totaldrop.TotalDrop.thunar-sendto.desktop
usr/share/file-manager/actions/app.totaldrop.TotalDrop.pcmanfm-action.desktop
usr/share/contractor/app.totaldrop.TotalDrop.contract
usr/share/caja-python/extensions/totaldrop_caja.py
usr/lib/libQt6Core.so.6
usr/lib/libQt6Qml.so.6
usr/lib/libQt6QuickControls2.so.6
usr/lib/qt6/plugins/platforms/libqxcb.so
usr/lib/qt6/plugins/platforms/libqwayland-generic.so
usr/lib/qt6/plugins/platformthemes/libqxdgdesktopportal.so
usr/lib/qt6/qml/QtQuick/Controls/Fusion/qmldir
usr/lib-compat/ld-linux-x86-64.so.2
usr/lib-compat/libc.so.6
usr/lib-compat/libstdc++.so.6
LICENSES/GPL-3.0-or-later.txt
LICENSES/MIT.txt
LICENSES/Apache-2.0.txt
LICENSING.md'
expect pass "appimage/portable as built" appimage "$appimage_files" ""
expect fail "appimage without AppRun" appimage \
  "$(printf '%s\n' "$appimage_files" | grep -v '^AppRun$')" ""
expect fail "appimage without bundled Qt6Core" appimage \
  "$(printf '%s\n' "$appimage_files" | grep -v '^usr/lib/libQt6Core.so.6$')" ""
expect fail "appimage without compat libc" appimage \
  "$(printf '%s\n' "$appimage_files" | grep -v '^usr/lib-compat/libc.so.6$')" ""
expect fail "appimage without compat dynamic linker" appimage \
  "$(printf '%s\n' "$appimage_files" | grep -v '^usr/lib-compat/ld-linux-x86-64.so.2$')" ""
expect fail "appimage with host libGL leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libGL.so.1\n' "$appimage_files")" ""
expect fail "appimage with host libGLdispatch leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libGLdispatch.so.0\n' "$appimage_files")" ""
expect fail "appimage with host libwayland-client leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libwayland-client.so.0\n' "$appimage_files")" ""
expect fail "appimage with libc leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libc.so.6\n' "$appimage_files")" ""
expect fail "appimage with libm leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libm.so.6\n' "$appimage_files")" ""
expect fail "appimage with libmvec leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libmvec.so.1\n' "$appimage_files")" ""
expect fail "appimage with libdbus-1 leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libdbus-1.so.3\n' "$appimage_files")" ""
expect fail "appimage with libresolv leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libresolv.so.2\n' "$appimage_files")" ""
expect fail "appimage with libX11-xcb leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libX11-xcb.so.1\n' "$appimage_files")" ""
expect fail "appimage with libxcb.so.1 leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libxcb.so.1\n' "$appimage_files")" ""
expect fail "appimage with libfontconfig leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libfontconfig.so.1\n' "$appimage_files")" ""
expect fail "appimage with libfreetype leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libfreetype.so.6\n' "$appimage_files")" ""
expect fail "appimage with libdrm_amdgpu leaked into usr/lib" appimage \
  "$(printf '%s\nusr/lib/libdrm_amdgpu.so.1\n' "$appimage_files")" ""
expect pass "appimage with bundled libxcb-cursor in usr/lib" appimage \
  "$(printf '%s\nusr/lib/libxcb-cursor.so.0\n' "$appimage_files")" ""
# Every COMPAT_SONAME_PATTERNS / HOST_ONLY_PATTERNS entry of bundle_runtime.py
# is refused in usr/lib/, while near-miss names stay allowed.
for leak in libanl.so.1 libutil.so.1 libXau.so.6 libXdmcp.so.6 libICE.so.6 \
            libSM.so.6 libexpat.so.1 libz.so.1 libuuid.so.1 libcap.so.2 \
            libsystemd.so.0 libudev.so.1 libnss_files.so.2 libasound.so.2 \
            libpipewire-0.3.so.0 libpulse.so.0 libpulse-simple.so.0 \
            libpulsecommon-16.1.so libGL.so libvulkan.so; do
  expect fail "appimage with $leak leaked into usr/lib" appimage \
    "$(printf '%s\nusr/lib/%s\n' "$appimage_files" "$leak")" ""
done
for ok in libzstd.so.1 libcap-ng.so.0 libSMtest.so.1; do
  expect pass "appimage with near-miss $ok in usr/lib" appimage \
    "$(printf '%s\nusr/lib/%s\n' "$appimage_files" "$ok")" ""
done

# The Snap: must ship binaries and desktop metadata, and must not ship
# host file-manager menus or the build-only Rust toolchain (opt/rust).
snap_files='squashfs-root/meta/gui/totaldrop.desktop
squashfs-root/meta/snap.yaml
squashfs-root/usr/bin/totaldrop
squashfs-root/usr/bin/totaldrop-desktop
squashfs-root/usr/share/metainfo/app.totaldrop.TotalDrop.metainfo.xml
squashfs-root/usr/share/icons/hicolor/scalable/apps/app.totaldrop.TotalDrop.svg
squashfs-root/usr/share/icons/hicolor/symbolic/apps/app.totaldrop.TotalDrop-symbolic.svg'
expect pass "snap as built" snap "$snap_files" ""
expect fail "snap without totaldrop-desktop" snap \
  "$(printf '%s\n' "$snap_files" | grep -vF '/usr/bin/totaldrop-desktop')" ""
expect fail "snap without totaldrop CLI" snap \
  "$(printf '%s\n' "$snap_files" | grep -vxF 'squashfs-root/usr/bin/totaldrop')" ""
expect fail "snap without exported desktop entry" snap \
  "$(printf '%s\n' "$snap_files" | grep -vF 'meta/gui/totaldrop.desktop')" ""
expect fail "snap with a KIO service menu" snap \
  "$(printf '%s\nsquashfs-root/usr/share/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop\n' "$snap_files")" ""
expect fail "snap with a Nemo action" snap \
  "$(printf '%s\nsquashfs-root/usr/share/nemo/actions/app.totaldrop.TotalDrop.nemo_action\n' "$snap_files")" ""
expect fail "snap with the Nautilus extension" snap \
  "$(printf '%s\nsquashfs-root/usr/share/nautilus-python/extensions/totaldrop_nautilus.py\n' "$snap_files")" ""
expect fail "snap with Thunar sendto" snap \
  "$(printf '%s\nsquashfs-root/usr/share/Thunar/sendto/app.totaldrop.TotalDrop.thunar-sendto.desktop\n' "$snap_files")" ""
expect fail "snap with PCManFM action" snap \
  "$(printf '%s\nsquashfs-root/usr/share/file-manager/actions/app.totaldrop.TotalDrop.pcmanfm-action.desktop\n' "$snap_files")" ""
expect fail "snap with Contractor file" snap \
  "$(printf '%s\nsquashfs-root/usr/share/contractor/app.totaldrop.TotalDrop.contract\n' "$snap_files")" ""
expect fail "snap with Caja extension" snap \
  "$(printf '%s\nsquashfs-root/usr/share/caja-python/extensions/totaldrop_caja.py\n' "$snap_files")" ""
expect fail "snap with leaked opt/rust toolchain" snap \
  "$(printf '%s\nsquashfs-root/opt/rust/bin/rustc\n' "$snap_files")" ""

# --snap reads a real file through unsquashfs -l. Stub unsquashfs on PATH.
mkdir -p "$tmp/stub-bin"
cat > "$tmp/stub-bin/unsquashfs" <<'STUB'
#!/bin/sh
set -eu
[ "${1:-}" = "-l" ] || exit 2
case "${2:-}" in
  -*) echo "unsquashfs: invalid option '$2'" >&2; exit 1 ;;
esac
[ "${STUB_UNSQUASHFS_FAIL:-0}" = "0" ] || exit 1
cat "$2"
STUB
chmod +x "$tmp/stub-bin/unsquashfs"

printf 'Parallel unsquashfs: Using 2 processors\n10 inodes\n\nsquashfs-root\n%s\n' \
  "$snap_files" > "$tmp/good.snap"
if PATH="$tmp/stub-bin:$PATH" sh "$check" --snap "$tmp/good.snap" > /dev/null 2>&1; then
  echo "ok   --snap valid archive"
else
  echo "FAIL --snap valid archive"; failed=1
fi
cp "$tmp/good.snap" "$tmp/-leading-dash.snap"
if (cd "$tmp" && PATH="$tmp/stub-bin:$PATH" sh "$check" --snap -leading-dash.snap) > /dev/null 2>&1; then
  echo "ok   --snap leading-dash filename"
else
  echo "FAIL --snap leading-dash filename"; failed=1
fi
printf 'squashfs-root\n%s\nsquashfs-root/usr/share/nemo/actions/app.totaldrop.TotalDrop.nemo_action\n' \
  "$snap_files" > "$tmp/menu.snap"
if PATH="$tmp/stub-bin:$PATH" sh "$check" --snap "$tmp/menu.snap" > /dev/null 2>&1; then
  echo "FAIL --snap with leaked menu passed"; failed=1
else
  echo "ok   --snap with leaked menu"
fi
printf 'squashfs-root\n%s\nsquashfs-root/opt/rust/bin/cargo\n' \
  "$snap_files" > "$tmp/rust.snap"
if PATH="$tmp/stub-bin:$PATH" sh "$check" --snap "$tmp/rust.snap" > /dev/null 2>&1; then
  echo "FAIL --snap with leaked opt/rust passed"; failed=1
else
  echo "ok   --snap with leaked opt/rust"
fi
if PATH="$tmp/stub-bin:$PATH" STUB_UNSQUASHFS_FAIL=1 sh "$check" --snap "$tmp/good.snap" > /dev/null 2>&1; then
  echo "FAIL --snap when unsquashfs fails passed"; failed=1
else
  echo "ok   --snap when unsquashfs fails"
fi
if PATH="$tmp/stub-bin:$PATH" sh "$check" --snap "$tmp/missing.snap" > /dev/null 2>&1; then
  echo "FAIL --snap on missing file passed"; failed=1
else
  echo "ok   --snap on missing file"
fi

# Standalone Linux CLI archives (#727).
cli_files='totaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl/
totaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl/LICENSES/
totaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl/LICENSES/Apache-2.0.txt
totaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl/LICENSES/GPL-3.0-or-later.txt
totaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl/LICENSES/MIT.txt
totaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl/LICENSING.md
totaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl/README.md
totaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl/totaldrop'
expect pass "cli archive as built" cli "$cli_files" ""
expect fail "cli archive missing binary" cli \
  "$(printf '%s\n' "$cli_files" | grep -v '/totaldrop$')" ""
expect fail "cli archive missing GPL license" cli \
  "$(printf '%s\n' "$cli_files" | grep -v 'GPL-3.0-or-later.txt')" ""
expect fail "cli archive with unexpected stray file" cli \
  "$(printf '%s\ntotaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl/extra.txt\n' "$cli_files")" ""
expect fail "cli archive with file outside top-level directory" cli \
  "$(printf 'totaldrop\n%s\n' "$cli_files")" ""
expect fail "cli archive with wrong top-level directory name" cli \
  "$(printf '%s\n' "$cli_files" | sed 's/^totaldrop-cli-[^/]*/wrong-root/')" ""
expect fail "cli archive with leading slash absolute paths" cli \
  "$(printf '%s\n' "$cli_files" | sed 's,^,/,')" ""
expect fail "cli archive with ./ prefix" cli \
  "$(printf '%s\n' "$cli_files" | sed 's,^,./,')" ""
expect fail "cli archive with parent-directory traversal dir" cli \
  "$(printf '../evil-dir/\n%s\n' "$cli_files")" ""
expect fail "cli archive with space-separated filename" cli \
  "$(printf '%s\ntotaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl/README.md totaldrop\n' "$cli_files")" ""
expect fail "cli archive with duplicate entry" cli \
  "$(printf '%s\ntotaldrop-cli-0.2.0-beta.6-x86_64-unknown-linux-musl/totaldrop\n' "$cli_files")" ""

# Real .tar.gz inspection without Docker.
mkdir -p "$tmp/cli/totaldrop-cli-0.2.0-beta.6-armv7-unknown-linux-musleabihf/LICENSES"
: > "$tmp/cli/totaldrop-cli-0.2.0-beta.6-armv7-unknown-linux-musleabihf/totaldrop"
: > "$tmp/cli/totaldrop-cli-0.2.0-beta.6-armv7-unknown-linux-musleabihf/README.md"
: > "$tmp/cli/totaldrop-cli-0.2.0-beta.6-armv7-unknown-linux-musleabihf/LICENSING.md"
: > "$tmp/cli/totaldrop-cli-0.2.0-beta.6-armv7-unknown-linux-musleabihf/LICENSES/GPL-3.0-or-later.txt"
: > "$tmp/cli/totaldrop-cli-0.2.0-beta.6-armv7-unknown-linux-musleabihf/LICENSES/MIT.txt"
: > "$tmp/cli/totaldrop-cli-0.2.0-beta.6-armv7-unknown-linux-musleabihf/LICENSES/Apache-2.0.txt"
tar -C "$tmp/cli" -czf "$tmp/totaldrop-cli-0.2.0-beta.6-armv7-unknown-linux-musleabihf.tar.gz" \
  totaldrop-cli-0.2.0-beta.6-armv7-unknown-linux-musleabihf
if sh "$check" "$tmp/totaldrop-cli-0.2.0-beta.6-armv7-unknown-linux-musleabihf.tar.gz" > /dev/null 2>&1; then
  echo "ok   real cli .tar.gz archive"
else
  echo "FAIL real cli .tar.gz archive"; failed=1
fi
# openSUSE RPMs use python3-nautilus as a weak dependency (#758).
suse_deps='depends: qt6-declarative-imports
depends: qt6-wayland
depends: libQt6Svg6
recommends: (kf6-qqc2-desktop-style if plasma6-workspace)
recommends: (python3-nautilus if nautilus)'
expect pass "opensuse rpm as built" opensuse "$rpm_files" "$suse_deps"
expect fail "opensuse rpm without the suggestion" opensuse "$rpm_files" \
  "$(printf '%s\n' "$suse_deps" | grep -v python3-nautilus)"
expect fail "opensuse rpm recommends only a longer name" opensuse "$rpm_files" \
  "$(printf '%s\n' "$suse_deps" | sed 's/(python3-nautilus if/(python3-nautilus-extra if/')"
expect fail "opensuse rpm requires the bindings" opensuse "$rpm_files" \
  "$(printf '%s\ndepends: python3-nautilus\n' "$suse_deps")"
expect fail "opensuse rpm with no requires read" opensuse "$rpm_files" \
  "$(printf '%s\n' "$suse_deps" | grep -v '^depends:')"

# Wrong use stops with an explanation, not a pass.
if sh "$check" --check deb "$tmp/missing" "$tmp/missing" > /dev/null 2>&1; then
  echo "FAIL missing listing passed"; failed=1
else
  echo "ok   missing listing"
fi
if sh "$check" > /dev/null 2>&1; then
  echo "FAIL no argument passed"; failed=1
else
  echo "ok   no argument"
fi

exit "$failed"
