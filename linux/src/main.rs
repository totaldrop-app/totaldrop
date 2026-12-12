// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! TotalDrop for Linux: a Qt 6 Quick interface over `totaldrop-core`.
//!
//! The window is a native Wayland client (X11 still works through Qt's xcb
//! backend). The compositor draws the frame. Colours, fonts, icons, control
//! style and motion come from the desktop; see [`theme`].

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod bridge;
mod desktop;
mod flags;
mod instance;
mod quit;
mod runtime;
mod settings;
mod shortcuts;
mod sleep;
mod theme;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QQuickStyle, QString, QUrl};

/// The desktop entry and Wayland app id.
pub const APP_ID: &str = "app.totaldrop.TotalDrop";

/// Where distributions install Qt 6 QML modules.
const QML_DIRS: [&str; 10] = [
    "/usr/lib/qt6/qml",
    "/usr/lib64/qt6/qml",
    "/usr/lib/qml", // Flatpak runtime
    "/usr/lib/x86_64-linux-gnu/qt6/qml",
    "/usr/lib/aarch64-linux-gnu/qt6/qml",
    "/usr/lib/riscv64-linux-gnu/qt6/qml",
    "/usr/lib/arm-linux-gnueabihf/qt6/qml",
    "/usr/lib/powerpc64le-linux-gnu/qt6/qml",
    "/usr/lib/s390x-linux-gnu/qt6/qml",
    "/usr/lib/loongarch64-linux-gnu/qt6/qml",
];

/// Known locations for Wayland client window decoration plugins.
const WAYLAND_DECORATION_DIRS: [&str; 6] = [
    "/usr/lib/x86_64-linux-gnu/qt6/plugins/wayland-decoration-client",
    "/usr/lib/aarch64-linux-gnu/qt6/plugins/wayland-decoration-client",
    "/usr/lib64/qt6/plugins/wayland-decoration-client",
    "/usr/lib/qt6/plugins/wayland-decoration-client",
    "/app/lib/qt6/plugins/wayland-decoration-client", // Flatpak
    "/usr/lib/plugins/wayland-decoration-client",
];

/// Known locations for Qt 6 platform theme plugins.
const QT_PLUGIN_DIRS: [&str; 11] = [
    "/usr/lib/x86_64-linux-gnu/qt6/plugins",
    "/usr/lib/aarch64-linux-gnu/qt6/plugins",
    "/usr/lib64/qt6/plugins",
    "/usr/lib/qt6/plugins",
    "/app/lib/qt6/plugins", // Flatpak
    "/usr/lib/plugins",
    "/usr/lib/riscv64-linux-gnu/qt6/plugins",
    "/usr/lib/arm-linux-gnueabihf/qt6/plugins",
    "/usr/lib/powerpc64le-linux-gnu/qt6/plugins",
    "/usr/lib/s390x-linux-gnu/qt6/plugins",
    "/usr/lib/loongarch64-linux-gnu/qt6/plugins",
];

fn has_qml_module(rel: &str) -> bool {
    let check_dir = |dir: &std::path::Path| dir.join(rel).join("qmldir").is_file();

    for var in ["QML_IMPORT_PATH", "QML2_IMPORT_PATH"] {
        if let Some(paths) = std::env::var_os(var) {
            for path in std::env::split_paths(&paths) {
                if check_dir(&path) {
                    return true;
                }
            }
        }
    }

    QML_DIRS.iter().any(|d| check_dir(std::path::Path::new(d)))
}

fn has_wayland_decoration(filename: &str) -> bool {
    if let Some(plugin_paths) = std::env::var_os("QT_PLUGIN_PATH") {
        for base in std::env::split_paths(&plugin_paths) {
            if base
                .join("wayland-decoration-client")
                .join(filename)
                .is_file()
            {
                return true;
            }
        }
    }
    WAYLAND_DECORATION_DIRS
        .iter()
        .any(|d| std::path::Path::new(d).join(filename).is_file())
}

fn has_gtk3_platformtheme() -> bool {
    if let Some(plugin_paths) = std::env::var_os("QT_PLUGIN_PATH") {
        for base in std::env::split_paths(&plugin_paths) {
            if base.join("platformthemes").join("libqgtk3.so").is_file() {
                return true;
            }
        }
    }
    QT_PLUGIN_DIRS.iter().any(|d| {
        std::path::Path::new(d)
            .join("platformthemes")
            .join("libqgtk3.so")
            .is_file()
    })
}

