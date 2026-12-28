// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

package app.totaldrop.totaldrop

import android.content.Intent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.nio.file.Files
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

/** Which shared URIs are read, and the names their copies get (#53, #769). */
class SharedFilesTest {
    private val own = "app.totaldrop"

    private val ownUid = 10_123
    private val media = "com.android.providers.media.module"

    private fun ok(
        scheme: String?,
        authority: String?,
        pkg: String? = media,
        uid: Int? = 10_050,
    ) = SharedFiles.acceptable(scheme, authority, pkg, uid, own, ownUid)

    @Test
    fun otherAppsContentUrisAreRead() {
        assertTrue(ok("content", "com.android.providers.media.documents"))
        assertTrue(ok("content", "media"))
        // Another app whose name merely starts like ours.
        assertTrue(ok("content", "app.totaldropper.files", "app.totaldropper"))
    }

    /** Any app can put any URI into a share intent: one naming TotalDrop's
     * own files (its device key among them) must not be sent. */
    @Test
    fun ownFilesAndFileUrisAreNot() {
        assertFalse(ok("file", ""))
        assertFalse(ok("file", null))
        assertFalse(ok("content", null))
        assertFalse(ok("CONTENT", "media"))
        assertFalse(ok("android.resource", "com.x"))
        // Served by TotalDrop itself, whatever the authority is called.
        assertFalse(ok("content", "$own.flutter.share_provider", own, ownUid))
        assertFalse(ok("content", "$own.fileprovider", own, ownUid))
        assertFalse(ok("content", "dev.fluttercommunity.plus.share", own, ownUid))
        // Same process, another package name (a shared UID).
        assertFalse(ok("content", "x.files", "x", ownUid))
        // Nothing serves it: nothing to read.
        assertFalse(ok("content", "gone.provider", null, null))
    }

    /** content://0@authority reaches the provider of authority for user 0:
     * the prefix must not hide TotalDrop's own provider. */
    @Test
    fun aUserPrefixIsRefused() {
        assertFalse(ok("content", "0@$own.fileprovider"))
        assertFalse(ok("content", "0@media"))
        assertFalse(ok("content", "@media"))
    }

    @Test
    fun namesStayInsideTheirFolder() {
        assertEquals("passwd", SharedFiles.safeName("../../etc/passwd", 0))
        assertEquals("b.txt", SharedFiles.safeName("a\\b.txt", 0))
        assertEquals("file-1", SharedFiles.safeName("..", 0))
        assertEquals("file-3", SharedFiles.safeName("/", 2))
        assertEquals("file-1", SharedFiles.safeName(null, 0))
        assertEquals("file-2", SharedFiles.safeName("   ", 1))
        // A hidden name would hide the copy, and the received file.
        assertEquals("bashrc", SharedFiles.safeName(".bashrc", 0))
    }

    @Test
    fun hiddenCharactersAreDropped() {
        assertEquals("ab.txt", SharedFiles.safeName("a\u0000b.txt", 0))
        assertEquals("line.txt", SharedFiles.safeName("li\nne.txt", 0))
        // Right-to-left override: "photo‮gpj.exe" would read as photoexe.jpg.
        assertEquals("photogpj.exe", SharedFiles.safeName("photo‮gpj.exe", 0))
        assertEquals("çiçek 🌸.jpg", SharedFiles.safeName("çiçek 🌸.jpg", 0))
    }

    @Test
    fun longNamesAreCutKeepingTheExtension() {
        val name = SharedFiles.safeName("ğ".repeat(300) + ".jpeg", 0)
        assertTrue(name.endsWith(".jpeg"))
        assertTrue(name.toByteArray(Charsets.UTF_8).size <= SharedFiles.MAX_NAME_BYTES)
        // No half of a surrogate pair is left at the cut.
        val emoji = SharedFiles.safeName("😀".repeat(100), 0)
        assertTrue(emoji.toByteArray(Charsets.UTF_8).size <= SharedFiles.MAX_NAME_BYTES)
        assertEquals(emoji, String(emoji.toByteArray(Charsets.UTF_8), Charsets.UTF_8))
    }

