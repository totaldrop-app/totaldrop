// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtQuick.Controls
import QtTest
import app.totaldrop

// Security regressions for SendPage and ResultPanel (#770):
// - JSON describe() prevents tab-delimiter injection in file names
// - File name labels use PlainText and reveal Bidi/control characters
// - Outgoing text surfaces the T17 hidden-character notice
// - Read-only bigText previews cannot be desynchronized via pasteText()
// - ResultPanel renders body and detail as PlainText
TestCase {
    id: tc
    name: "Security"
    visible: true
    when: windowShown
    width: 480
    height: 720

    property int ticks: 0
    property var created: []
    property var transfers: []

    Component {
        id: transferComponent
        Transfer {
            property string fakeClipboard: ""
            property int fakeShownLimit: 12
            function clipboardText() { return fakeClipboard }
            function shownChars() { return fakeShownLimit }
        }
    }
    Component {
        id: sendComponent
        SendPage {
            width: 480
            height: 720
        }
    }
    Component {
        id: resultComponent
        ResultPanel {
            width: 480
            height: 720
        }
    }

    function init() {
        failOnWarning(/.*/)
    }

    function cleanup() {
        for (let i = 0; i < created.length; i++)
            created[i].destroy()
        created = []
        settle()
    }

    function cleanupTestCase() {
        for (let i = 0; i < transfers.length; i++)
            transfers[i].destroy()
        transfers = []
    }

    function settle() {
        const next = ticks + 1
        Qt.callLater(() => { ticks = next })
        tryCompare(tc, "ticks", next)
    }

    function forEachItem(item, fn, seen) {
        if (!item) return
        seen = seen || []
        if (seen.indexOf(item) >= 0) return
        seen.push(item)
        fn(item)
        if (item.contentItem) forEachItem(item.contentItem, fn, seen)
        const kids = item.children || []
        for (let i = 0; i < kids.length; i++)
            forEachItem(kids[i], fn, seen)
    }

    function openSend() {
        const xfer = transferComponent.createObject(tc)
        verify(xfer)
        transfers.push(xfer)
        const page = sendComponent.createObject(tc, { transfer: xfer })
        verify(page)
        created.push(page)
        settle()
        settle()
        return { xfer: xfer, page: page }
    }

    function test_send_file_list_handles_tabs_html_and_bidi_as_plain_text() {
        const ctx = openSend()
        const tricky = "/tmp/a\t9999\t1<b>\u202Egpj.exe"
        ctx.page.add([tricky])
        settle()

        // JSON describe() keeps bytes = 10 rather than parsing "9999" from the name.
        compare(ctx.page.totalBytes, 10)
        compare(ctx.page.counting, false)

        let matched = null
        tryVerify(() => {
            forEachItem(ctx.page, (item) => {
                if (typeof item.text === "string" && item.text.indexOf("<b>") >= 0)
                    matched = item
            })
            return matched !== null
        }, 2000, "file name label was rendered")
        compare(matched.textFormat, Text.PlainText)
        verify(matched.text.indexOf("<U+202E>") >= 0, "Bidi RLO is revealed")
        verify(matched.text.indexOf("\u202E") < 0, "raw Bidi RLO is not rendered")
    }

    function test_send_text_shows_hidden_char_notice() {
        const ctx = openSend()
        ctx.page.mode = "text"
        ctx.xfer.fakeClipboard = "safe\u202Etxt"
        ctx.page.pasteText()
        settle()

        let notice = null
        forEachItem(ctx.page, (item) => {
            if (item.text === Strings.s.sendTextHidden)
                notice = item
        })
        verify(notice !== null, "sendTextHidden label exists")
        compare(notice.visible, true)

        ctx.page.clearText()
        settle()
        compare(notice.visible, false)
    }

    function test_big_text_stays_synchronized_across_pastes() {
        const ctx = openSend()
        ctx.page.mode = "text"

        // First paste exceeds fakeShownLimit (12), switching to read-only bigText.
        ctx.xfer.fakeClipboard = "0123456789abcdef"
        ctx.page.pasteText()
        settle()
        compare(ctx.page.bigText, "0123456789abcdef")
        compare(ctx.page.outgoing, "0123456789abcdef")

        // A second short Ctrl+V must not mutate the read-only preview or desync outgoing.
        ctx.xfer.fakeClipboard = "INJECT"
        ctx.page.pasteText()
        settle()
        compare(ctx.page.bigText, "0123456789abcdef")
        compare(ctx.page.outgoing, "0123456789abcdef")

        // Clearing and pasting two medium chunks that cross fakeShownLimit promotes to bigText.
        ctx.page.clearText()
        ctx.xfer.fakeClipboard = "12345678"
        ctx.page.pasteText()
        ctx.xfer.fakeClipboard = "abcdefgh"
        ctx.page.pasteText()
        settle()
        compare(ctx.page.bigText, "12345678abcdefgh")
        compare(ctx.page.outgoing, "12345678abcdefgh")
    }

    function test_result_panel_uses_plain_text_for_body_and_detail() {
        const panel = resultComponent.createObject(tc, {
            success: false,
            title: "Failed",
            body: "<b>not html</b>",
            detail: "<img src=x>\u202Eevil",
        })
        verify(panel)
        created.push(panel)
        settle()

        let bodyLabel = null
        let detailArea = null
        forEachItem(panel, (item) => {
            if (item.text === "<b>not html</b>")
                bodyLabel = item
            if (typeof item.text === "string" && item.text.indexOf("<img src=x>") >= 0)
                detailArea = item
        })
        verify(bodyLabel !== null, "body label found")
        compare(bodyLabel.textFormat, Text.PlainText)
        verify(detailArea !== null, "detail TextArea found")
        compare(detailArea.textFormat, TextEdit.PlainText)
        verify(detailArea.text.indexOf("<U+202E>") >= 0)
    }
}
