// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! `SystemTheme`, the QML singleton that carries the desktop's look.
//!
//! It is filled once without waiting and then kept current by watchers on a
//! background runtime: the portal, the Omarchy theme folder, `kdeglobals`
//! and Hyprland's event socket (in Flatpak, its configuration files). Every
//! change is queued onto the Qt thread.

#![allow(clippy::too_many_arguments)]

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QColor, QString};

use crate::runtime::RUNTIME;
use crate::theme::color::Rgb;
use crate::theme::{
    Inputs, Look, Session, Source, cosmic, gtk, gtk_palettes, host, hyprland, kde, niri, omarchy,
    portal,
};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Qt string.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qcolor.h");
        /// Qt colour.
        type QColor = cxx_qt_lib::QColor;
    }

    extern "RustQt" {
        /// The desktop's look, for QML.
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QString, source)]
        #[qproperty(bool, dark)]
        #[qproperty(QColor, background)]
        #[qproperty(QColor, raised)]
        #[qproperty(QColor, ink)]
        #[qproperty(QColor, muted)]
        #[qproperty(QColor, rule)]
        #[qproperty(QColor, accent)]
        #[qproperty(QColor, accent_text, cxx_name = "accentText")]
        #[qproperty(QColor, success)]
        #[qproperty(QColor, error)]
        #[qproperty(i32, radius)]
        #[qproperty(i32, control_radius, cxx_name = "controlRadius")]
        #[qproperty(bool, high_contrast, cxx_name = "highContrast")]
        #[qproperty(bool, reduced_motion, cxx_name = "reducedMotion")]
        #[qproperty(QString, icon_suffix, cxx_name = "iconSuffix")]
        #[qproperty(QString, control_style, cxx_name = "controlStyle")]
        type SystemTheme = super::SystemThemeRust;

        /// High-contrast adjusted window background for a Qt system palette.
        #[qinvokable]
        #[cxx_name = "hcBackground"]
        fn hc_background(
            self: &SystemTheme,
            window: &QColor,
            button: &QColor,
            window_text: &QColor,
            placeholder_text: &QColor,
            rule: &QColor,
            accent: &QColor,
            highlighted_text: &QColor,
        ) -> QColor;

        /// High-contrast adjusted raised/button surface for a Qt system palette.
        #[qinvokable]
        #[cxx_name = "hcRaised"]
        fn hc_raised(
            self: &SystemTheme,
            window: &QColor,
            button: &QColor,
            window_text: &QColor,
            placeholder_text: &QColor,
            rule: &QColor,
            accent: &QColor,
            highlighted_text: &QColor,
        ) -> QColor;

        /// High-contrast adjusted foreground text for a Qt system palette.
        #[qinvokable]
        #[cxx_name = "hcInk"]
        fn hc_ink(
            self: &SystemTheme,
            window: &QColor,
            button: &QColor,
            window_text: &QColor,
            placeholder_text: &QColor,
            rule: &QColor,
            accent: &QColor,
            highlighted_text: &QColor,
        ) -> QColor;

        /// High-contrast adjusted muted/placeholder text for a Qt system palette.
        #[qinvokable]
        #[cxx_name = "hcMuted"]
        fn hc_muted(
            self: &SystemTheme,
            window: &QColor,
            button: &QColor,
            window_text: &QColor,
            placeholder_text: &QColor,
            rule: &QColor,
            accent: &QColor,
            highlighted_text: &QColor,
        ) -> QColor;

        /// High-contrast adjusted rule/divider colour for a Qt system palette.
        #[qinvokable]
        #[cxx_name = "hcRule"]
        fn hc_rule(
            self: &SystemTheme,
            window: &QColor,
            button: &QColor,
            window_text: &QColor,
            placeholder_text: &QColor,
            rule: &QColor,
            accent: &QColor,
            highlighted_text: &QColor,
        ) -> QColor;

        /// High-contrast adjusted highlighted/accent text for a Qt system palette.
        #[qinvokable]
        #[cxx_name = "hcAccentText"]
        fn hc_accent_text(
            self: &SystemTheme,
            window: &QColor,
            button: &QColor,
            window_text: &QColor,
            placeholder_text: &QColor,
            rule: &QColor,
            accent: &QColor,
            highlighted_text: &QColor,
        ) -> QColor;
    }

    impl cxx_qt::Threading for SystemTheme {}
    impl cxx_qt::Initialize for SystemTheme {}
}

