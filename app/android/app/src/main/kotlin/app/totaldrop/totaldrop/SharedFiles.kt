// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

package app.totaldrop.totaldrop

import android.content.ClipData
import android.content.ContentResolver
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.CancellationSignal
import android.os.OperationCanceledException
import android.os.Process
import android.provider.OpenableColumns
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicLong

/**
 * Files shared or dragged to TotalDrop from another app (#53, #308, #632):
 * Gallery, Files, any app with a Share button or multi-window Drag & Drop.
 *
 * Another app hands over `content://` URIs with a read grant that lasts as
 * long as this activity (or until [android.view.DragAndDropPermissions.release]).
 * The core reads files by path, so each one is copied first, as the system
 * picker's plugin does for picked files (#269). The grant is never made
 * persistent.
 *
 * Only `content://` URIs served by another app are read. Any app can put any
 * URI into a share or drag payload; a `file://` URI, or a content URI of a
 * provider in TotalDrop's own process (share_plus has one), could name
 * TotalDrop's private files, its device key among them, and sending them
 * would leak them. The provider is looked up the way the system resolves it,
 * so a `user@` prefix in the authority does not hide it.
 */
object SharedFiles {
    /** A copied file, ready for the core. */
    data class Item(val name: String, val path: String, val size: Long)

    /** What a share became: its files, and how many of its items were left
     * out because they may not or cannot be read. */
    data class Copied(val items: List<Item>, val skipped: Int)

    /** One item extracted from a multi-window drag [ClipData] without calling
     * `coerceToText`, which would open arbitrary `content://` URIs outside
     * [acceptable] (#632). */
    data class DragItem<U>(val uri: U?, val text: CharSequence?)

    /** Classified payload of a cross-app multi-window drop (#632). */
    sealed interface DragPayload<out U> {
        data class Files<U>(val uris: List<U>) : DragPayload<U>
        data class Text(val text: String) : DragPayload<Nothing>
        data object Empty : DragPayload<Nothing>
    }

    /** Longest file name a copy keeps, in UTF-8 bytes (ext4's limit). */
    const val MAX_NAME_BYTES = 255

    /** At most this many files from one share; the rest count as
     * skipped. */
    const val MAX_FILES = 10_000

    /** Room left on the disk after the copy, so the phone does not fill up. */
    const val SPARE_BYTES = 256L shl 20

    /** Sums reported provider file sizes without signed [Long] overflow.
     * Negative values are treated as unknown (`0L`); overflow saturates at
     * [Long.MAX_VALUE] so pre-flight checks fail closed. */
    internal fun saturatingTotalBytes(sizes: Iterable<Long?>): Long {
        var total = 0L
        for (raw in sizes) {
            val size = raw ?: 0L
            if (size <= 0L) continue
            total = if (Long.MAX_VALUE - total < size) Long.MAX_VALUE else total + size
        }
        return total
    }

    /** Thin adapter over Android [Intent] so host-JVM tests can inject
     * malformed-extra `RuntimeException`s (such as `BadParcelableException`)
     * without Robolectric (#769). */
    internal interface IntentSource<U> {
        val action: String?
        val flags: Int
        val dataString: String?
        val dataScheme: String?
        val dataHost: String?
        val dataPath: String?
        fun streamUri(): U?
        fun streamUris(): List<U?>?
        fun clipUris(): List<U?>
        fun textExtra(): CharSequence?
        fun processTextExtra(): CharSequence?
        fun removeTextExtras()
    }