    @Test
    fun numbersNeverMakeANameTooLong() {
        val long = SharedFiles.safeName("a".repeat(400) + ".txt", 0)
        val names = SharedFiles.uniqueNames(listOf(long, long, long))
        assertEquals(3, names.toSet().size)
        for (n in names) {
            assertTrue(n.endsWith(".txt"))
            assertTrue(n.toByteArray(Charsets.UTF_8).size <= SharedFiles.MAX_NAME_BYTES)
        }
        assertTrue(names[1].endsWith(" (2).txt"))
    }

    private val roomy = { Long.MAX_VALUE }

    @Test
    fun aStreamIsCopiedWhole() {
        val data = ByteArray(10_000) { it.toByte() }
        val out = ByteArrayOutputStream()
        val n = SharedFiles.copyStream(ByteArrayInputStream(data), out, ByteArray(4096), { false }, roomy)
        assertEquals(10_000L, n)
        assertTrue(data.contentEquals(out.toByteArray()))
    }

    /** A share dropped while it copies stops at the next block. */
    @Test
    fun aDroppedShareStops() {
        var blocks = 0
        val out = ByteArrayOutputStream()
        val e = assertThrows(SharedFiles.Stopped::class.java) {
            SharedFiles.copyStream(
                ByteArrayInputStream(ByteArray(10_000)), out, ByteArray(1000),
                { ++blocks > 3 }, roomy,
            )
        }
        assertFalse(e.noSpace)
        assertEquals(3000, out.size())
    }

    /** A provider that says nothing, or too little, about the size cannot
     * fill the disk: the copy stops with room to spare. */
    @Test
    fun aFullDiskStopsTheCopy() {
        var free = SharedFiles.SPARE_BYTES + 3000
        val out = ByteArrayOutputStream()
        val e = assertThrows(SharedFiles.Stopped::class.java) {
            SharedFiles.copyStream(
                ByteArrayInputStream(ByteArray(10_000)), out, ByteArray(1000),
                { false }, { free.also { free -= 1000 } },
            )
        }
        assertTrue(e.noSpace)
        assertTrue(out.size() <= 3000)
    }

    @Test
    fun manySameNamesStayUnique() {
        val names = SharedFiles.uniqueNames(List(5000) { "IMG.jpg" })
        assertEquals(5000, names.map { it.lowercase() }.toSet().size)
        assertEquals("IMG (5000).jpg", names.last())
    }

    @Test
    fun sameNamesGetNumbers() {
        assertEquals(
            listOf("a.jpg", "a (2).jpg", "A (3).JPG", "b", "b (2)", "a (2) (2).jpg"),
            SharedFiles.uniqueNames(listOf("a.jpg", "a.jpg", "A.JPG", "b", "b", "a (2).jpg")),
        )
    }

    private class BadParcelableSimulatedException(message: String) : RuntimeException(message)

    private class FakeIntent(
        override val action: String? = null,
        private val streamUriProvider: () -> String? = { null },
        private val streamUrisProvider: () -> List<String?>? = { null },
        private val clipUrisProvider: () -> List<String?> = { emptyList() },
        private val textProvider: () -> CharSequence? = { null },
        private val processTextProvider: () -> CharSequence? = { null },
    ) : SharedFiles.IntentSource<String> {
        override val flags: Int = 0
        override val dataString: String? = null
        override val dataScheme: String? = null
        override val dataHost: String? = null
        override val dataPath: String? = null
        override fun streamUri(): String? = streamUriProvider()
        override fun streamUris(): List<String?>? = streamUrisProvider()
        override fun clipUris(): List<String?> = clipUrisProvider()
        override fun textExtra(): CharSequence? = textProvider()
        override fun processTextExtra(): CharSequence? = processTextProvider()
        override fun removeTextExtras() {}
    }

