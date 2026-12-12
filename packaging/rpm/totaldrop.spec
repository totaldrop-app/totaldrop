# RPM package for TotalDrop on Fedora: the Qt 6 desktop app and the CLI.
# openSUSE names its Qt packages differently and needs a spec of its own.
# The Rust toolchain comes from rustup: rust-toolchain.toml pins the newest
# stable Rust, which distributions do not ship yet.

%global upstream_version 0.3.0-beta.7
%global srcname totaldrop-linux-v%{upstream_version}
%global debug_package %{nil}

Name:           totaldrop
Version:        0.3.0~beta.7
Release:        1%{?dist}
Summary:        Send files straight to another device, end-to-end encrypted
License:        GPL-3.0-or-later AND (MIT OR Apache-2.0)
URL:            https://totaldrop.app
Source0:        https://github.com/totaldrop-app/totaldrop/archive/refs/tags/linux-v%{upstream_version}.tar.gz#/%{srcname}.tar.gz

BuildRequires:  gcc-c++
BuildRequires:  lld
BuildRequires:  pkgconf
BuildRequires:  libxcb-devel
BuildRequires:  cmake(Qt6Core)
BuildRequires:  cmake(Qt6Gui)
BuildRequires:  cmake(Qt6Qml)
BuildRequires:  cmake(Qt6Quick)
BuildRequires:  cmake(Qt6QuickControls2)
BuildRequires:  qt6-qtbase-private-devel
BuildRequires:  wayland-devel
BuildRequires:  wayland-protocols-devel
BuildRequires:  desktop-file-utils
BuildRequires:  libappstream-glib

Requires:       qt6-qtbase
Requires:       qt6-qtdeclarative
Requires:       qt6-qtwayland
Requires:       qt6-qtsvg
Requires:       xdg-desktop-portal
Requires:       hicolor-icon-theme
Requires:       (google-noto-sans-fonts or dejavu-sans-fonts or font(:lang=en))
Recommends:     google-noto-sans-arabic-fonts
Recommends:     google-noto-sans-hebrew-fonts
Recommends:     google-noto-sans-devanagari-fonts
Recommends:     google-noto-sans-bengali-fonts
Recommends:     google-noto-sans-thai-fonts
Suggests:       google-noto-sans-cjk-fonts
Recommends:     (kf6-qqc2-desktop-style if plasma-workspace)
Recommends:     (xdg-desktop-portal-kde if plasma-workspace)
Recommends:     (xdg-desktop-portal-gtk if gnome-shell)
Recommends:     (qadwaitadecorations-qt6 if gnome-shell)
Recommends:     (xdg-desktop-portal-cosmic if cosmic-session)
# "Send with TotalDrop" in Nautilus's right-click menu (#303).
Recommends:     (nautilus-python if nautilus)
Recommends:     (python3-caja if caja)
Suggests:       python3-caja

%description
TotalDrop sends files and folders from one device to another, end to end
encrypted. Pick the files, share a short code or a QR code, and the other
device receives them. No account, no email, no phone number.

This package contains the desktop app, which follows the desktop's theme
(Plasma, Hyprland, Omarchy, GNOME), and the totaldrop command.

%prep
%autosetup -n %{srcname}

%build
# No build times in the embedded Qt resources (#252, #266; why:
# packaging/check-versions.sh). %check sets it too, so its tests build the
# same Qt resources as the package.
export CXX_QT_AUTORCC_OPTIONS=--format-version:1:--no-zstd
%if 0%{?totaldrop_cross}
unset PKG_CONFIG_PATH
export QMAKE=/usr/local/bin/cross-qmake6
export PKG_CONFIG=/usr/local/bin/cross-pkg-config
export PKG_CONFIG_ALLOW_CROSS=1
case "%{_target_cpu}" in
  ppc64le)
    rust_target=powerpc64le-unknown-linux-gnu
    export CC_powerpc64le_unknown_linux_gnu=/usr/local/bin/cross-clang
    export CXX_powerpc64le_unknown_linux_gnu=/usr/local/bin/cross-clang++
    export AR_powerpc64le_unknown_linux_gnu=/usr/local/bin/cross-ar
    export CARGO_TARGET_POWERPC64LE_UNKNOWN_LINUX_GNU_LINKER=/usr/local/bin/cross-clang++ ;;
  s390x)
    rust_target=s390x-unknown-linux-gnu
    export CC_s390x_unknown_linux_gnu=/usr/local/bin/cross-clang
    export CXX_s390x_unknown_linux_gnu=/usr/local/bin/cross-clang++
    export AR_s390x_unknown_linux_gnu=/usr/local/bin/cross-ar
    export CARGO_TARGET_S390X_UNKNOWN_LINUX_GNU_LINKER=/usr/local/bin/cross-clang++ ;;
  *)
    echo "unsupported cross RPM architecture: %{_target_cpu}" >&2
    exit 1 ;;