/// Backing state of [`qobject::SystemTheme`].
#[derive(Default)]
pub struct SystemThemeRust {
    source: QString,
    dark: bool,
    background: QColor,
    raised: QColor,
    ink: QColor,
    muted: QColor,
    rule: QColor,
    accent: QColor,
    accent_text: QColor,
    success: QColor,
    error: QColor,
    radius: i32,
    control_radius: i32,
    high_contrast: bool,
    reduced_motion: bool,
    icon_suffix: QString,
    control_style: QString,
    last: Option<Look>,
}

fn q(c: Rgb) -> QColor {
    QColor::from_rgb(i32::from(c.0), i32::from(c.1), i32::from(c.2))
}

fn from_q(c: &QColor) -> Rgb {
    Rgb(
        c.red().clamp(0, 255) as u8,
        c.green().clamp(0, 255) as u8,
        c.blue().clamp(0, 255) as u8,
    )
}

fn hc_palette_from_qt(
    window: &QColor,
    button: &QColor,
    window_text: &QColor,
    placeholder_text: &QColor,
    rule: &QColor,
    accent: &QColor,
    highlighted_text: &QColor,
) -> crate::theme::color::Palette {
    let background = from_q(window);
    crate::theme::color::Palette {
        dark: background.is_dark(),
        background,
        raised: from_q(button),
        ink: from_q(window_text),
        muted: from_q(placeholder_text),
        rule: from_q(rule),
        accent: from_q(accent),
        accent_text: from_q(highlighted_text),
        success: Rgb::BLACK,
        error: Rgb::BLACK,
    }
    .with_high_contrast()
}

impl qobject::SystemTheme {
    #[allow(clippy::too_many_arguments)]
    fn hc_background(
        &self,
        window: &QColor,
        button: &QColor,
        window_text: &QColor,
        placeholder_text: &QColor,
        rule: &QColor,
        accent: &QColor,
        highlighted_text: &QColor,
    ) -> QColor {
        q(hc_palette_from_qt(
            window,
            button,
            window_text,
            placeholder_text,
            rule,
            accent,
            highlighted_text,
        )
        .background)
    }

    #[allow(clippy::too_many_arguments)]
    fn hc_raised(
        &self,
        window: &QColor,
        button: &QColor,
        window_text: &QColor,
        placeholder_text: &QColor,
        rule: &QColor,
        accent: &QColor,
        highlighted_text: &QColor,
    ) -> QColor {
        q(hc_palette_from_qt(
            window,
            button,
            window_text,
            placeholder_text,
            rule,
            accent,
            highlighted_text,
        )
        .raised)
    }

    #[allow(clippy::too_many_arguments)]
    fn hc_ink(
        &self,
        window: &QColor,
        button: &QColor,
        window_text: &QColor,
        placeholder_text: &QColor,
        rule: &QColor,
        accent: &QColor,
        highlighted_text: &QColor,
    ) -> QColor {
        q(hc_palette_from_qt(
            window,
            button,
            window_text,
            placeholder_text,
            rule,
            accent,
            highlighted_text,
        )
        .ink)
    }

    #[allow(clippy::too_many_arguments)]
    fn hc_muted(
        &self,
        window: &QColor,
        button: &QColor,
        window_text: &QColor,
        placeholder_text: &QColor,
        rule: &QColor,
        accent: &QColor,
        highlighted_text: &QColor,
    ) -> QColor {
        q(hc_palette_from_qt(
            window,
            button,
            window_text,
            placeholder_text,
            rule,
            accent,
            highlighted_text,
        )
        .muted)
    }

