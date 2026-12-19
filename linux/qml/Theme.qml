// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

pragma Singleton
import QtQuick
import app.totaldrop

// The colour roles the screens use, resolved from the desktop.
// With source "system" (Plasma, qt6ct, hyprqt6engine) they are the Qt
// palette itself; otherwise they come from SystemTheme (Omarchy theme, or
// portal colour scheme and accent over Aurora).
QtObject {
    id: t

    readonly property SystemPalette sys: SystemPalette { colorGroup: SystemPalette.Active }
    readonly property string source: SystemTheme.source
    readonly property bool system: source === "system"

    function luma(c) { return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b }

    readonly property color rawRule: Qt.tint(sys.window, Qt.alpha(sys.windowText, 0.16))
    readonly property color rawAccent: sys.accent !== undefined ? sys.accent : sys.highlight
    readonly property bool sysHc: system && highContrast
    readonly property color background: sysHc
        ? SystemTheme.hcBackground(sys.window, sys.button, sys.windowText, sys.placeholderText, rawRule, rawAccent, sys.highlightedText)
        : (system ? sys.window : SystemTheme.background)
    readonly property color raised: sysHc
        ? SystemTheme.hcRaised(sys.window, sys.button, sys.windowText, sys.placeholderText, rawRule, rawAccent, sys.highlightedText)
        : (system ? sys.button : SystemTheme.raised)
    readonly property color ink: sysHc
        ? SystemTheme.hcInk(sys.window, sys.button, sys.windowText, sys.placeholderText, rawRule, rawAccent, sys.highlightedText)
        : (system ? sys.windowText : SystemTheme.ink)
    readonly property color muted: sysHc
        ? SystemTheme.hcMuted(sys.window, sys.button, sys.windowText, sys.placeholderText, rawRule, rawAccent, sys.highlightedText)
        : (system ? sys.placeholderText : SystemTheme.muted)
    readonly property color rule: sysHc
        ? SystemTheme.hcRule(sys.window, sys.button, sys.windowText, sys.placeholderText, rawRule, rawAccent, sys.highlightedText)
        : (system ? rawRule : SystemTheme.rule)
    readonly property color accent: system ? rawAccent : SystemTheme.accent
    readonly property color accentText: sysHc
        ? SystemTheme.hcAccentText(sys.window, sys.button, sys.windowText, sys.placeholderText, rawRule, rawAccent, sys.highlightedText)
        : (system ? sys.highlightedText : SystemTheme.accentText)
    readonly property color success: SystemTheme.success
    readonly property color error: SystemTheme.error
    readonly property bool dark: system ? luma(background) < 0.5 : SystemTheme.dark

    readonly property int radius: SystemTheme.radius
    readonly property int controlRadius: SystemTheme.controlRadius
    readonly property bool highContrast: SystemTheme.highContrast
    readonly property int borderWidth: highContrast ? 2 : 1
    readonly property bool reducedMotion: SystemTheme.reducedMotion

    // A freedesktop icon name in the form that takes the text colour:
    // `-symbolic` for GTK themes; under Plasma, Breeze's own name if it
    // differs (`kdeName`).
    readonly property bool breeze: SystemTheme.iconSuffix === ""
    function icon(name, kdeName) {
        if (breeze) return kdeName || name
        return name + SystemTheme.iconSuffix
    }

    // Spacing scale of the design system.
    readonly property int s8: 8
    readonly property int s16: 16
    readonly property int s24: 24
    readonly property int s40: 40

    // The widest a page's content grows; a wider window centres it.
    readonly property int contentWidth: 560
    // Width of a page's content in a window `w` wide, with the side margins.
    function columnWidth(w) { return Math.min(w - 2 * s24, contentWidth) }

    // Behind a modal dialog. Plasma's control style dims (and fades) on
    // its own; Fusion's shade is too faint to see, so it gets this one.
    readonly property bool fusion: SystemTheme.controlStyle === "Fusion"
    readonly property Component dim: Component { Rectangle { color: Qt.rgba(0, 0, 0, t.dark ? 0.5 : 0.3) } }

    // The Beam Drop mark keeps its Monochrome Ink colours in every theme (ADR 0030).
    readonly property color mark: dark ? "#F2F4F8" : "#14161D"
    // The inverse check drawn inside the unified Done droplet.
    readonly property color markOn: dark ? "#14161D" : "#FFFFFF"
}