    @Test
    fun malformedIntentExtrasReturnEmptyOrNull() {
        val badSend = FakeIntent(
            action = Intent.ACTION_SEND,
            streamUriProvider = { throw BadParcelableSimulatedException("corrupt EXTRA_STREAM") },
            textProvider = { throw BadParcelableSimulatedException("corrupt EXTRA_TEXT") },
        )
        assertEquals(emptyList<String>(), SharedFiles.urisOf(badSend))
        assertNull(SharedFiles.sharedText(badSend))
        assertFalse(SharedFiles.isTextOnly(badSend, emptyList()))

        val badSendMultiple = FakeIntent(
            action = Intent.ACTION_SEND_MULTIPLE,
            streamUrisProvider = { throw BadParcelableSimulatedException("corrupt EXTRA_STREAM list") },
        )
        assertEquals(emptyList<String>(), SharedFiles.urisOf(badSendMultiple))

        val badClip = FakeIntent(
            action = Intent.ACTION_SEND,
            streamUriProvider = { "content://media/1" },
            clipUrisProvider = { throw BadParcelableSimulatedException("corrupt ClipData") },
        )
        assertEquals(emptyList<String>(), SharedFiles.urisOf(badClip))

        val badProcessText = FakeIntent(
            action = Intent.ACTION_PROCESS_TEXT,
            processTextProvider = { throw BadParcelableSimulatedException("corrupt EXTRA_PROCESS_TEXT") },
        )
        assertNull(SharedFiles.processedText(badProcessText))

        // Valid intents still extract deduplicated URIs and non-empty text.
        val validMulti = FakeIntent(
            action = Intent.ACTION_SEND_MULTIPLE,
            streamUrisProvider = { listOf("content://media/1", null, "content://media/2") },
            clipUrisProvider = { listOf("content://media/2", "content://media/3") },
        )
        assertEquals(
            listOf("content://media/1", "content://media/2", "content://media/3"),
            SharedFiles.urisOf(validMulti),
        )
        assertEquals("hi", SharedFiles.sharedText(FakeIntent(textProvider = { "hi" })))
        assertNull(SharedFiles.sharedText(FakeIntent(textProvider = { "" })))
        assertEquals("sel", SharedFiles.processedText(FakeIntent(processTextProvider = { "sel" })))
        assertNull(SharedFiles.processedText(FakeIntent(processTextProvider = { "" })))
    }

    private class FakeCanceledException : RuntimeException("canceled")

    private class TestSignal : CopySignal {
        private val canceledLatch = CountDownLatch(1)
        val canceled = AtomicBoolean(false)

        override fun cancel() {
            canceled.set(true)
            canceledLatch.countDown()
        }

        fun awaitCanceled(timeoutSeconds: Long = 5): Boolean =
            canceledLatch.await(timeoutSeconds, TimeUnit.SECONDS)
    }

    private class FakeProvider(
        private val onQuery: (String, TestSignal) -> Pair<String?, Long?>?,
        private val onOpen: (String, TestSignal) -> InputStream?,
    ) : ShareProvider<String> {
        val signals = CopyOnWriteArrayList<TestSignal>()
        val queried = CopyOnWriteArrayList<String>()
        val opened = CopyOnWriteArrayList<String>()
        val loggedErrors = AtomicInteger(0)

        override fun newSignal(): CopySignal = TestSignal().also(signals::add)

        override fun isReadable(uri: String): Boolean = uri.startsWith("content://")

        override fun query(uri: String, signal: CopySignal): Pair<String?, Long?>? {
            queried.add(uri)
            return onQuery(uri, signal as TestSignal)
        }

        override fun fallbackName(uri: String): String? = uri.substringAfterLast('/')

        override fun openInput(uri: String, signal: CopySignal): InputStream? {
            opened.add(uri)
            return onOpen(uri, signal as TestSignal)
        }

        override fun isOperationCanceled(e: Throwable): Boolean = e is FakeCanceledException

        override fun logCopyFailure(e: Exception) {
            loggedErrors.incrementAndGet()
        }
    }

