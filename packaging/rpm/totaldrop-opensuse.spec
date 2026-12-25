# SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# RPM package for TotalDrop on openSUSE Tumbleweed: the Qt 6
# desktop app and the CLI (#758). openSUSE names its Qt 6 runtime packages
# differently from Fedora, so it carries its own spec and `.opensuse` release
# suffix. The Rust toolchain comes from rustup: rust-toolchain.toml pins the
# newest stable Rust, which distributions do not ship yet.

%global upstream_version 0.3.0-beta.7
%global srcname totaldrop-linux-v%{upstream_version}
%global debug_package %{nil}

Name:           totaldrop
Version:        0.3.0~beta.7
Release:        1.opensuse
Summary:        Send files straight to another device, end-to-end encrypted
License:        GPL-3.0-or-later AND (MIT OR Apache-2.0)
URL:            https://totaldrop.app
Source0:        https://github.com/totaldrop-app/totaldrop/archive/refs/tags/linux-v%{upstream_version}.tar.gz#/%{srcname}.tar.gz

BuildRequires:  gcc-c++
BuildRequires:  lld
BuildRequires:  pkgconf
BuildRequires:  pkgconf-pkg-config
BuildRequires:  cmake(Qt6Core)
BuildRequires:  cmake(Qt6Gui)
BuildRequires:  cmake(Qt6Qml)
BuildRequires:  cmake(Qt6Quick)
BuildRequires:  cmake(Qt6QuickControls2)
BuildRequires:  qt6-macros
BuildRequires:  qt6-declarative-tools
BuildRequires:  desktop-file-utils
BuildRequires:  appstream-glib

Requires:       qt6-declarative-imports
Requires:       qt6-wayland
Requires:       libQt6Svg6
Requires:       xdg-desktop-portal
Requires:       hicolor-icon-theme
Requires:       (google-noto-sans-fonts or dejavu-fonts or font(:lang=en))
Recommends:     google-noto-sans-arabic-fonts
Recommends:     google-noto-sans-hebrew-fonts
Recommends:     google-noto-sans-devanagari-fonts
Recommends:     google-noto-sans-bengali-fonts
Recommends:     google-noto-sans-thai-fonts
Suggests:       google-noto-sans-cjk-fonts
Recommends:     (kf6-qqc2-desktop-style if plasma6-workspace)
Recommends:     (xdg-desktop-portal-kde6 if plasma6-workspace)
Recommends:     (xdg-desktop-portal-gtk if gnome-shell)
# "Send with TotalDrop" in Nautilus's right-click menu (#303).
Recommends:     (python3-nautilus if nautilus)

%description
TotalDrop sends files and folders from one device to another, end to end
encrypted. Pick the files, share a short code or a QR code, and the other
device receives them. No account, no email, no phone number.

This package contains the desktop app, which follows the desktop's theme
(Plasma, Hyprland, Niri, COSMIC, Omarchy, GNOME), and the totaldrop command.

%prep
%autosetup -n %{srcname}