    internal class AndroidIntentSource(private val intent: Intent) : IntentSource<Uri> {
        override val action: String? get() = intent.action
        override val flags: Int get() = intent.flags
        override val dataString: String? get() = intent.data?.toString()
        override val dataScheme: String? get() = intent.data?.scheme
        override val dataHost: String? get() = intent.data?.host
        override val dataPath: String? get() = intent.data?.path
        override fun streamUri(): Uri? =
            intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
        override fun streamUris(): List<Uri?>? =
            intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
        override fun clipUris(): List<Uri?> {
            val clip = intent.clipData ?: return emptyList()
            return List(clip.itemCount) { clip.getItemAt(it).uri }
        }
        override fun textExtra(): CharSequence? =
            intent.getCharSequenceExtra(Intent.EXTRA_TEXT)
        override fun processTextExtra(): CharSequence? =
            intent.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT)
        override fun removeTextExtras() {
            intent.removeExtra(Intent.EXTRA_TEXT)
            intent.removeExtra(Intent.EXTRA_PROCESS_TEXT)
        }
    }

    /** The streams of a share intent, in order, each once. Returns empty on
     * malformed or unparcelable extras from external apps. */
    fun urisOf(intent: Intent): List<Uri> = urisOf(AndroidIntentSource(intent))

    internal fun <U> urisOf(intent: IntentSource<U>): List<U> {
        val out = LinkedHashSet<U>()
        try {
            when (intent.action) {
                Intent.ACTION_SEND -> intent.streamUri()?.let(out::add)
                Intent.ACTION_SEND_MULTIPLE ->
                    intent.streamUris()?.filterNotNull()?.let(out::addAll)
                else -> return emptyList()
            }
            // Some apps put the files only in ClipData, which carries the grant.
            intent.clipUris().filterNotNull().let(out::addAll)
        } catch (_: RuntimeException) {
            return emptyList()
        }
        return out.toList()
    }

    /** Classifies [items] from a multi-window drop: URIs win over text,
     * keeping first-seen order without duplicates; plain text is joined only
     * when no URI is present. */
    fun <U> classifyDrag(items: List<DragItem<U>>): DragPayload<U> {
        val uris = LinkedHashSet<U>()
        val texts = ArrayList<String>()
        for (item in items) {
            if (item.uri != null) {
                uris.add(item.uri)
            } else {
                val t = item.text?.toString()
                if (!t.isNullOrEmpty()) texts.add(t)
            }
        }
        if (uris.isNotEmpty()) return DragPayload.Files(uris.toList())
        if (texts.isNotEmpty()) return DragPayload.Text(texts.joinToString("\n"))
        return DragPayload.Empty
    }

    /** Whether [mimeTypes] from an external `ACTION_DRAG_STARTED` clip
     * description can carry files or plain text TotalDrop knows how to send
     * (#632). Rejects empty descriptions, non-MIME tags, Android intents, and
     * system shortcut drags while keeping file and text MIME types (such as
     * `image/jpeg`, `application/pdf`, `text/plain`, `text/uri-list`, or
     * wildcard media types). */
    fun acceptsDragMimeTypes(mimeTypes: List<String>): Boolean =
        mimeTypes.any { raw ->
            val mime = raw.trim().lowercase()
            val slash = mime.indexOf('/')
            slash > 0 &&
                slash < mime.length - 1 &&
                mime != "text/vnd.android.intent" &&
                !mime.startsWith("application/vnd.android.")
        }

    /** Extracts a [DragPayload] from Android [ClipData] without invoking
     * `coerceToText`, so every dropped URI still passes through
     * [ShareCopier] and [acceptable]. */
    fun dragPayloadOf(clip: ClipData): DragPayload<Uri> {
        val items = ArrayList<DragItem<Uri>>(clip.itemCount)
        for (i in 0 until clip.itemCount) {
            val item = clip.getItemAt(i)
            items.add(DragItem(item.uri, item.text))
        }
        return classifyDrag(items)
    }

    /** The text of a PROCESS_TEXT intent (#326), or null when it has none or
     * carries malformed extras. */
    fun processedText(intent: Intent): String? = processedText(AndroidIntentSource(intent))

    internal fun processedText(intent: IntentSource<*>): String? =
        try {
            intent.processTextExtra()?.toString()?.takeIf { it.isNotEmpty() }
        } catch (_: RuntimeException) {
            null
        }

    /** The text of an ACTION_SEND intent, or null when missing or malformed. */
    fun sharedText(intent: Intent): String? = sharedText(AndroidIntentSource(intent))

    internal fun sharedText(intent: IntentSource<*>): String? =
        try {
            intent.textExtra()?.toString()?.takeIf { it.isNotEmpty() }
        } catch (_: RuntimeException) {
            null
        }

    /** Whether a share intent carries text and no file. */
    fun isTextOnly(intent: Intent, uris: List<Uri>): Boolean =
        isTextOnly(AndroidIntentSource(intent), uris)

    internal fun <U> isTextOnly(intent: IntentSource<U>, uris: List<U>): Boolean =
        uris.isEmpty() && intent.action == Intent.ACTION_SEND && sharedText(intent) != null

    /**
     * Whether a URI may be read for sending: see the class comment.
     * [providerPackage] and [providerUid] are what the system resolves the
     * authority to, null when nothing serves it.
     */
    fun acceptable(
        scheme: String?,
        authority: String?,
        providerPackage: String?,
        providerUid: Int?,
        ownPackage: String,
        ownUid: Int,
    ): Boolean =
        scheme == ContentResolver.SCHEME_CONTENT &&
            !authority.isNullOrEmpty() &&
            // content://0@authority/… reaches the same provider.
            '@' !in authority &&
            providerPackage != null && providerUid != null &&
            providerPackage != ownPackage &&
            providerUid != ownUid

    /**
     * A file name that is safe to create in a folder: no folder separators,
     * no control or hidden format characters, not `.` or `..`, not hidden,
     * at most [MAX_NAME_BYTES] UTF-8 bytes with the extension kept. The
     * receiver checks names again (path rules of the protocol); this only
     * keeps the copy inside its folder.
     */
    fun safeName(displayName: String?, index: Int): String {
        val fallback = "file-${index + 1}"
        var name = (displayName ?: "").substringAfterLast('/').substringAfterLast('\\')
        name = buildString {
            name.codePoints().forEach { cp ->
                val type = Character.getType(cp)
                val hidden = type == Character.CONTROL.toInt() ||
                    type == Character.FORMAT.toInt() ||
                    type == Character.LINE_SEPARATOR.toInt() ||
                    type == Character.PARAGRAPH_SEPARATOR.toInt()
                if (!hidden) appendCodePoint(cp)
            }
        }.trim().trimStart('.')
        if (name.isEmpty()) return fallback
        return fit(name, "").ifEmpty { fallback }
    }

    /** [name] with [suffix] before its extension, cut to [MAX_NAME_BYTES]. */
    private fun fit(name: String, suffix: String): String {
        val dot = name.lastIndexOf('.')
        val ext = if (dot > 0 && name.length - dot <= 16) name.substring(dot) else ""
        var stem = name.substring(0, name.length - ext.length)
        fun bytes() = (stem + suffix + ext).toByteArray(Charsets.UTF_8).size
        while (bytes() > MAX_NAME_BYTES && stem.isNotEmpty()) {
            stem = stem.dropLast(if (stem.length > 1 && Character.isLowSurrogate(stem.last())) 2 else 1)
        }
        return stem + suffix + ext
    }

    /**
     * Names for a share's files, made unique the way a file manager does:
     * `a.jpg`, `a (2).jpg`. Case is ignored, since the receiver may be on
     * a file system that ignores it. A number never makes a name too long.
     */
    fun uniqueNames(names: List<String>): List<String> {
        val taken = HashSet<String>()
        // The next number to try for a name, so many copies of one name
        // do not try every number again.
        val next = HashMap<String, Int>()
        return names.map { name ->
            var candidate = name
            val key = name.lowercase()
            var n = next[key] ?: 2
            while (!taken.add(candidate.lowercase())) {
                candidate = fit(name, " ($n)")
                n += 1
            }
            if (candidate != name) next[key] = n
            candidate
        }
    }

    /** Copying stopped: the share was dropped, or the disk is full. */
    class Stopped(val noSpace: Boolean) : IOException(if (noSpace) "no space" else "dropped")

    /**
     * Copies [input] to [output] in blocks of [buffer]. Before each block it
     * asks [dropped] whether to stop, and [spaceLeft] how much room the disk
     * has: below [SPARE_BYTES] it stops, so a size a provider got wrong or
     * did not say cannot fill the phone. Returns the bytes copied.
     */
    fun copyStream(
        input: InputStream,
        output: OutputStream,
        buffer: ByteArray,
        dropped: () -> Boolean,
        spaceLeft: () -> Long,
    ): Long {
        var total = 0L
        while (true) {
            if (dropped()) throw Stopped(noSpace = false)
            if (spaceLeft() < SPARE_BYTES + buffer.size) throw Stopped(noSpace = true)
            val n = input.read(buffer)
            if (n < 0) return total
            output.write(buffer, 0, n)
            total += n
        }
    }
}

