// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The activation token a later launch hands the window (#178, #770), ending
// the event loop from a signal task (#527), and opening a confirmed web link
// in the desktop's browser (#54).
#pragma once

#include <cstdint>

#include <QtCore/QByteArray>
#include <QtCore/QCoreApplication>
#include <QtCore/QMetaObject>
#include <QtCore/QString>
#include <QtCore/QUrl>
#include <QtCore/Qt>
#include <QtCore/QtGlobal>
#include <QtGui/QDesktopServices>
#include <QtGui/QGuiApplication>
#include <QtGui/QWindow>

namespace totaldrop {

// Qt's Wayland platform plugin reads XDG_ACTIVATION_TOKEN when a window asks
// to be activated, and then unsets it so the compositor allows the existing
// window to come forward under KWin/Hyprland focus-stealing prevention.
//
// Thread-safety invariant (#770): every environment variable read by
// TotalDrop's own Rust startup code (theme::host, theme::hyprland, theme::gtk,
// theme::Session, settings, desktop::downloads, bridge::texts) is snapshotted
// once in main() before Tokio worker threads or Qt start, avoiding concurrent
// reads from TotalDrop code during this GUI-thread qputenv() call (third-party
// callers such as zbus::Connection::session() still look up
// DBUS_SESSION_BUS_ADDRESS when opening a session bus connection).
// Only called on Wayland so non-Wayland sessions never leave a stray variable
// for child processes to inherit.
inline void set_activation_token(const QString &token)
{
    if (!token.isEmpty() && QGuiApplication::platformName().startsWith(QLatin1String("wayland")))
        qputenv("XDG_ACTIVATION_TOKEN", token.toUtf8());
}

// Ask the application's event loop to end from any thread, so a termination
// signal runs the window's transfer stop and router port release (#527).
inline void quit_application()
{
    if (QCoreApplication *app = QCoreApplication::instance())
        QMetaObject::invokeMethod(app, [] { QCoreApplication::quit(); }, Qt::QueuedConnection);
}

// X11 window ID of the focused (or first visible) TotalDrop window, or 0 on
// Wayland / headless, so GlobalShortcuts portal dialogs can parent to it
// (#54). Wayland xdg-foreign-v2 parenting and fresh xdg-activation-v1 tokens
// live in `wayland_parent.h` (#631).
inline std::uint64_t parent_x11_xid()
{
    if (QGuiApplication::platformName() != QLatin1String("xcb"))
        return 0;
    QWindow *window = QGuiApplication::focusWindow();
    if (!window) {
        for (QWindow *top : QGuiApplication::topLevelWindows()) {
            if (top && top->isVisible()) {
                window = top;
                break;
            }
        }
    }
    return window ? static_cast<std::uint64_t>(window->winId()) : 0;
}

// Checks with QUrl::StrictMode (RFC 3986) that `url` is a valid http(s)
// web address with a non-empty host and no userinfo (#54).
inline bool valid_strict_web_url(const QString &url)
{
    const QUrl qurl(url, QUrl::StrictMode);
    return qurl.isValid()
        && (qurl.scheme() == QStringLiteral("https") || qurl.scheme() == QStringLiteral("http"))
        && !qurl.host().isEmpty()
        && qurl.userInfo().isEmpty();
}

// Opens a single http(s) URL that Rust (`rfc3986_web_url`) has already
// validated and RFC 3986-encoded (#54).
inline bool open_web_url_cpp(const QString &url)
{
    if (!valid_strict_web_url(url))
        return false;
    return QDesktopServices::openUrl(QUrl(url, QUrl::StrictMode));
}

} // namespace totaldrop