%build
# No build times in the embedded Qt resources (#252, #266; why:
# packaging/check-versions.sh). %check sets it too, so its tests build the
# same Qt resources as the package.
export CXX_QT_AUTORCC_OPTIONS=--format-version:1:--no-zstd
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C link-arg=-Wl,-z,relro,-z,now"
%if 0%{?totaldrop_cross}
unset PKG_CONFIG_PATH
export QMAKE=/usr/local/bin/cross-qmake6
export PKG_CONFIG=/usr/local/bin/cross-pkg-config
export PKG_CONFIG_ALLOW_CROSS=1
case "%{_target_cpu}" in
  armv7hl)
    rust_target=armv7-unknown-linux-gnueabihf
    export CC_armv7_unknown_linux_gnueabihf=/usr/local/bin/cross-clang
    export CXX_armv7_unknown_linux_gnueabihf=/usr/local/bin/cross-clang++
    export AR_armv7_unknown_linux_gnueabihf=/usr/local/bin/cross-ar
    export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_LINKER=/usr/local/bin/cross-clang++ ;;
  ppc64le)
    rust_target=powerpc64le-unknown-linux-gnu
    export CC_powerpc64le_unknown_linux_gnu=/usr/local/bin/cross-clang
    export CXX_powerpc64le_unknown_linux_gnu=/usr/local/bin/cross-clang++
    export AR_powerpc64le_unknown_linux_gnu=/usr/local/bin/cross-ar
    export CARGO_TARGET_POWERPC64LE_UNKNOWN_LINUX_GNU_LINKER=/usr/local/bin/cross-clang++ ;;
  riscv64)
    rust_target=riscv64gc-unknown-linux-gnu
    export CC_riscv64gc_unknown_linux_gnu=/usr/local/bin/cross-clang
    export CXX_riscv64gc_unknown_linux_gnu=/usr/local/bin/cross-clang++
    export AR_riscv64gc_unknown_linux_gnu=/usr/local/bin/cross-ar
    export CARGO_TARGET_RISCV64GC_UNKNOWN_LINUX_GNU_LINKER=/usr/local/bin/cross-clang++ ;;
  s390x)
    rust_target=s390x-unknown-linux-gnu
    export CC_s390x_unknown_linux_gnu=/usr/local/bin/cross-clang
    export CXX_s390x_unknown_linux_gnu=/usr/local/bin/cross-clang++
    export AR_s390x_unknown_linux_gnu=/usr/local/bin/cross-ar
    export CARGO_TARGET_S390X_UNKNOWN_LINUX_GNU_LINKER=/usr/local/bin/cross-clang++ ;;
  *)
    echo "unsupported cross openSUSE RPM architecture: %{_target_cpu}" >&2
    exit 1 ;;
esac
cargo build --release --locked --target "$rust_target" -p totaldrop-linux -p totaldrop-cli
%else
export QMAKE=%{_qt6_bindir}/qmake
# openSUSE aarch64 GCC 16 injects GNU ld.bfd-only --fix-cortex-a53-835769
# while Rust 1.99.1 defaults to -fuse-ld=lld; -C linker-features=-lld is
# unstable on aarch64-unknown-linux-gnu in Rust 1.99.1, so append
# -C link-arg=-fuse-ld=bfd after -fuse-ld=lld to select /usr/bin/ld.bfd (#758).
%if "%{_target_cpu}" == "aarch64"
if [ -n "${RUSTFLAGS:-}" ]; then
  base_a64_rustflags="${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS:+$CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS }$RUSTFLAGS"
else
  base_a64_rustflags="${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS:-}"
fi
case " $base_a64_rustflags " in
  *" -C link-arg=-Wl,-z,relro,-z,now "*) ;;
  *) base_a64_rustflags="${base_a64_rustflags:+$base_a64_rustflags }-C link-arg=-Wl,-z,relro,-z,now" ;;
esac
case " $base_a64_rustflags " in
  *" -C link-arg=-fuse-ld=bfd "*) ;;
  *) base_a64_rustflags="${base_a64_rustflags:+$base_a64_rustflags }-C link-arg=-fuse-ld=bfd" ;;
esac
export RUSTFLAGS="$base_a64_rustflags"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="$base_a64_rustflags"
%endif
cargo build --release --locked -p totaldrop-linux -p totaldrop-cli
%endif

%install
%if 0%{?totaldrop_cross}
case "%{_target_cpu}" in
  armv7hl) rust_target=armv7-unknown-linux-gnueabihf ;;
  ppc64le) rust_target=powerpc64le-unknown-linux-gnu ;;
  riscv64) rust_target=riscv64gc-unknown-linux-gnu ;;
  s390x)   rust_target=s390x-unknown-linux-gnu ;;
  *)
    echo "unsupported cross openSUSE RPM architecture: %{_target_cpu}" >&2
    exit 1 ;;
esac
packaging/linux/install.sh %{buildroot} %{_prefix} "target/$rust_target/release"
%else
packaging/linux/install.sh %{buildroot} %{_prefix} target/release
%endif

