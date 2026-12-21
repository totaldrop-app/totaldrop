// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtTest
import app.totaldrop

// IconButton tints its monochrome icon from Theme.ink / Theme.muted even when
// Theme.fusion is false (Breeze), avoiding stale Kirigami startup colours on
// live light/dark switches (#922).
TestCase {
    id: tc
    name: "IconButton"
    when: windowShown
    width: 200
    height: 120

    property color defaultInk: "#202020"
    property color defaultMuted: "#707070"

    Component {
        id: buttonComponent
        IconButton {
            icon.name: Theme.icon("preferences-system", "configure")
            text: Strings.s.settings
        }
    }

    SignalSpy {
        id: clicks
        signalName: "clicked"
    }

    function initTestCase() {
        defaultInk = Theme.ink
        defaultMuted = Theme.muted
    }

    function init() {
        Theme.ink = defaultInk
        Theme.muted = defaultMuted
        failOnWarning(/.*/)
    }

    function cleanup() {
        Theme.ink = defaultInk
        Theme.muted = defaultMuted
    }

    function makeButton() {
        const btn = createTemporaryObject(buttonComponent, tc)
        verify(btn)
        return btn
    }

    function test_icon_color_follows_live_palette_without_fusion() {
        compare(Theme.fusion, false)
        const btn = makeButton()
        compare(btn.icon.color, Theme.ink)
        verify(!Qt.colorEqual(btn.icon.color, "transparent"))

        // Simulate a live light -> dark switch without recreating the button.
        Theme.ink = "#fcfcfc"
        Theme.muted = "#a1a9b1"
        compare(btn.icon.color, Qt.color("#fcfcfc"))

        btn.enabled = false
        compare(btn.icon.color, Qt.color("#a1a9b1"))
        verify(!Qt.colorEqual(btn.icon.color, "transparent"))

        // Switch back to light while disabled, then re-enable.
        Theme.ink = "#232629"
        Theme.muted = "#7f8c8d"
        compare(btn.icon.color, Qt.color("#7f8c8d"))

        btn.enabled = true
        compare(btn.icon.color, Qt.color("#232629"))
    }

    function test_activates_once_per_key_data() {
        return [
            { tag: "Return", key: Qt.Key_Return },
            { tag: "Enter", key: Qt.Key_Enter },
            { tag: "Space", key: Qt.Key_Space },
        ]
    }

    function test_activates_once_per_key(data) {
        const btn = makeButton()
        clicks.clear()
        clicks.target = btn
        btn.forceActiveFocus()
        verify(btn.activeFocus)
        keyClick(data.key)
        compare(clicks.count, 1)
    }

    function test_return_and_enter_activate_on_press_only_data() {
        return [
            { tag: "Return", key: Qt.Key_Return },
            { tag: "Enter", key: Qt.Key_Enter },
        ]
    }

    function test_return_and_enter_activate_on_press_only(data) {
        const btn = makeButton()
        clicks.clear()
        clicks.target = btn
        btn.forceActiveFocus()
        verify(btn.activeFocus)
        keyPress(data.key)
        compare(clicks.count, 1)
        keyRelease(data.key)
        compare(clicks.count, 1)
    }
}