/// Pick the Qt platform theme and control style before Qt starts.
///
/// - Plasma: its own platform theme (Qt loads it by itself) and the
///   `org.kde.desktop` controls, so buttons and fields are Breeze.
/// - LXQt / Deepin / UKUI: preserve native platform theme without forcing GTK3.
/// - GNOME Wayland: automatically set `QT_WAYLAND_DECORATION=adwaita` when
///   `libqadwaitadecorations.so` is installed and not overridden.
/// - COSMIC or minimalist sessions without `libqgtk3.so`: use `xdgdesktopportal`
///   without generating missing-plugin stderr warnings.
/// - Everywhere else, unless the person chose a platform theme: GTK's, so
///   Qt follows the desktop's icon theme, font and colour scheme. Controls
///   are Fusion, coloured from the desktop theme by the QML side.
fn choose_style(desktop: &str) -> &'static str {
    let has_display =
        std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();

    let is_gnome = desktop.split(':').any(|d| d.eq_ignore_ascii_case("gnome"))
        && !desktop.split(':').any(|d| d.eq_ignore_ascii_case("budgie"));

    let is_kde = desktop.split(':').any(|d| d.eq_ignore_ascii_case("kde"));

    let is_lxqt = desktop.split(':').any(|d| d.eq_ignore_ascii_case("lxqt"));

    let is_deepin = desktop
        .split(':')
        .any(|d| d.eq_ignore_ascii_case("deepin") || d.eq_ignore_ascii_case("dde"));

    let is_ukui = desktop.split(':').any(|d| d.eq_ignore_ascii_case("ukui"));

    let is_cosmic = desktop.split(':').any(|d| d.eq_ignore_ascii_case("cosmic"));

    if has_display {
        // Set QT_WAYLAND_DECORATION=adwaita under GNOME Wayland sessions when the
        // plugin is present and not overridden by user.
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            && std::env::var_os("QT_WAYLAND_DECORATION").is_none()
            && is_gnome
            && has_wayland_decoration("libqadwaitadecorations.so")
        {
            // SAFETY: no other thread exists yet.
            unsafe { std::env::set_var("QT_WAYLAND_DECORATION", "adwaita") };
        }

        // Set QT_QPA_PLATFORMTHEME if not already set:
        // - KDE, LXQt, Deepin, UKUI: preserve native platform theme (do not force gtk3).
        // - Under COSMIC or minimalist Wayland without libqgtk3.so: use xdgdesktopportal without noisy warnings.
        // - Everywhere else: use gtk3 if libqgtk3.so exists, else xdgdesktopportal.
        if std::env::var_os("QT_QPA_PLATFORMTHEME").is_none() {
            if is_kde || is_lxqt || is_deepin || is_ukui {
                // Preserve native Qt platform plugin; do not force gtk3.
            } else if is_cosmic || !has_gtk3_platformtheme() {
                // SAFETY: no other thread exists yet.
                unsafe { std::env::set_var("QT_QPA_PLATFORMTHEME", "xdgdesktopportal") };
            } else {
                // SAFETY: no other thread exists yet.
                unsafe { std::env::set_var("QT_QPA_PLATFORMTHEME", "gtk3") };
            }
        }
    }

    if is_kde {
        if has_qml_module("org/kde/desktop") {
            return "org.kde.desktop";
        }
        return "Fusion";
    }

    "Fusion"
}

fn main() {
    if let Some(flag) = flags::early(std::env::args_os().skip(1)) {
        match flag {
            flags::Flag::Help => {
                print!(
                    "{}",
                    flags::help(&totaldrop_l10n::Strings::system(
                        totaldrop_l10n::Domain::Cli
                    ))
                );
            }
            flags::Flag::Version => println!("totaldrop-desktop {}", env!("CARGO_PKG_VERSION")),
        }
        return;
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let style = choose_style(&desktop);
    if std::env::var_os("QT_QUICK_CONTROLS_STYLE").is_none() {
        QQuickStyle::set_style(&QString::from(style));
    }
    QQuickStyle::set_fallback_style(&QString::from("Fusion"));
    bridge::surface::use_true_colour();

    // Snapshot every environment variable read by Rust code (theme, settings,
    // downloads, l10n) while still single-threaded, before RUNTIME or Qt
    // spawn worker threads (#770).
    theme::host::init_env();
    let _ = bridge::texts::strings();

    // One window per session: a later launch hands its files to the
    // running window and exits (#178). The connection serves the window's
    // D-Bus interface for as long as it runs. This starts the runtime's
    // threads, so it comes after the environment is set and snapshotted above.
    let cwd = std::env::current_dir().unwrap_or_default();
    let request = instance::Request::from_args(std::env::args_os().skip(1), &cwd);
    let _bus = match runtime::RUNTIME.block_on(instance::claim(&request)) {
        instance::Claim::Forwarded { other } => {
            // The other package's window has the request: say so, since
            // no window of this one opens (#351).
            if let Some(package) = other {
                let text = bridge::texts::strings().get(package.running_key(), &[]);
                eprintln!("totaldrop-desktop: {text}");
                // A notification daemon that is activatable but does not
                // start must not keep this launch alive.
                runtime::RUNTIME.block_on(async {
                    let notify = desktop::notify("TotalDrop".to_owned(), text);
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), notify).await;
                });
            }
            return;
        }
        instance::Claim::Owner(conn) => Some(conn),
        instance::Claim::Alone => None,
    };

    let mut app = QGuiApplication::new();
    QGuiApplication::set_desktop_file_name(&QString::from(APP_ID));
    if let Some(mut app) = app.as_mut() {
        app.as_mut()
            .set_application_name(&QString::from("totaldrop"));
        app.as_mut()
            .set_application_display_name(&QString::from("TotalDrop"));
        app.as_mut()
            .set_application_version(&QString::from(env!("CARGO_PKG_VERSION")));
        app.as_mut()
            .set_organization_domain(&QString::from("totaldrop.app"));
    }

    // Qt's own text (the right-click menu of text fields) in the same
    // language as the rest of the window (#307).
    bridge::qt_texts::install(bridge::texts::strings());

    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from("qrc:/qt/qml/app/totaldrop/qml/Main.qml"));
    }
    if let Some(app) = app.as_mut() {
        let code = app.exec();
        // The window is closed. The process exits without dropping the
        // runtime, so a running transfer, or a UPnP delete just started,
        // would leave a router port open until its lease ends: stop what
        // runs, drop what has not ended within `quit::STOPPING`, and wait
        // for the releases (#433). Until then this process still holds
        // the single-window name, so a launch in those few seconds is
        // handed to it and opens no window.
        bridge::transfer::stop_all();
        runtime::RUNTIME.block_on(quit::finish(
            &quit::TRANSFERS,
            totaldrop_core::portmap::released(),
            quit::STOPPING,
        ));
        std::process::exit(code);
    }
}