%check
export CXX_QT_AUTORCC_OPTIONS=--format-version:1:--no-zstd
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C link-arg=-Wl,-z,relro,-z,now"
desktop-file-validate %{buildroot}%{_datadir}/applications/app.totaldrop.TotalDrop.desktop
appstream-util validate-relax --nonet %{buildroot}%{_datadir}/metainfo/app.totaldrop.TotalDrop.metainfo.xml
%if !0%{?totaldrop_cross}
export QMAKE=%{_qt6_bindir}/qmake
# Match native build linker flags on aarch64: openSUSE GCC 16 injects GNU
# ld.bfd-only --fix-cortex-a53-835769 while Rust 1.99.1 defaults to
# -fuse-ld=lld (and keeps -C linker-features=-lld unstable on aarch64), so
# append -C link-arg=-fuse-ld=bfd after -fuse-ld=lld to select /usr/bin/ld.bfd.
%if "%{_target_cpu}" == "aarch64"
if [ -n "${RUSTFLAGS:-}" ]; then
  base_a64_rustflags="${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS:+$CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS }$RUSTFLAGS"
else
  base_a64_rustflags="${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS:-}"
fi
case " $base_a64_rustflags " in
  *" -C link-arg=-Wl,-z,relro,-z,now "*) ;;
  *) base_a64_rustflags="${base_a64_rustflags:+$base_a64_rustflags }-C link-arg=-Wl,-z,relro,-z,now" ;;
esac
case " $base_a64_rustflags " in
  *" -C link-arg=-fuse-ld=bfd "*) ;;
  *) base_a64_rustflags="${base_a64_rustflags:+$base_a64_rustflags }-C link-arg=-fuse-ld=bfd" ;;
esac
export RUSTFLAGS="$base_a64_rustflags"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="$base_a64_rustflags"
%endif
cargo test --release --locked -p totaldrop-linux -p totaldrop-proto
%endif

%files
%license LICENSES/GPL-3.0-or-later.txt LICENSES/MIT.txt LICENSES/Apache-2.0.txt LICENSING.md
%doc README.md CHANGELOG.md
%{_bindir}/totaldrop
%{_bindir}/totaldrop-desktop
%{_datadir}/applications/app.totaldrop.TotalDrop.desktop
%{_datadir}/metainfo/app.totaldrop.TotalDrop.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/app.totaldrop.TotalDrop.svg
%{_datadir}/icons/hicolor/symbolic/apps/app.totaldrop.TotalDrop-symbolic.svg
# The file managers' menus (#303); the folders are co-owned, since none of
# these file managers needs to be installed.
%dir %{_datadir}/kio
%dir %{_datadir}/kio/servicemenus
%{_datadir}/kio/servicemenus/app.totaldrop.TotalDrop.send.desktop
%dir %{_datadir}/nemo
%dir %{_datadir}/nemo/actions
%{_datadir}/nemo/actions/app.totaldrop.TotalDrop.nemo_action
%dir %{_datadir}/nautilus-python
%dir %{_datadir}/nautilus-python/extensions
%{_datadir}/nautilus-python/extensions/totaldrop_nautilus.py
%dir %{_datadir}/Thunar
%dir %{_datadir}/Thunar/sendto
%{_datadir}/Thunar/sendto/app.totaldrop.TotalDrop.thunar-sendto.desktop
%dir %{_datadir}/file-manager
%dir %{_datadir}/file-manager/actions
%{_datadir}/file-manager/actions/app.totaldrop.TotalDrop.pcmanfm-action.desktop
%dir %{_datadir}/contractor
%{_datadir}/contractor/app.totaldrop.TotalDrop.contract
%dir %{_datadir}/caja-python
%dir %{_datadir}/caja-python/extensions
%{_datadir}/caja-python/extensions/totaldrop_caja.py

%changelog
* Fri Dec 04 2026 TotalDrop <hello@totaldrop.app> - 0.3.0~beta.7-1.opensuse
- Add dedicated openSUSE Tumbleweed RPM packaging across x86_64, aarch64,
  armv7hl, ppc64le, riscv64, and s390x (#758, #726).