esac
cargo build --release --locked --target "$rust_target" -p totaldrop-linux -p totaldrop-cli
%else
export QMAKE=%{_qt6_bindir}/qmake
cargo build --release --locked -p totaldrop-linux -p totaldrop-cli
%endif

%install
%if 0%{?totaldrop_cross}
case "%{_target_cpu}" in
  ppc64le) rust_target=powerpc64le-unknown-linux-gnu ;;
  s390x)   rust_target=s390x-unknown-linux-gnu ;;
  *)
    echo "unsupported cross RPM architecture: %{_target_cpu}" >&2
    exit 1 ;;
esac
packaging/linux/install.sh %{buildroot} %{_prefix} "target/$rust_target/release"
%else
packaging/linux/install.sh %{buildroot} %{_prefix} target/release
%endif

%check
export CXX_QT_AUTORCC_OPTIONS=--format-version:1:--no-zstd
desktop-file-validate %{buildroot}%{_datadir}/applications/app.totaldrop.TotalDrop.desktop
appstream-util validate-relax --nonet %{buildroot}%{_metainfodir}/app.totaldrop.TotalDrop.metainfo.xml
%if !0%{?totaldrop_cross}
export QMAKE=%{_qt6_bindir}/qmake
cargo test --release --locked -p totaldrop-linux -p totaldrop-proto
%endif

%files
%license LICENSES/GPL-3.0-or-later.txt LICENSES/MIT.txt LICENSES/Apache-2.0.txt LICENSING.md
%doc README.md CHANGELOG.md
%{_bindir}/totaldrop
%{_bindir}/totaldrop-desktop
%{_datadir}/applications/app.totaldrop.TotalDrop.desktop
%{_metainfodir}/app.totaldrop.TotalDrop.metainfo.xml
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
* Sat Nov 28 2026 TotalDrop <hello@totaldrop.app> - 0.3.0~beta.7-1
- Build the RPM package on Fedora 44 (supports Fedora 44 and newer;
  Fedora 43 reaches end of life on 1 December 2026).
- Direct IPv6 transfers alongside IPv4 when both devices have IPv6,
  without exposing hardware-derived IPv6 addresses.
- Temporary router port mapping (PCP, NAT-PMP, and UPnP) during
  transfers; Privacy mode asks the router nothing. Stale TotalDrop UPnP
  rules are cleaned up and mapped ports close promptly on stop or exit.
- Prevent idle suspend while a transfer is running (via systemd-logind);
  the screen may still dim and lock.
- Faster local transfers (socket buffers up to 4 MiB), faster recovery
  when a direct path returns, free disk-space check before accepting,
  background folder creation, and quicker stop and window-close cleanup.
- Clearer rate-limit feedback: when the rendezvous server refuses a
  connection due to too many requests, TotalDrop asks to wait a moment
  and try again instead of reporting an unreachable server.
- Safer receive cleanup: receiving into a symbolic link stays in the
  folder it pointed to when the transfer began, stopping blocks new file
  placements while letting in-flight saves finish, and destination checks
  fail if their test file cannot be removed.
- Accessibility and desktop fixes: Orca announces each transfer step,
  Enter and Return open focused cards under KDE Plasma, "Open folder"
  handles "#", "?" and "%" and uses an absolute default folder,
  launching a second Linux package brings the open window forward with a
  notification, and Settings reflects Cloudflare's request-sample
  retention.
- Security: refuse to dial broadcast or multicast peer addresses, and
  update the url crate to 2.5.9 (RUSTSEC-2026-0592).

