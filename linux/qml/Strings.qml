// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

pragma Singleton
import QtQuick
import app.totaldrop

// Interface text in the desktop's language and region. The strings live in
// l10n/app, shared with the Android app; Texts (Rust, totaldrop-l10n)
// chooses the language, plurals and number formats (ADR 0008).
QtObject {
    // Every plain string by key: Strings.s.sendTitle.
    readonly property var s: JSON.parse(Texts.strings)
    // Right-to-left language: Main.qml mirrors the layout.
    readonly property bool rtl: Texts.rtl
    // Some text in this language is an unreviewed draft translation.
    readonly property bool draft: Texts.draft

    // A message with arguments: numbers are counts (they choose the plural
    // and are written in the region's digits), strings are inserted as text.
    function f(key, args) {
        return Texts.format(key, JSON.stringify(args || {}))
    }

    // "1,5 MB" in the region's format, without bidi marks, for desktop
    // notifications where external daemons (Plasma/mako/dunst) render plain text (#493).
    function plainSize(bytes) {
        return Texts.bytes(bytes)
    }

    // "1,5 MB" in the region's format, direction-isolated so right-to-left
    // labels do not reorder the number and unit (#493).
    function size(bytes) {
        return "\u2068" + Texts.bytes(bytes) + "\u2069"
    }

    // "50%", "%50" or "50 %" in the region's format, rounded down (#491).
    function percent(done, total) {
        return Texts.percent(done, total)
    }

    // A name from the other side, with hidden direction characters shown.
    function name(text) {
        return Texts.reveal(text)
    }

    // Slice `text` to at most `max` UTF-16 code units without splitting a
    // surrogate pair (#770).
    function truncate(text, max) {
        if (text.length <= max) return text
        const end = max > 0 && (text.charCodeAt(max - 1) & 0xFC00) === 0xD800 ? max - 1 : max
        return text.slice(0, end)
    }
}
