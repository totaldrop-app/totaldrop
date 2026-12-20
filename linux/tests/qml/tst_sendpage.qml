// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtTest
import app.totaldrop

Item {
    id: stage
    width: 480
    height: 960

    Transfer {
        id: sharedTransfer
    }

    Component {
        id: pageBox
        SendPage {
            width: 480
            height: 960
        }
    }

    TestCase {
        name: "SendPageClipboardDraft"
        when: windowShown

        function init() {
            Strings.rtl = false
            sharedTransfer.reset()
            failOnWarning(/.*/)
        }

        function make(props) {
            const p = props || {}
            p.transfer = sharedTransfer
            const page = createTemporaryObject(pageBox, stage, p)
            verify(page !== null)
            waitForRendering(page)
            return page
        }

        function test_pasteClipboardKeepsStagedFilesInFileMode() {
            const page = make({ initialFiles: ["/tmp/example.txt"] })
            compare(page.mode, "files")
            compare(page.hasInput, true)
            compare(page.filesNotice, "")

            page.pasteClipboard()
            compare(page.mode, "files")
            compare(page.hasInput, true)
            compare(page.pasteWhenActive, false)
            compare(page.filesNotice, Strings.s.sendClipboardFilesKept)
        }

        function test_deferredPasteSkipsWhenFilesAreStaged() {
            const page = make({})
            compare(page.mode, "files")

            page.pasteWhenActive = true
            page.add(["/tmp/staged.txt"])
            compare(page.hasInput, true)
            // Emulate deferred paste callback guard used by onActiveChanged.
            if (!page.hasInput) page.pasteClipboard()
            compare(page.mode, "files")
            compare(page.hasInput, true)
            compare(page.filesNotice, "")
        }

        function test_emptyPagePasteClipboardSwitchesToTextMode() {
            const page = make({})
            compare(page.mode, "files")
            compare(page.hasInput, false)

            page.pasteClipboard()
            compare(page.mode, "text")
            compare(page.filesNotice, "")
        }
    }
}