    /** `drop()` cancels the active `CancellationSignal` to unblock a stalled
     * `ContentResolver.query()`, invokes `onRelease`, and never calls `done` (#769). */
    @Test
    fun dropCancelsBlockedQueryAndNeverCallsDone() {
        val root = Files.createTempDirectory("totaldrop-drop-query").toFile()
        val inQuery = CountDownLatch(1)
        val released1 = CountDownLatch(1)
        val done1Called = AtomicBoolean(false)
        val provider = FakeProvider(
            onQuery = { uri, signal ->
                if (uri == "content://stalled/doc.pdf") {
                    inQuery.countDown()
                    if (signal.awaitCanceled()) throw FakeCanceledException()
                    "doc.pdf" to 4L
                } else {
                    "after.txt" to 5L
                }
            },
            onOpen = { _, _ -> ByteArrayInputStream("hello".toByteArray()) },
        )
        val engine = ShareCopyEngine(root, provider)
        try {
            engine.copy(
                id = 1L,
                uris = listOf("content://stalled/doc.pdf"),
                onRelease = { released1.countDown() },
            ) {
                done1Called.set(true)
            }
            assertTrue("provider query did not start", inQuery.await(5, TimeUnit.SECONDS))

            engine.drop(listOf(1L))
            assertTrue("drop did not unblock stalled query", released1.await(5, TimeUnit.SECONDS))

            // A subsequent share runs immediately on the single worker thread.
            val done2 = CountDownLatch(1)
            val copied2 = AtomicReference<SharedFiles.Copied?>()
            engine.copy(id = 2L, uris = listOf("content://ok/after.txt")) {
                copied2.set(it)
                done2.countDown()
            }
            assertTrue("worker remained blocked after drop", done2.await(5, TimeUnit.SECONDS))

            assertTrue(provider.signals.first().canceled.get())
            assertFalse("done must never be called for a dropped share", done1Called.get())
            assertEquals("cancellation should not log a copy error", 0, provider.loggedErrors.get())
            assertFalse(root.resolve("1").exists())
            assertNotNull(copied2.get())
            assertEquals(listOf("after.txt"), copied2.get()!!.items.map { it.name })
        } finally {
            engine.shutdown()
            root.deleteRecursively()
        }
    }

    /** `drop()` cancels the active `CancellationSignal` to unblock a stalled
     * `openAssetFileDescriptor()`, deletes the share folder, and never calls `done` (#769). */
    @Test
    fun dropCancelsBlockedOpenAssetFileDescriptorAndNeverCallsDone() {
        val root = Files.createTempDirectory("totaldrop-drop-open").toFile()
        val inOpen = CountDownLatch(1)
        val released1 = CountDownLatch(1)
        val done1Called = AtomicBoolean(false)
        val provider = FakeProvider(
            onQuery = { uri, _ -> uri.substringAfterLast('/') to 5L },
            onOpen = { uri, signal ->
                if (uri == "content://stalled/photo.jpg") {
                    inOpen.countDown()
                    if (signal.awaitCanceled()) throw FakeCanceledException()
                    ByteArrayInputStream("12345".toByteArray())
                } else {
                    ByteArrayInputStream("ok123".toByteArray())
                }
            },
        )
        val engine = ShareCopyEngine(root, provider)
        try {
            engine.copy(
                id = 1L,
                uris = listOf("content://stalled/photo.jpg"),
                onRelease = { released1.countDown() },
            ) {
                done1Called.set(true)
            }
            assertTrue("provider openInput did not start", inOpen.await(5, TimeUnit.SECONDS))

            engine.drop(listOf(1L))
            assertTrue("drop did not unblock stalled openInput", released1.await(5, TimeUnit.SECONDS))

            val done2 = CountDownLatch(1)
            val copied2 = AtomicReference<SharedFiles.Copied?>()
            engine.copy(id = 2L, uris = listOf("content://ok/next.txt")) {
                copied2.set(it)
                done2.countDown()
            }
            assertTrue("worker remained blocked after drop", done2.await(5, TimeUnit.SECONDS))

            assertTrue(provider.signals.first().canceled.get())
            assertFalse("done must never be called for a dropped share", done1Called.get())
            assertEquals("cancellation should not log a copy error", 0, provider.loggedErrors.get())
            assertFalse("share folder created before openInput must be deleted", root.resolve("1").exists())
            assertNotNull(copied2.get())
        } finally {
            engine.shutdown()
            root.deleteRecursively()
        }
    }