    #[allow(clippy::too_many_arguments)]
    fn hc_rule(
        &self,
        window: &QColor,
        button: &QColor,
        window_text: &QColor,
        placeholder_text: &QColor,
        rule: &QColor,
        accent: &QColor,
        highlighted_text: &QColor,
    ) -> QColor {
        q(hc_palette_from_qt(
            window,
            button,
            window_text,
            placeholder_text,
            rule,
            accent,
            highlighted_text,
        )
        .rule)
    }

    #[allow(clippy::too_many_arguments)]
    fn hc_accent_text(
        &self,
        window: &QColor,
        button: &QColor,
        window_text: &QColor,
        placeholder_text: &QColor,
        rule: &QColor,
        accent: &QColor,
        highlighted_text: &QColor,
    ) -> QColor {
        q(hc_palette_from_qt(
            window,
            button,
            window_text,
            placeholder_text,
            rule,
            accent,
            highlighted_text,
        )
        .accent_text)
    }

    fn apply(mut self: Pin<&mut Self>, look: Look) {
        if self.rust().last == Some(look) {
            return;
        }
        self.as_mut().rust_mut().last = Some(look);
        let p = look.palette;
        self.as_mut().set_source(QString::from(look.source.name()));
        self.as_mut().set_dark(p.dark);
        self.as_mut().set_background(q(p.background));
        self.as_mut().set_raised(q(p.raised));
        self.as_mut().set_ink(q(p.ink));
        self.as_mut().set_muted(q(p.muted));
        self.as_mut().set_rule(q(p.rule));
        self.as_mut().set_accent(q(p.accent));
        self.as_mut().set_accent_text(q(p.accent_text));
        self.as_mut().set_success(q(p.success));
        self.as_mut().set_error(q(p.error));
        self.as_mut().set_radius(look.radius);
        self.as_mut().set_control_radius(look.control_radius);
        self.as_mut().set_high_contrast(look.high_contrast);
        self.as_mut().set_reduced_motion(look.reduced_motion);
        self.as_mut()
            .set_icon_suffix(QString::from(if look.symbolic_icons {
                "-symbolic"
            } else {
                ""
            }));
    }
}

type Shared = Arc<Mutex<Inputs>>;
type Thread = cxx_qt::CxxQtThread<qobject::SystemTheme>;

/// Recompute the look and hand it to the Qt thread.
fn push(inputs: &Shared, thread: &Thread, change: impl FnOnce(&mut Inputs)) {
    let look = match inputs.lock() {
        Ok(mut i) => {
            change(&mut i);
            i.look()
        }
        Err(_) => return,
    };
    let _ = thread.queue(move |obj| obj.apply(look));
}

/// Wait briefly for a first answer, so the window opens in the right colours.
fn first<T>(fut: impl std::future::Future<Output = Option<T>>) -> Option<T> {
    RUNTIME
        .block_on(async { tokio::time::timeout(Duration::from_millis(300), fut).await })
        .ok()
        .flatten()
}

impl cxx_qt::Initialize for qobject::SystemTheme {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut()
            .set_control_style(cxx_qt_lib::QQuickStyle::name());
        let session = Session::current();
        let mut inputs = Inputs::new(&session);
        if let Some(a) = first(portal::current()) {
            inputs.portal = a;
        }
        if inputs.source == Source::System
            && session.is_kde()
            && let Some(g) = first(portal::kde_globals())
        {
            inputs.kde_globals = g;
        }
        let gtk_theme = if inputs.source == Source::Portal {
            first(portal::gtk_theme())
        } else {
            None
        };
        if gtk_theme.is_some() {
            inputs.gtk = Some(gtk_palettes(&session, gtk_theme.as_deref()));
            inputs.gtk_theme = gtk_theme;
        }
        let hypr = hyprland::running();
        if hypr {
            inputs.hyprland_rounding = first(hyprland::rounding());
        }
        self.as_mut().apply(inputs.look());

        let source = inputs.source;
        let shared: Shared = Arc::new(Mutex::new(inputs));
        let thread = self.qt_thread();

