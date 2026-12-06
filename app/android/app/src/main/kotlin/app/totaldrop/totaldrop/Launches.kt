// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

package app.totaldrop.totaldrop

import android.content.Intent

/**
 * Events for the Dart side (a share, a shortcut), kept until it listens:
 * the share that starts the app arrives before Flutter has drawn anything.
 * Used on the main thread only.
 */
class Launches {
    private val waiting = ArrayList<Map<String, Any>>()
    private var listener: ((Map<String, Any>) -> Unit)? = null

    fun send(event: Map<String, Any>) {
        val l = listener
        if (l != null) {
            l(event)
        } else {
            if (waiting.size == MAX_WAITING) waiting.removeAt(0)
            waiting.add(event)
        }
    }

    /** Starts delivering to [l]; returns what came before, oldest first. */
    fun attach(l: (Map<String, Any>) -> Unit): List<Map<String, Any>> {
        listener = l
        val before = ArrayList(waiting)
        waiting.clear()
        return before
    }

    fun detach() {
        listener = null
    }

    companion object {
        // Far more than a person shares before the app listens, a second at
        // most; a share is two events.
        const val MAX_WAITING = 256

        // The launcher shortcuts (res/xml/shortcuts.xml).
        const val ACTION_SHORTCUT_SEND = "app.totaldrop.action.SEND"
        const val ACTION_SHORTCUT_RECEIVE = "app.totaldrop.action.RECEIVE"
        const val ACTION_SHORTCUT_CLIPBOARD = "app.totaldrop.action.SEND_CLIPBOARD"

        /** The two forms of a receive link (#445); the manifest's filters let
         * only these in, and an explicit intent is checked here as well. The
         * code itself is read in Rust (TransferCode::from_link). */
        internal fun isReceiveLink(scheme: String?, host: String?, path: String?): Boolean =
            (scheme == "totaldrop" && host == "r") ||
                (scheme == "https" && host == "totaldrop.app" && path == "/r")

        private fun forgetText(intent: SharedFiles.IntentSource<*>) {
            try {
                intent.removeTextExtras()
            } catch (_: RuntimeException) {
                // Corrupt extra bundle: nothing safe to remove.
            }
        }

        /** Routes a launch, shortcut, receive link, or share intent into
         * [launches] / [onSharedUris], absorbing malformed-extra exceptions
         * so an exported `singleTask` activity never crashes on untrusted
         * intents (#769). */
        internal fun <U> take(
            intent: SharedFiles.IntentSource<U>,
            launches: Launches,
            onSharedUris: (List<U>) -> Unit,
            onMalformed: (RuntimeException) -> Unit = {},
        ) {
            try {
                // Reopened from Recents: the share was handled when it came.
                if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
                when (intent.action) {
                    ACTION_SHORTCUT_SEND -> launches.send(mapOf("screen" to "send"))
                    ACTION_SHORTCUT_RECEIVE -> launches.send(mapOf("screen" to "receive"))
                    ACTION_SHORTCUT_CLIPBOARD -> launches.send(mapOf("screen" to "clipboard"))
                    // A receive link, totaldrop://r/ or https://totaldrop.app/r
                    // (#445): the Dart side reads the code out of it, strictly,
                    // through the Rust core. The activity is exported, so an
                    // explicit intent can skip the filters: only their links are
                    // taken.
                    Intent.ACTION_VIEW -> intent.dataString
                        ?.takeIf { isReceiveLink(intent.dataScheme, intent.dataHost, intent.dataPath) }
                        ?.let { launches.send(mapOf("link" to it)) }
                    Intent.ACTION_SEND, Intent.ACTION_SEND_MULTIPLE -> {
                        val uris = SharedFiles.urisOf(intent)
                        if (SharedFiles.isTextOnly(intent, uris)) {
                            // A text shared from another app (#326): sent as a text.
                            SharedFiles.sharedText(intent)?.let { text ->
                                launches.send(mapOf("screen" to "send", "text" to text))
                            }
                            forgetText(intent)
                            return
                        }
                        if (uris.isEmpty()) return
                        onSharedUris(uris)
                    }
                    // Text selected in another app, sent from its selection menu
                    // (#326). Nothing is given back to that app.
                    Intent.ACTION_PROCESS_TEXT -> {
                        SharedFiles.processedText(intent)?.let {
                            launches.send(mapOf("screen" to "send", "text" to it))
                        }
                        forgetText(intent)
                    }
                }
            } catch (e: RuntimeException) {
                // Exported singleTask activity: malformed Parcelable extras from
                // another app must never crash the process or abort a live transfer.
                onMalformed(e)
            }
        }
    }
}
