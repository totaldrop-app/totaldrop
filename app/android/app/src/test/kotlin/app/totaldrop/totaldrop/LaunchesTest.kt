// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

package app.totaldrop.totaldrop

import android.content.Intent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** A share that starts the app arrives before Flutter listens (#53), and
 * malformed external intents are ignored safely (#769). */
class LaunchesTest {
    private class BadParcelableSimulatedException(message: String) : RuntimeException(message)

    private class FakeIntent(
        private val actionProvider: () -> String? = { null },
        private val flagsProvider: () -> Int = { 0 },
        private val dataStringProvider: () -> String? = { null },
        override val dataScheme: String? = null,
        override val dataHost: String? = null,
        override val dataPath: String? = null,
        private val streamUriProvider: () -> String? = { null },
        private val streamUrisProvider: () -> List<String?>? = { null },
        private val clipUrisProvider: () -> List<String?> = { emptyList() },
        private val textProvider: () -> CharSequence? = { null },
        private val processTextProvider: () -> CharSequence? = { null },
        private val removeExtrasHandler: () -> Unit = {},
    ) : SharedFiles.IntentSource<String> {
        override val action: String? get() = actionProvider()
        override val flags: Int get() = flagsProvider()
        override val dataString: String? get() = dataStringProvider()
        override fun streamUri(): String? = streamUriProvider()
        override fun streamUris(): List<String?>? = streamUrisProvider()
        override fun clipUris(): List<String?> = clipUrisProvider()
        override fun textExtra(): CharSequence? = textProvider()
        override fun processTextExtra(): CharSequence? = processTextProvider()
        override fun removeTextExtras() = removeExtrasHandler()
    }

    @Test
    fun eventsBeforeListeningAreKeptInOrder() {
        val l = Launches()
        l.send(mapOf("screen" to "send", "copying" to true))
        l.send(mapOf("files" to emptyList<Any>()))
        val got = ArrayList<Map<String, Any>>()
        val before = l.attach { got.add(it) }
        assertEquals(listOf(mapOf("screen" to "send", "copying" to true), mapOf("files" to emptyList<Any>())), before)
        l.send(mapOf("screen" to "receive"))
        assertEquals(listOf(mapOf("screen" to "receive")), got)
    }

    @Test
    fun onlyTheLatestEventsAreKept() {
        val l = Launches()
        repeat(Launches.MAX_WAITING + 4) { l.send(mapOf("n" to it)) }
        val before = l.attach {}
        assertEquals(Launches.MAX_WAITING, before.size)
        assertEquals(mapOf("n" to 4), before.first())
    }

    @Test
    fun afterDetachEventsWaitAgain() {
        val l = Launches()
        l.attach {}
        l.detach()
        l.send(mapOf("screen" to "send"))
        assertEquals(listOf(mapOf("screen" to "send")), l.attach {})
    }

    @Test
    fun takeIgnoresIntentsWhoseExtrasThrowBadParcelable() {
        val launches = Launches()
        val shared = ArrayList<List<String>>()
        val malformed = ArrayList<RuntimeException>()

        // ACTION_SEND whose EXTRA_STREAM and EXTRA_TEXT throw when unparcelled.
        Launches.take(
            intent = FakeIntent(
                actionProvider = { Intent.ACTION_SEND },
                streamUriProvider = { throw BadParcelableSimulatedException("bad stream") },
                textProvider = { throw BadParcelableSimulatedException("bad text") },
            ),
            launches = launches,
            onSharedUris = shared::add,
            onMalformed = malformed::add,
        )

        // ACTION_SEND_MULTIPLE whose EXTRA_STREAM list throws.
        Launches.take(
            intent = FakeIntent(
                actionProvider = { Intent.ACTION_SEND_MULTIPLE },
                streamUrisProvider = { throw BadParcelableSimulatedException("bad list") },
            ),
            launches = launches,
            onSharedUris = shared::add,
            onMalformed = malformed::add,
        )

        // ACTION_PROCESS_TEXT whose extra and removeExtra both throw.
        Launches.take(
            intent = FakeIntent(
                actionProvider = { Intent.ACTION_PROCESS_TEXT },
                processTextProvider = { throw BadParcelableSimulatedException("bad process text") },
                removeExtrasHandler = { throw BadParcelableSimulatedException("bad remove") },
            ),
            launches = launches,
            onSharedUris = shared::add,
            onMalformed = malformed::add,
        )

        // Intent whose top-level getter itself throws a RuntimeException.
        Launches.take(
            intent = FakeIntent(
                actionProvider = { Intent.ACTION_VIEW },
                dataStringProvider = { throw BadParcelableSimulatedException("corrupt data") },
            ),
            launches = launches,
            onSharedUris = shared::add,
            onMalformed = malformed::add,
        )

        assertTrue("malformed intents must emit no launch event", launches.attach {}.isEmpty())
        assertTrue("malformed share intents must not queue a copy", shared.isEmpty())
        assertEquals(1, malformed.size)
    }

    @Test
    fun takeRoutesValidLinksShortcutsTextAndFilesAndSkipsHistory() {
        val launches = Launches()
        val shared = ArrayList<List<String>>()
        var forgot = 0

        // History-reopened intent is ignored.
        Launches.take(
            intent = FakeIntent(
                actionProvider = { Launches.ACTION_SHORTCUT_SEND },
                flagsProvider = { Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY },
            ),
            launches = launches,
            onSharedUris = shared::add,
        )

        // Unrelated HTTPS host is ignored; TotalDrop receive link is accepted.
        Launches.take(
            intent = FakeIntent(
                actionProvider = { Intent.ACTION_VIEW },
                dataStringProvider = { "https://evil.example/r#7-harbor-rocket" },
                dataScheme = "https",
                dataHost = "evil.example",
                dataPath = "/r",
            ),
            launches = launches,
            onSharedUris = shared::add,
        )
        Launches.take(
            intent = FakeIntent(
                actionProvider = { Intent.ACTION_VIEW },
                dataStringProvider = { "https://totaldrop.app/r#7-harbor-rocket" },
                dataScheme = "https",
                dataHost = "totaldrop.app",
                dataPath = "/r",
            ),
            launches = launches,
            onSharedUris = shared::add,
        )

        // Text-only ACTION_SEND delivers text and clears extras even if remove throws.
        Launches.take(
            intent = FakeIntent(
                actionProvider = { Intent.ACTION_SEND },
                textProvider = { "hello" },
                removeExtrasHandler = {
                    forgot += 1
                    throw BadParcelableSimulatedException("cannot remove")
                },
            ),
            launches = launches,
            onSharedUris = shared::add,
        )

        // File share routes URIs to onSharedUris.
        Launches.take(
            intent = FakeIntent(
                actionProvider = { Intent.ACTION_SEND },
                streamUriProvider = { "content://media/1" },
            ),
            launches = launches,
            onSharedUris = shared::add,
        )

        assertEquals(
            listOf(
                mapOf("link" to "https://totaldrop.app/r#7-harbor-rocket"),
                mapOf("screen" to "send", "text" to "hello"),
            ),
            launches.attach {},
        )
        assertEquals(1, forgot)
        assertEquals(listOf(listOf("content://media/1")), shared)
    }
}