        // Portal: colour scheme, accent and reduced motion, everywhere.
        {
            let (s, t) = (shared.clone(), thread.clone());
            RUNTIME.spawn(portal::watch(move |a| push(&s, &t, |i| i.portal = a)));
        }

        // KDE: live positive/negative colours and animation setting through
        // the Settings portal (works inside Flatpak without kdeglobals mount,
        // #299).
        if source == Source::System && session.is_kde() {
            let (s, t) = (shared.clone(), thread.clone());
            RUNTIME.spawn(portal::watch_kde_globals(move |g| {
                push(&s, &t, |i| i.kde_globals = g);
            }));
        }

        // GTK: the theme's name, when GNOME Tweaks or nwg-look switch it.
        if source == Source::Portal {
            let (s, t, session) = (shared.clone(), thread.clone(), session.clone());
            RUNTIME.spawn(portal::watch_gtk_theme(move |name| {
                let g = gtk_palettes(&session, name.as_deref());
                push(&s, &t, |i| {
                    i.gtk = Some(g);
                    i.gtk_theme = name;
                });
            }));
        }

        // Hyprland: rounding, after every configuration reload (watches the
        // read-only config files inside Flatpak and Snap too, #938).
        if hypr {
            let (s, t) = (shared.clone(), thread.clone());
            RUNTIME.spawn(async move {
                let (tx, mut rx) = tokio::sync::mpsc::channel(1);
                tokio::spawn(hyprland::on_config_reload(move || {
                    let _ = tx.try_send(());
                }));
                while rx.recv().await.is_some() {
                    let r = hyprland::rounding().await;
                    push(&s, &t, |i| i.hyprland_rounding = r);
                }
            });
        }

        // Niri: geometry-corner-radius live watching (works inside Flatpak and
        // Snap via the read-only `niri` config mount).
        if niri::running()
            && let Some(cfg) = niri::config_path()
        {
            let (s, t) = (shared.clone(), thread.clone());
            RUNTIME.spawn(async move {
                use notify::{EventKind, RecursiveMode, Watcher};
                let (tx, mut rx) = tokio::sync::mpsc::channel::<()>(1);
                let watcher =
                    notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                        if let Ok(event) = res
                            && !matches!(event.kind, EventKind::Access(_))
                            && event.paths.iter().any(|p| {
                                p.file_name()
                                    .is_some_and(|n| n == "config.kdl" || n == "niri")
                            })
                        {
                            let _ = tx.try_send(());
                        }
                    });
                if let Ok(mut watcher) = watcher {
                    let parent = cfg.parent().map(Path::to_path_buf);
                    if let Some(ref p) = parent {
                        if p.exists() {
                            let _ = watcher.watch(p, RecursiveMode::NonRecursive);
                        } else if let Some(grand) = p.parent().filter(|g| g.exists()) {
                            let _ = watcher.watch(grand, RecursiveMode::NonRecursive);
                        }
                    }
                    while rx.recv().await.is_some() {
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        while rx.try_recv().is_ok() {}
                        if let Some(ref p) = parent
                            && p.exists()
                        {
                            let _ = watcher.watch(p, RecursiveMode::NonRecursive);
                        }
                        let r = niri::read_rounding();
                        push(&s, &t, |i| i.niri_rounding = r);
                    }
                }
            });
        }

        // Omarchy: the theme folder; COSMIC: cosmic theme configs;
        // KDE (outside Flatpak): kdeglobals fallback; GTK: the person's gtk.css and settings.ini.
        let watched = match source {
            Source::Cosmic => cosmic::cosmic_dir()
                .and_then(|d| {
                    if d.exists() {
                        Some(d)
                    } else {
                        d.parent().filter(|p| p.exists()).map(Path::to_path_buf)
                    }
                })
                .map(|d| vec![d])
                .unwrap_or_default(),
            Source::Omarchy => omarchy::roots()
                .into_iter()
                .filter(|r| r.exists())
                .collect(),
            Source::System if session.is_kde() && !host::sandboxed() => kde::kdeglobals()
                .and_then(|p| p.parent().map(|d| vec![d.to_path_buf()]))
                .unwrap_or_default(),
            Source::Portal => gtk_dirs()
                .into_iter()
                // A folder made later shows up in the one above it.
                .filter_map(|d| {
                    if d.exists() {
                        Some(d)
                    } else {
                        d.parent().filter(|p| p.exists()).map(Path::to_path_buf)
                    }
                })
                .fold(Vec::new(), |mut v, d| {
                    if !v.contains(&d) {
                        v.push(d);
                    }
                    v
                }),
            _ => Vec::new(),
        };
        if !watched.is_empty() {
            watch_files(watched, source, shared, thread, session);
        }
    }
}