* Sat Nov 07 2026 TotalDrop <hello@totaldrop.app> - 0.3.0~beta.6-1
- Send a text instead of files, from the app ("Send text", "Send
  clipboard") or the command line; a text that arrives is shown, not
  saved, with any hidden characters named. A receiver on 0.3.0-beta.5 or
  older saves it as text.txt.
- "Send with TotalDrop" in the right-click menu of Dolphin, Files (once
  nautilus-python is installed) and Nemo; "Send files" and "Receive
  files" when you right-click TotalDrop in the taskbar or app launcher.
- Software centres describe TotalDrop in all 35 languages of the app.
- The right-click menu of text fields is in the app's language where Qt
  draws it (Qt 6.11 and later), and Qt's own windows follow
  right-to-left languages.
- Settings says that codes and verification words stay in English.
- Security: a sending device no longer connects to its relay when the
  receiving device uses a different relay or none. A receiver on 0.1 set
  to another relay now needs a direct path.
- Security: the command line names control characters in an error's
  detail instead of passing them to the terminal (GHSA-c6jh-7p7q-8gg4).

* Thu Nov 05 2026 TotalDrop <hello@totaldrop.app> - 0.3.0~beta.5-1
- The translations built into the app are now under MIT OR Apache-2.0, as
  LICENSING.md says.
- In the packages the project builds, the app's built-in Qt resources no
  longer carry the time they were built, so two builds of the same source
  come out the same there.

* Wed Nov 04 2026 TotalDrop <hello@totaldrop.app> - 0.3.0~beta.4-1
- A transfer that started on a direct connection no longer stops with "timed
  out" when that path goes quiet, for example when Wi-Fi drops: after 8
  seconds without anything from the other device it moves onto the relay and
  goes on. Both devices must use the same relay.
- A transfer through the relay survives a connection that dies without
  either end noticing, for example after switching Wi-Fi networks: the
  device notices within 10 seconds and connects again.
- The sending device's progress bar shows what has reached the other device,
  instead of running ahead and showing a file as sent while it is still on
  the way.
- When a transfer fails, the reason is now given in your language for many
  failures, under Details. The technical message stays in English for
  problem reports and is labelled as such.
- The licence texts are installed under their SPDX names: GPL-3.0-or-
  later.txt, MIT.txt and Apache-2.0.txt.

* Wed Nov 04 2026 TotalDrop <hello@totaldrop.app> - 0.3.0~beta.3-1
- Opening files with TotalDrop while it is already open, for example with
  "Open with" in a file manager, adds them to the open window instead of
  starting a second one, and the window comes to the front.
- A transfer through the relay connects even when the relay is slow to get
  going, instead of failing after 20 seconds, and reconnects when the
  relay closes the connection. It is also faster when the relay is far
  away.
- A transfer no longer sometimes stops right after the code is entered,
  with "the other side left" on the sending device.
- Stop on the sending device now cuts the transfer at once; files still
  being sent when you press Stop are no longer completed and kept on the
  receiving device.

* Tue Nov 03 2026 TotalDrop <hello@totaldrop.app> - 0.3.0~beta.2-1
- On GNOME and on Hyprland without a Qt theme, the window takes the
  colours of your GTK theme and follows a theme change at once; buttons,
  fields and switches take the desktop's shape. Omarchy keeps its own
  theme.
- Clearer messages: a code nobody is using, a code that expired and a
  server address that is not valid are each named as such.
- Pasting the whole share message into the receive field finds the code
  in it, invisible characters such as direction marks are dropped from a
  pasted code, and codes typed with Arabic, Persian or Urdu digits are
  accepted. In a right-to-left language the shared message shows the
  code in order.
- The screens stay centred in a wide window and files in the Send list
  get an icon for their kind. Escape goes back from Send, Receive and
  Settings, Enter presses the focused button on the result screen, and
  Tab reaches controls it used to skip, scrolling them into view.
- With some Mesa drivers (seen on Intel graphics) the window no longer
  falls back to 16-bit colour, so its colours are no longer a shade off.
- totaldrop-desktop --help and --version print to the terminal instead
  of opening the window.

* Fri Oct 30 2026 TotalDrop <hello@totaldrop.app> - 0.3.0~beta.1-1
- New mark, Köşe, and a new icon: a circle with one square corner. It
  turns while a file is on its way.
- The interface in 31 more languages, including Arabic, Chinese, Hindi,
  Japanese and Spanish. They are drafts being reviewed, so the security
  texts stay in English until a language is checked.
- QR codes are read more reliably.

* Thu Oct 29 2026 TotalDrop <hello@totaldrop.app> - 0.2.0~beta.1-1
- Privacy mode in Settings: everything goes through the relay, so the
  other device never learns your IP address.
- Stop now works at every stage, tells the other side, and leaves no
  unfinished files behind.
- Adding a large folder no longer freezes the window.
- .deb and .rpm packages for ARM64 (Snapdragon X, NVIDIA RTX Spark).

* Wed Oct 28 2026 TotalDrop <hello@totaldrop.app> - 0.1.0~beta.4-1
- Transfers across the internet: devices connect directly through most
  routers, or through the encrypted relay when they cannot.

* Wed Oct 28 2026 TotalDrop <hello@totaldrop.app> - 0.1.0~beta.3-1
- Sending to another device now works even when this computer's firewall
  blocks incoming connections (as Omarchy's ufw does by default).

* Tue Oct 27 2026 TotalDrop <hello@totaldrop.app> - 0.1.0~beta.2-1
- First Linux release: send and receive with a code or a QR code,
  following the desktop's theme.