/** Thin cancellation handle wrapping [CancellationSignal] so host-JVM tests
 * can verify `drop()` and `clearAll()` unblock stalled provider IPCs (#769). */
internal interface CopySignal {
    fun cancel()
}

/** Thin provider/system seam over [ContentResolver] and [PackageManager] so
 * [ShareCopier] can be unit-tested on the host JVM without Robolectric (#769). */
internal interface ShareProvider<U> {
    fun newSignal(): CopySignal
    fun isReadable(uri: U): Boolean
    fun query(uri: U, signal: CopySignal): Pair<String?, Long?>?
    fun fallbackName(uri: U): String?
    fun openInput(uri: U, signal: CopySignal): InputStream?
    fun isOperationCanceled(e: Throwable): Boolean
    fun logCopyFailure(e: Exception)
}

private class AndroidCopySignal(
    val raw: CancellationSignal = CancellationSignal(),
) : CopySignal {
    override fun cancel() = raw.cancel()
}

private class AndroidShareProvider(
    private val resolver: ContentResolver,
    private val packages: PackageManager,
    private val ownPackage: String,
) : ShareProvider<Uri> {
    override fun newSignal(): CopySignal = AndroidCopySignal()

    override fun isReadable(uri: Uri): Boolean {
        val authority = uri.authority
        val info = authority?.takeIf { '@' !in it }?.let {
            try {
                packages.resolveContentProvider(it, PackageManager.ComponentInfoFlags.of(0))
            } catch (_: Exception) {
                null
            }
        }
        return SharedFiles.acceptable(
            uri.scheme, authority, info?.packageName, info?.applicationInfo?.uid,
            ownPackage, Process.myUid(),
        )
    }

    override fun query(uri: Uri, signal: CopySignal): Pair<String?, Long?>? {
        val raw = (signal as AndroidCopySignal).raw
        var name: String? = null
        var size: Long? = null
        resolver.query(
            uri,
            arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE),
            null,
            null,
            null,
            raw,
        )?.use { c ->
            if (c.moveToFirst()) {
                if (!c.isNull(0)) name = c.getString(0)
                if (!c.isNull(1)) size = c.getLong(1).takeIf { it >= 0 }
            }
        }
        return name to size
    }

    override fun fallbackName(uri: Uri): String? = uri.lastPathSegment

    override fun openInput(uri: Uri, signal: CopySignal): InputStream? {
        val raw = (signal as AndroidCopySignal).raw
        return resolver.openAssetFileDescriptor(uri, "r", raw)?.createInputStream()
    }

    override fun isOperationCanceled(e: Throwable): Boolean = e is OperationCanceledException

    override fun logCopyFailure(e: Exception) {
        android.util.Log.w("TotalDrop", "shared files could not be copied: ${e.javaClass.simpleName}")
    }
}