    /** A share queued before `clearAll()` is aborted by the generation check
     * without querying the provider or writing anything under `root` (#769). */
    @Test
    fun shareQueuedBeforeClearAllNeverWritesUnderRoot() {
        val root = Files.createTempDirectory("totaldrop-clearall-gen").toFile()
        val inFirstQuery = CountDownLatch(1)
        val release1 = CountDownLatch(1)
        val release2 = CountDownLatch(1)
        val done1 = AtomicBoolean(false)
        val done2 = AtomicBoolean(false)
        val provider = FakeProvider(
            onQuery = { uri, signal ->
                if (uri == "content://other/first.txt") {
                    inFirstQuery.countDown()
                    if (signal.awaitCanceled()) throw FakeCanceledException()
                }
                uri.substringAfterLast('/') to 5L
            },
            onOpen = { _, _ -> ByteArrayInputStream("hello".toByteArray()) },
        )
        val engine = ShareCopyEngine(root, provider)
        try {
            // Occupy the single worker thread with share 1.
            engine.copy(
                id = 1L,
                uris = listOf("content://other/first.txt"),
                onRelease = { release1.countDown() },
            ) {
                done1.set(true)
            }
            assertTrue("first share did not start", inFirstQuery.await(5, TimeUnit.SECONDS))

            // Queue share 2 behind share 1, then wipe everything with clearAll().
            engine.copy(
                id = 2L,
                uris = listOf("content://other/queued.txt"),
                onRelease = { release2.countDown() },
            ) {
                done2.set(true)
            }
            engine.clearAll()

            assertTrue("first share did not abort", release1.await(5, TimeUnit.SECONDS))
            assertTrue("queued share did not run its finally release", release2.await(5, TimeUnit.SECONDS))

            // A share queued after clearAll() acts as a worker barrier and must still succeed.
            val done3 = CountDownLatch(1)
            val copied3 = AtomicReference<SharedFiles.Copied?>()
            engine.copy(id = 3L, uris = listOf("content://other/after.txt")) {
                copied3.set(it)
                done3.countDown()
            }
            assertTrue("post-clearAll share did not finish", done3.await(5, TimeUnit.SECONDS))

            assertFalse(done1.get())
            assertFalse(done2.get())
            assertFalse(
                "share queued before clearAll() must never query the provider",
                provider.queried.contains("content://other/queued.txt"),
            )
            assertFalse(
                "share queued before clearAll() must never open the provider",
                provider.opened.contains("content://other/queued.txt"),
            )
            assertFalse(root.resolve("1").exists())
            assertFalse(root.resolve("2").exists())
            assertTrue(root.resolve("3/after.txt").isFile)
            assertNotNull(copied3.get())
        } finally {
            engine.shutdown()
            root.deleteRecursively()
        }
    }

    /** A `drop()` that arrives while a share is still queued (before its task
     * registers `signals[id]`) aborts before querying or writing (#769). */
    @Test
    fun dropWhileQueuedAbortsBeforeRunning() {
        val root = Files.createTempDirectory("totaldrop-drop-queued").toFile()
        val inFirst = CountDownLatch(1)
        val allowFirst = CountDownLatch(1)
        val release2 = CountDownLatch(1)
        val done1 = CountDownLatch(1)
        val done2 = AtomicBoolean(false)
        val provider = FakeProvider(
            onQuery = { uri, _ ->
                if (uri == "content://other/first.txt") {
                    inFirst.countDown()
                    allowFirst.await(5, TimeUnit.SECONDS)
                }
                uri.substringAfterLast('/') to 3L
            },
            onOpen = { _, _ -> ByteArrayInputStream("abc".toByteArray()) },
        )
        val engine = ShareCopyEngine(root, provider)
        try {
            engine.copy(id = 1L, uris = listOf("content://other/first.txt")) { done1.countDown() }
            assertTrue(inFirst.await(5, TimeUnit.SECONDS))

            engine.copy(
                id = 2L,
                uris = listOf("content://other/dropped.txt"),
                onRelease = { release2.countDown() },
            ) {
                done2.set(true)
            }
            engine.drop(listOf(2L))
            allowFirst.countDown()

            assertTrue(done1.await(5, TimeUnit.SECONDS))
            assertTrue(release2.await(5, TimeUnit.SECONDS))
            assertFalse(done2.get())
            assertFalse(provider.queried.contains("content://other/dropped.txt"))
            assertFalse(root.resolve("2").exists())
        } finally {
            engine.shutdown()
            root.deleteRecursively()
        }
    }

    @Test
    fun saturatingTotalBytesPreventsOverflowAndClampsNegatives() {
        assertEquals(0L, SharedFiles.saturatingTotalBytes(listOf(null, -1L, -500L)))
        assertEquals(30L, SharedFiles.saturatingTotalBytes(listOf(10L, null, -5L, 20L)))
        assertEquals(
            Long.MAX_VALUE,
            SharedFiles.saturatingTotalBytes(listOf(Long.MAX_VALUE - 10L, 100L)),
        )
        assertEquals(
            Long.MAX_VALUE,
            SharedFiles.saturatingTotalBytes(listOf(Long.MAX_VALUE, Long.MAX_VALUE)),
        )
    }
}
