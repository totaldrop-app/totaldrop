// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtTest
import app.totaldrop

// Byte sizes and file names keep their own direction and start-edge alignment
// when the interface is right-to-left, while desktop notifications stay free
// of invisible isolate marks (#493).
TestCase {
    id: tc
    name: "RtlLayout"
    visible: true
    when: windowShown
    width: 480
    height: 720
    LayoutMirroring.enabled: Strings.rtl
    LayoutMirroring.childrenInherit: true

    property int ticks: 0
    property var items: []
    property var transfers: []

    Component {
        id: transferComponent
        Transfer {}
    }
    Component {
        id: progressComponent
        TransferProgress {
            width: 360
        }
    }
    Component {
        id: receiveComponent
        ReceivePage {
            width: 480
            height: 720
        }
    }
    Component {
        id: sendComponent
        SendPage {
            width: 480
            height: 720
        }
    }

    function init() {
        failOnWarning(/.*/)
    }

    function cleanup() {
        Strings.rtl = false
        for (let i = 0; i < items.length; i++)
            items[i].destroy()
        items = []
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

    function findLabels(root, pred, out, seen) {
        out = out || []
        seen = seen || []
        if (!root || seen.indexOf(root) >= 0) return out
        seen.push(root)
        if (typeof root.text === "string" && pred(root)) out.push(root)
        if (root.contentItem) findLabels(root.contentItem, pred, out, seen)
        const kids = root.children || []
        for (let i = 0; i < kids.length; i++)
            findLabels(kids[i], pred, out, seen)
        return out
    }

    function test_size_isolates_for_labels_but_plainSize_is_mark_free() {
        const isolated = Strings.size(1500)
        const plain = Strings.plainSize(1500)
        compare(isolated, "\u2068" + plain + "\u2069")
        verify(plain.indexOf("\u2068") < 0 && plain.indexOf("\u2069") < 0,
               "plainSize for notifications must carry no isolate marks")
    }

    function test_transfer_progress_keeps_done_before_total_without_nested_isolates() {
        Strings.rtl = true
        const prog = progressComponent.createObject(tc, { done: 120, total: 500 })
        verify(prog !== null)
        items.push(prog)
        settle()

        const expected = "\u2066" + Strings.size(120) + " / " + Strings.size(500) + "\u2069"
        const labels = findLabels(prog, (l) => l.text.indexOf(" / ") >= 0)
        compare(labels.length, 1)
        compare(labels[0].text, expected)
        verify(labels[0].text.indexOf("\u2068\u2068") < 0,
               "must not nest FSI marks inside Strings.size")
    }

    function test_receive_and_send_file_rows_start_aligned_in_rtl_without_binding_loops() {
        Strings.rtl = true

        const rx = transferComponent.createObject(tc)
        transfers.push(rx)
        rx.role = "receive"
        rx.state = "offer"
        rx.offerFiles = 2
        rx.size = 2048
        rx.offerNames = ["report.pdf", "تقرير.pdf"]

        const rpage = receiveComponent.createObject(tc, { transfer: rx })
        verify(rpage !== null)
        items.push(rpage)
        settle()

        const rxNameLabels = findLabels(rpage, (l) => l.text === "report.pdf")
        verify(rxNameLabels.length >= 1, "ReceivePage offer must display file name")
        const rxLabel = rxNameLabels[0]
        verify(rxLabel.width > 200,
               "ReceivePage file label should span the row width, got " + rxLabel.width)
        compare(rxLabel.effectiveHorizontalAlignment, Text.AlignRight,
                "ReceivePage LTR file name must align to the RTL start edge (right)")

        const tx = transferComponent.createObject(tc)
        transfers.push(tx)
        const spage = sendComponent.createObject(tc, { transfer: tx })
        verify(spage !== null)
        items.push(spage)
        tx.picked(["/tmp/notes.txt"])
        tryVerify(() => {
            const found = findLabels(spage, (l) => l.text === "notes.txt")
            return found.length >= 1 && found[0].width > 200
        })

        const txNameLabels = findLabels(spage, (l) => l.text === "notes.txt")
        const txLabel = txNameLabels[0]
        compare(txLabel.effectiveHorizontalAlignment, Text.AlignRight,
                "SendPage LTR file name must align to the RTL start edge (right)")
        verify(txLabel.parent.width > 200,
               "SendPage ColumnLayout must fill the RowLayout beside the leading icon, got " + txLabel.parent.width)
        const txSizeLabels = findLabels(txLabel.parent, (l) => l !== txLabel)
        compare(txSizeLabels.length, 1, "SendPage row must contain one size label beside the file name")
        compare(txSizeLabels[0].effectiveHorizontalAlignment, Text.AlignRight,
                "SendPage file size must align to the RTL start edge (right)")

        const rxArabicLabels = findLabels(rpage, (l) => l.text === "تقرير.pdf")
        verify(rxArabicLabels.length >= 1, "ReceivePage offer must display Arabic file name")
        compare(rxArabicLabels[0].effectiveHorizontalAlignment, Text.AlignRight,
                "ReceivePage RTL file name must align to the RTL start edge (right)")

        // Switching back to LTR flips alignment back to visual left for both Latin and Arabic names.
        Strings.rtl = false
        settle()
        compare(rxLabel.effectiveHorizontalAlignment, Text.AlignLeft)
        compare(rxArabicLabels[0].effectiveHorizontalAlignment, Text.AlignLeft)
        tryVerify(() => {
            const found = findLabels(spage, (l) => l.text === "notes.txt")
            if (found.length < 1 || found[0].effectiveHorizontalAlignment !== Text.AlignLeft)
                return false
            const sizes = findLabels(found[0].parent, (l) => l !== found[0])
            return sizes.length === 1 && sizes[0].effectiveHorizontalAlignment === Text.AlignLeft
        })
    }
}