/**
 * Core single-thread worker behind [ShareCopier], generic over the URI type so
 * host-JVM tests can drive `drop()` / `clearAll()` cancellation directly.
 */
internal class ShareCopyEngine<U>(
    private val root: File,
    private val provider: ShareProvider<U>,
) {
    private val worker = Executors.newSingleThreadExecutor { r -> Thread(r, "share-copy") }
    private val dropped = ConcurrentHashMap.newKeySet<Long>()
    // Monotonic generation bumped by clearAll() so queued tasks from before
    // clearAll() are aborted without running or writing under root.
    private val generation = AtomicLong(0)
    // Active CancellationSignal per share, cancelled on drop()/clearAll() to
    // unblock stalled ContentProvider query() or openAssetFileDescriptor() IPCs.
    private val signals = ConcurrentHashMap<Long, CopySignal>()
    // The stream each share is reading now, closed from outside to end a
    // read that waits.
    private val reading = ConcurrentHashMap<Long, InputStream>()

    private fun isCancelled(id: Long, gen: Long): Boolean =
        id in dropped || generation.get() != gen

    fun copy(
        id: Long,
        uris: List<U>,
        onRelease: (() -> Unit)? = null,
        done: (SharedFiles.Copied?) -> Unit,
    ) {
        val gen = generation.get()
        try {
            worker.execute {
                val dir = File(root, id.toString())
                val signal = provider.newSignal()
                // signals[id] is registered only once this task starts running;
                // a drop() or clearAll() that arrived earlier while queued is
                // still caught by isCancelled(id, gen) right below.
                signals[id] = signal
                val result = try {
                    if (isCancelled(id, gen)) {
                        signal.cancel()
                        null
                    } else {
                        copyNow(id, gen, uris, dir, signal)
                    }
                } catch (e: Exception) {
                    dir.deleteRecursively()
                    if (!provider.isOperationCanceled(e)) {
                        provider.logCopyFailure(e)
                    }
                    null
                } finally {
                    signals.remove(id, signal)
                    onRelease?.invoke()
                }
                if (isCancelled(id, gen)) {
                    dir.deleteRecursively()
                } else {
                    done(result)
                }
            }
        } catch (e: Exception) {
            onRelease?.invoke()
            throw e
        }
    }

    fun drop(ids: Collection<Long>) {
        if (ids.isEmpty()) return
        dropped.addAll(ids)
        for (id in ids) {
            signals[id]?.cancel()
            reading[id]?.let(::closeQuietly)
        }
        worker.execute {
            for (id in ids) File(root, id.toString()).deleteRecursively()
        }
    }

    fun clearAll() {
        generation.incrementAndGet()
        for ((id, signal) in signals) {
            dropped.add(id)
            signal.cancel()
        }
        for ((id, stream) in reading) {
            dropped.add(id)
            closeQuietly(stream)
        }
        worker.execute { root.deleteRecursively() }
    }

    /** Stops the worker thread in host-JVM tests. */
    internal fun shutdown() {
        worker.shutdownNow()
    }

    private fun closeQuietly(stream: InputStream) {
        try {
            stream.close()
        } catch (_: Exception) {
            // Already closed, or the provider is gone: either way it ends.
        }
    }

    private fun copyNow(
        id: Long,
        gen: Long,
        uris: List<U>,
        dir: File,
        signal: CopySignal,
    ): SharedFiles.Copied? {
        if (isCancelled(id, gen)) return null
        val usable = uris.take(SharedFiles.MAX_FILES).filter(provider::isReadable)
        if (usable.isEmpty()) return null
        val meta = usable.mapIndexed { i, uri ->
            if (isCancelled(id, gen)) throw SharedFiles.Stopped(noSpace = false)
            query(uri, i, signal)
        }
        val names = SharedFiles.uniqueNames(meta.map { it.first })
        // A folder of the same number from an earlier run goes first.
        dir.deleteRecursively()
        if (!dir.mkdirs()) throw IOException("cannot create the share folder")
        val buffer = ByteArray(1 shl 20)
        // Known sizes must fit with room to spare (including the copy buffer
        // reserved by copyStream); an unknown size is caught while copying.
        val reserve = SharedFiles.SPARE_BYTES + buffer.size
        val known = SharedFiles.saturatingTotalBytes(meta.map { it.second })
        val usableSpace = dir.usableSpace
        if (usableSpace < reserve || known > usableSpace - reserve) {
            throw IOException("no space")
        }
        val items = ArrayList<SharedFiles.Item>()
        var skipped = uris.size - usable.size
        for ((uri, name) in usable.zip(names)) {
            if (isCancelled(id, gen)) throw SharedFiles.Stopped(noSpace = false)
            val target = File(dir, name)
            val input = try {
                provider.openInput(uri, signal)
            } catch (e: Exception) {
                if (provider.isOperationCanceled(e)) throw e
                null
            }
            if (input == null) {
                skipped += 1
                continue
            }
            reading[id] = input
            try {
                input.use { i ->
                    target.outputStream().use { o ->
                        SharedFiles.copyStream(
                            i,
                            o,
                            buffer,
                            { isCancelled(id, gen) },
                            { dir.usableSpace },
                        )
                    }
                }
            } catch (e: SharedFiles.Stopped) {
                // Dropped, or the disk is full: the whole share ends.
                throw e
            } catch (e: Exception) {
                // This file could not be read to the end: it is left out.
                if (isCancelled(id, gen)) throw e
                target.delete()
                skipped += 1
                continue
            } finally {
                reading.remove(id)
            }
            items.add(SharedFiles.Item(name, target.path, target.length()))
        }
        if (items.isEmpty()) {
            dir.deleteRecursively()
            return null
        }
        return SharedFiles.Copied(items, skipped)
    }

    /** The display name (made safe) and the size, if the provider says. */
    private fun query(uri: U, index: Int, signal: CopySignal): Pair<String, Long?> {
        val meta = try {
            provider.query(uri, signal)
        } catch (e: Exception) {
            if (provider.isOperationCanceled(e)) throw e
            // Name and size stay unknown; the copy finds out the size.
            null
        }
        return SharedFiles.safeName(meta?.first ?: provider.fallbackName(uri), index) to meta?.second
    }
}