/// The folders of the person's `gtk.css` and `settings.ini` (GTK 4 and GTK 3).
fn gtk_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(p) = gtk::user_css().and_then(|p| p.parent().map(Path::to_path_buf)) {
        dirs.push(p);
    }
    for d in gtk::settings_dirs() {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    dirs
}

/// Watch `dirs` and read the theme again after changes settle.
fn watch_files(
    dirs: Vec<PathBuf>,
    source: Source,
    shared: Shared,
    thread: Thread,
    session: Session,
) {
    use notify::{EventKind, RecursiveMode, Watcher};

    let (tx, mut rx) = tokio::sync::mpsc::channel::<()>(1);
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(event) = res
            && !matches!(event.kind, EventKind::Access(_))
        {
            let relevant = match source {
                Source::Cosmic => event.paths.iter().any(|p| {
                    p.to_string_lossy().contains("cosmic")
                        || p.to_string_lossy().contains("CosmicTheme")
                }),
                Source::Omarchy => true,
                Source::Portal => event.paths.iter().any(|p| {
                    p.file_name().is_some_and(|n| {
                        n == "gtk.css" || n == "settings.ini" || n == "gtk-4.0" || n == "gtk-3.0"
                    })
                }),
                _ => event
                    .paths
                    .iter()
                    .any(|p| p.file_name().is_some_and(|n| n == "kdeglobals")),
            };
            if relevant {
                let _ = tx.try_send(());
            }
        }
    });
    let Ok(mut watcher) = watcher else { return };
    for d in &dirs {
        let mode = match source {
            Source::Cosmic if cosmic::cosmic_dir().as_deref() == Some(d.as_path()) => {
                RecursiveMode::Recursive
            }
            Source::Omarchy => RecursiveMode::Recursive,
            _ => RecursiveMode::NonRecursive,
        };
        let _ = watcher.watch(d, mode);
    }

    RUNTIME.spawn(async move {
        let mut watcher = watcher;
        while rx.recv().await.is_some() {
            // A theme switch rewrites many files; read once it is done.
            tokio::time::sleep(Duration::from_millis(150)).await;
            while rx.try_recv().is_ok() {}
            match source {
                Source::Cosmic => {
                    if let Some(d) = cosmic::cosmic_dir().filter(|d| d.exists()) {
                        let _ = watcher.watch(&d, RecursiveMode::Recursive);
                    }
                    let c = cosmic::read();
                    push(&shared, &thread, |i| i.cosmic = c);
                }
                Source::Omarchy => {
                    let p = omarchy::theme_dir().and_then(|d| omarchy::read(&d));
                    if p.is_some() {
                        push(&shared, &thread, |i| i.omarchy = p);
                    }
                }
                Source::Portal => {
                    // A GTK folder may have just been made.
                    for d in gtk_dirs().iter().filter(|d| d.exists()) {
                        let _ = watcher.watch(d, RecursiveMode::NonRecursive);
                    }
                    let name = shared.lock().ok().and_then(|i| i.gtk_theme.clone());
                    let g = gtk_palettes(&session, name.as_deref());
                    // The portal may have switched the theme meanwhile.
                    push(&shared, &thread, |i| {
                        if i.gtk_theme == name {
                            i.gtk = Some(g);
                        }
                    });
                }
                _ => {
                    let g = kde::read();
                    push(&shared, &thread, |i| i.kde_globals = g);
                }
            }
        }
    });
}
