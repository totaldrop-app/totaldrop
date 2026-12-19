// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import QtQuick
import QtQuick.Controls
import app.totaldrop

ApplicationWindow {
    id: win

    title: "TotalDrop"
    width: 480
    height: 720
    minimumWidth: 400
    minimumHeight: 600
    visible: true
    color: Theme.background

    // Right-to-left languages mirror the whole layout. The code and the
    // verification words opt out where they are shown (ADR 0008).
    LayoutMirroring.enabled: Strings.rtl
    LayoutMirroring.childrenInherit: true

    // Outside Plasma (and qt6ct / hyprqt6engine) the controls take their
    // colours from the desktop theme through the window palette, re-applied
    // whenever the theme changes. Under those, the Qt palette already is the
    // desktop theme: it is left alone.
    property bool paletteOverridden: false
    function applyPalette() {
        const p = win.palette
        if (Theme.system && !Theme.highContrast) {
            if (!win.paletteOverridden) return
            const s = Theme.sys
            p.window = s.window
            p.windowText = s.windowText
            p.base = s.base
            p.alternateBase = s.alternateBase
            p.text = s.text
            p.button = s.button
            p.buttonText = s.buttonText
            p.brightText = s.brightText
            p.highlight = s.highlight
            p.highlightedText = s.highlightedText
            p.accent = s.accent !== undefined ? s.accent : s.highlight
            p.placeholderText = s.placeholderText
            p.link = s.link
            p.mid = s.mid
            p.midlight = s.midlight
            p.light = s.light
            p.dark = s.dark
            p.shadow = s.shadow
            p.toolTipBase = s.toolTipBase
            p.toolTipText = s.toolTipText
            win.paletteOverridden = false
            return
        }
        p.window = Theme.background
        p.windowText = Theme.ink
        p.base = Theme.background
        p.alternateBase = Theme.raised
        p.text = Theme.ink
        p.button = Theme.raised
        p.buttonText = Theme.ink
        p.brightText = Theme.accentText
        p.highlight = Theme.accent
        p.highlightedText = Theme.accentText
        p.accent = Theme.accent
        p.placeholderText = Theme.muted
        p.link = Theme.accent
        p.mid = Theme.rule
        p.midlight = Qt.tint(Theme.raised, Qt.alpha(Theme.ink, 0.06))
        p.light = Qt.tint(Theme.raised, Qt.alpha(Theme.ink, 0.12))
        p.dark = Qt.tint(Theme.background, Qt.alpha(Theme.ink, 0.3))
        p.shadow = Qt.rgba(0, 0, 0, 0.5)
        p.toolTipBase = Theme.raised
        p.toolTipText = Theme.ink
        // Disabled controls read as disabled.
        p.disabled.windowText = Theme.muted
        p.disabled.text = Theme.muted
        p.disabled.buttonText = Theme.muted
        p.disabled.highlight = Theme.rule
        p.disabled.highlightedText = Theme.muted
        win.paletteOverridden = true
    }
    readonly property string paletteKey: [Theme.system, Theme.background, Theme.raised, Theme.ink,
        Theme.muted, Theme.rule, Theme.accent, Theme.accentText, Theme.highContrast].join()
    onPaletteKeyChanged: applyPalette()
    Component.onCompleted: applyPalette()

    Transfer { id: xfer }

    // What the command line asks for, and what a later launch hands this
    // window (#178): a TotalDrop link (from a QR, the browser or the file
    // manager) opens Receive with the code filled in; files ("Open with
    // TotalDrop") open Send with them listed; otherwise --screen=… opens
    // that screen. Launcher has already made paths absolute.
    Launcher {
        id: launcherObj
        onOpened: (args) => {
            win.raiseWindow()
            win.openArgs(args)
        }
    }

    function raiseWindow() {
        if (win.visibility === Window.Minimized || win.visibility === Window.Hidden) win.showNormal()
        win.raise()
        win.requestActivate()
    }

    // Requests that came while a transfer was under way or its result was
    // on screen, shown once the window is back to idle: nothing the person
    // is doing is interrupted, and nothing asked for is lost.
    property var waiting: []
    Connections {
        target: xfer
        function onStateChanged() {
            if (xfer.state !== "idle" || win.waiting.length === 0) return
            const w = win.waiting
            win.waiting = []
            Qt.callLater(() => { for (const args of w) win.openArgs(args) })
        }
    }

    function openArgs(args) {
        if (xfer.state !== "idle") {
            // Bounded: each launch adds one.
            if (win.waiting.length < 16) win.waiting = win.waiting.concat([args])
            return
        }
        let code = ""
        for (const a of args) {
            if (a.startsWith("--")) continue
            code = xfer.codeFromLink(a)
            if (code !== "") break
        }
        const files = args.filter(a => a.startsWith("/"))
        const unreadable = args.indexOf("--flatpak-unreadable") >= 0
        const screens = new Map([
            ["--screen=send", sendPage],
            ["--screen=receive", receivePage],
            ["--screen=settings", settingsPage],
        ])
        let page = null
        for (const a of args) if (screens.has(a)) page = screens.get(a)
        // A TotalDrop link opens Receive; an unreadable path in the same mixed
        // launch is not shown there because Receive has no file-drop notice.
        if (code !== "") show(receivePage, { initialCode: code })
        else if (files.length > 0 || unreadable) show(sendPage, { initialFiles: files, flatpakUnreadable: unreadable })
        // "Send clipboard": Send with the clipboard's text filled in (#326).
        else if (args.indexOf("--screen=clipboard") >= 0) show(sendPage, { pasteOnOpen: true })
        else if (page) show(page, {})
    }

    // Open `page` with `props`. There is at most one screen of each kind:
    // files join the Send list already open, a code goes into the Receive
    // screen already open. Screens with something listed, typed or not yet
    // saved are never closed: the screen asked for opens over them, so Back
    // returns to them.
    function show(page, props) {
        const kinds = new Map([[sendPage, SendPage], [receivePage, ReceivePage], [settingsPage, SettingsPage]])
        const kind = kinds.get(page)
        let at = -1
        for (let i = 1; i < stack.depth; i++) if (stack.get(i) instanceof kind) at = i
        let inputAbove = false
        for (let i = Math.max(at, 0) + 1; i < stack.depth; i++) if (stack.get(i).hasInput) inputAbove = true
        if (at >= 0) {
            const open = stack.get(at)
            if (props.initialFiles && props.initialFiles.length > 0) open.add(props.initialFiles)
            if (props.flatpakUnreadable) open.showFlatpakUnreadable()
            if (props.initialCode) open.useCode(props.initialCode)
            if (props.pasteOnOpen) open.pasteClipboard()
            // Brought up unless that would close a screen with input; then
            // it waits under it, filled in.
            if (!inputAbove) stack.pop(open, StackView.Immediate)
            return
        }
        // Close what is above the last screen with input, then open.
        let keep = 0
        for (let i = 1; i < stack.depth; i++) if (stack.get(i).hasInput) keep = i
        stack.pop(stack.get(keep), StackView.Immediate)
        stack.push(page, props, StackView.Immediate)
    }

    StackView {
        id: stack
        anchors.fill: parent
        initialItem: HomePage {
            onSend: stack.push(sendPage)
            onReceive: stack.push(receivePage)
            onSettings: stack.push(settingsPage)
        }
        Component.onCompleted: Qt.callLater(() => win.openArgs(launcherObj.startArgs()))
    }

    Component {
        id: sendPage
        SendPage { transfer: xfer; onClose: stack.pop(); onAskCancel: stopDialog.open() }
    }
    Component {
        id: receivePage
        ReceivePage { transfer: xfer; launcher: launcherObj; onClose: stack.pop(); onAskCancel: stopDialog.open() }
    }
    Component {
        id: settingsPage
        SettingsPage { transfer: xfer; launcher: launcherObj; onClose: stack.pop() }
    }

    Dialog {
        id: stopDialog
        anchors.centerIn: parent
        modal: true
        Component.onCompleted: if (Theme.fusion) Overlay.modal = Theme.dim
        title: Strings.s.cancelTransferTitle
        // A fixed text width: wrapped text in a self-sizing popup loops.
        contentWidth: Math.min(380, win.width - 4 * Theme.s24)
        Label {
            width: stopDialog.contentWidth
            text: Strings.s.cancelTransferBody
            wrapMode: Text.Wrap
            color: Theme.ink
        }
        footer: DialogButtonBox {
            SecondaryButton { text: Strings.s.keepGoing; DialogButtonBox.buttonRole: DialogButtonBox.RejectRole }
            SecondaryButton { text: Strings.s.stop; DialogButtonBox.buttonRole: DialogButtonBox.DestructiveRole
                     onClicked: { xfer.cancel(); stopDialog.close() } }
        }
    }

    // Tell the person when a transfer ends while the window is in the background.
    Connections {
        target: xfer
        function onStateChanged() {
            // The stop question is moot once the transfer has ended; left
            // open, Enter would go to the result screen under it.
            if (["done", "failed", "declined", "idle"].indexOf(xfer.state) >= 0) stopDialog.close()
            if (win.active) return
            const send = xfer.role === "send"
            // A text itself never goes into a notification: notifications
            // are kept and shown where others may see them.
            if (xfer.state === "done" && xfer.isText && send && xfer.filesFailed > 0)
                xfer.notify("TotalDrop", Strings.s.errorTextDamaged)
            else if (xfer.state === "done" && xfer.isText)
                xfer.notify(send ? Strings.s.sendDone : Strings.s.receiveTextDone,
                                send ? Strings.s.sendTextDone : Strings.plainSize(xfer.size))
            else if (xfer.state === "done")
                xfer.notify(send ? Strings.s.sendDone : Strings.s.receiveDone,
                                send ? Strings.f("sendDoneBody", { count: xfer.filesOk })
                                     : Strings.f("receiveSaveTo", { folder: xfer.savedTo }))
            else if (xfer.state === "failed" || xfer.state === "declined")
                xfer.notify("TotalDrop", Strings.s["error" + (xfer.errorKind || "Other")])
            else if (xfer.state === "offer" && xfer.isText)
                xfer.notify(Strings.s.receiveOfferText, Strings.plainSize(xfer.size))
            else if (xfer.state === "offer")
                xfer.notify(Strings.s.receiveOffer,
                                Strings.f("receiveOfferSummary", { files: xfer.offerFiles, size: Strings.plainSize(xfer.size) }))
        }
    }
}