/**
 * Copies shares into their own folders under [root], one at a time, and
 * deletes them: every copy and delete runs on one thread, so a delete never
 * meets a copy half way. A dropped share stops copying at the next block;
 * its open stream is closed too, so a provider that stops sending cannot
 * hold the thread.
 */
class ShareCopier(
    root: File,
    resolver: ContentResolver,
    packages: PackageManager,
    ownPackage: String,
) {
    private val engine = ShareCopyEngine(root, AndroidShareProvider(resolver, packages, ownPackage))

    /** Copies [uris] as share [id]; [done] gets the result, or null when
     * nothing could be copied, on the worker. A dropped share gets no
     * result: no one waits for it. [onRelease], when provided (such as
     * releasing [android.view.DragAndDropPermissions]), runs in `finally`
     * once reading completes or aborts. */
    fun copy(
        id: Long,
        uris: List<Uri>,
        onRelease: (() -> Unit)? = null,
        done: (SharedFiles.Copied?) -> Unit,
    ) = engine.copy(id, uris, onRelease, done)

    /** The person cannot take these shares, or cleared them: stop and
     * delete their copies. */
    fun drop(ids: Collection<Long>) = engine.drop(ids)

    /** Deletes every copy, left from an earlier run; every active and queued
     * share from before this call stops. */
    fun clearAll() = engine.clearAll()
}
