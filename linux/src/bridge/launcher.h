// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The activation token a later launch hands the window (#178, #770), and ending
// the event loop from a signal task (#527).
#pragma once

#include <QtCore/QByteArray>
#include <QtCore/QCoreApplication>
#include <QtCore/QMetaObject>
#include <QtCore/QString>
#include <QtCore/Qt>
#include <QtCore/QtGlobal>
#include <QtGui/QGuiApplication>

namespace totaldrop {

// Qt's Wayland platform plugin reads XDG_ACTIVATION_TOKEN when a window asks
// to be activated, and then unsets it so the compositor allows the existing
// window to come forward under KWin/Hyprland focus-stealing prevention.
//
// Thread-safety invariant (#770): every environment variable read by
// totaldrop-linux Rust code (theme::host, theme::hyprland, theme::gtk,
// theme::Session, settings, desktop::downloads, bridge::texts) is snapshotted
// once in main() before Tokio worker threads or Qt start, so Rust code never
// reads process `environ` concurrently with this GUI-thread qputenv() call.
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

} // namespace totaldrop
