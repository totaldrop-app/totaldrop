// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

package app.totaldrop.totaldrop

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.DragEvent
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

class MainActivity : FlutterActivity() {
    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val share = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, SHARE_CHANNEL)
        share.setMethodCallHandler { call, result ->
            when (call.method) {
                // The Dart side listens: everything that came before it.
                "ready" -> result.success(launches.attach { share.invokeMethod("launch", it) })
                // Shares the person cannot take, or cleared: their copies go.
                "drop" -> {
                    val ids = (call.arguments as? List<*>)?.mapNotNull { (it as? Number)?.toLong() }
                    copier.drop(ids.orEmpty())
                    result.success(null)
                }
                else -> result.notImplemented()
            }
        }
        // Battery restrictions that stop a transfer in the background (#338).
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, BACKGROUND_CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "state" -> result.success(BackgroundAccess.state(this))
                    "open" -> result.success(BackgroundAccess.open(this, call.arguments as? String ?: ""))
                    else -> result.notImplemented()
                }
            }
        // Public Downloads lookup and MediaStore indexing (#592).
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, STORAGE_CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "downloadsDir" -> result.success(DownloadsStorage.publicDownloadsDir())
                    "scanFiles" -> {
                        DownloadsStorage.scanSaved(this, call.arguments as? List<*>)
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            }
        // Camera QR scanner on the Receive screen (#29).
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, QR_SCAN_CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "scan" -> startQrScan(result)
                    else -> result.notImplemented()
                }
            }
        // Opening a confirmed http(s) URL from a received text (#53).
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, OPEN_URL_CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "open" -> result.success(WebLinks.open(this, call.arguments as? String))
                    else -> result.notImplemented()
                }
            }
        val channel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, CHANNEL)
        val stop: () -> Unit = { channel.invokeMethod("stop", null) }
        transferStop = stop
        TransferJob.onStop = stop
        channel.setMethodCallHandler { call, result ->
            when (call.method) {
                "begin" -> {
                    val notice = TransferJob.Notice(
                        channel = call.argument<String>("channel") ?: "TotalDrop",
                        title = call.argument<String>("title") ?: "TotalDrop",
                        text = call.argument<String>("text") ?: "",
                        stop = call.argument<String>("stop") ?: "Stop",
                    )
                    val downloadBytes = call.argument<Number>("downloadBytes")?.toLong()?.takeIf { it >= 0 }
                    val uploadBytes = call.argument<Number>("uploadBytes")?.toLong()?.takeIf { it >= 0 }
                    askForNotifications()
                    result.success(
                        TransferJob.begin(
                            this,
                            notice,
                            downloadBytes = downloadBytes,
                            uploadBytes = uploadBytes,
                        ),
                    )
                }
                "update" -> {
                    val downloadBytes = call.argument<Number>("downloadBytes")?.toLong()?.takeIf { it >= 0 }
                    val uploadBytes = call.argument<Number>("uploadBytes")?.toLong()?.takeIf { it >= 0 }
                    result.success(
                        TransferJob.update(
                            downloadBytes = downloadBytes,
                            uploadBytes = uploadBytes,
                        ),
                    )
                }
                "end" -> {
                    TransferJob.end(this)
                    result.success(null)
                }
                else -> result.notImplemented()
            }
        }
        // Default IPv4 gateway for router port mapping (#406) and immediate
        // network-change notifications (#32).
        val network = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, NETWORK_CHANNEL)
        networkBridge?.stop()
        val bridge = NetworkBridge(applicationContext) { event ->
            network.invokeMethod(
                "update",
                mapOf("gateway" to event.gateway, "changed" to event.changed),
            )
        }
        networkBridge = bridge
        network.setMethodCallHandler { call, result ->
            when (call.method) {
                "ready" -> result.success(mapOf("gateway" to bridge.start()))
                else -> result.notImplemented()
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        activityToken = teardownGuard.claim()
        // Multi-window Drag & Drop (#632): cross-app drops route through the
        // same ShareCopier / SharedFiles trust boundary as Share intents.
        installDragDrop()
        // Clear orphaned staged copies once per process even when Android
        // restores a non-null savedInstanceState after process death.
        // Same-process Activity recreation reuses sharedCopier so an in-flight
        // Rust send can keep reading staged copies not opened yet.
        val clearedOnProcessStart = ensureProcessCopier(this)
        if (savedInstanceState == null) {
            if (!clearedOnProcessStart) copier.clearAll()
            take(intent)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        take(intent)
    }

    /** Accepts files or plain text dragged from another app in split-screen or
     * unfolded multi-window mode (#632). Local drags inside TotalDrop's own
     * views (`localState != null`) are ignored so text editing stays intact. */
    private fun installDragDrop() {
        window?.decorView?.setOnDragListener { _, event ->
            when (event.action) {
                DragEvent.ACTION_DRAG_STARTED -> {
                    val desc = event.clipDescription
                    event.localState == null && desc != null &&
                        SharedFiles.acceptsDragMimeTypes(
                            List(desc.mimeTypeCount) { desc.getMimeType(it) },
                        )
                }
                DragEvent.ACTION_DRAG_ENTERED,
                DragEvent.ACTION_DRAG_LOCATION,
                DragEvent.ACTION_DRAG_EXITED,
                DragEvent.ACTION_DRAG_ENDED -> true
                DragEvent.ACTION_DROP -> takeDrop(event)
                else -> false
            }
        }
    }

    private fun takeDrop(event: DragEvent): Boolean {
        if (event.localState != null) return false
        val clip = event.clipData ?: return false
        return when (val payload = SharedFiles.dragPayloadOf(clip)) {
            is SharedFiles.DragPayload.Files -> {
                val permissions = requestDragAndDropPermissions(event)
                val released = AtomicBoolean(false)
                // DragAndDropPermissions.release() is thread-safe; release
                // immediately in ShareCopier's finally block rather than
                // posting to main, which delays release and can be dropped if
                // the activity finishes first.
                val release = permissions?.let { p ->
                    {
                        if (released.compareAndSet(false, true)) {
                            try {
                                p.release()
                            } catch (e: Exception) {
                                android.util.Log.w(
                                    "TotalDrop",
                                    "drag permissions could not be released: ${e.javaClass.simpleName}",
                                )
                            }
                        }
                    }
                }
                takeSharedUris(payload.uris, onRelease = release)
            }
            is SharedFiles.DragPayload.Text -> {
                launches.send(mapOf("screen" to "send", "text" to payload.text))
                true
            }
            SharedFiles.DragPayload.Empty -> false
        }
    }

    /** What the person asked for by sharing to TotalDrop, with a launcher
     * shortcut (#53) or with a link (#445), as events for the Dart side
     * ([launches]). */
    private fun take(intent: Intent) {
        Launches.take(
            intent = SharedFiles.AndroidIntentSource(intent),
            launches = launches,
            onSharedUris = { takeSharedUris(it) },
            onMalformed = { e ->
                android.util.Log.w(
                    "TotalDrop",
                    "malformed launch intent ignored: ${e.javaClass.simpleName}",
                )
            },
        )
    }

    private fun takeSharedUris(uris: List<Uri>, onRelease: (() -> Unit)? = null): Boolean {
        val id = nextShare.incrementAndGet()
        launches.send(mapOf("id" to id, "screen" to "send", "copying" to true))
        // The read grant lasts while this activity does (or until onRelease),
        // so the copy starts at once, off the main thread.
        return try {
            copier.copy(id, uris, onRelease = onRelease) { copied ->
                val event: Map<String, Any> = if (copied == null) {
                    mapOf("id" to id, "failed" to true)
                } else {
                    mapOf(
                        "id" to id,
                        "files" to copied.items.map { mapOf("name" to it.name, "path" to it.path, "size" to it.size) },
                        "skipped" to copied.skipped,
                    )
                }
                main.post { launches.send(event) }
            }
            true
        } catch (e: Exception) {
            onRelease?.invoke()
            android.util.Log.w("TotalDrop", "shared files could not be queued: ${e.javaClass.simpleName}")
            launches.send(mapOf("id" to id, "failed" to true))
            false
        }
    }

    override fun onDestroy() {
        // MainActivity uses an activity-scoped FlutterEngine and handles standard
        // configuration changes via android:configChanges. Tear down active
        // transfers and staged copies only on a real exit (isFinishing) and only
        // when this instance still holds the process-wide current-activity token;
        // a stale finishing onDestroy() delivered after a replacement activity's
        // onCreate() must leave the replacement's job and shared/ intact (#1038).
        if (isFinishing) {
            if (TransferJob.onStop === transferStop) TransferJob.onStop = null
            transferStop = null
            teardownGuard.teardownIfCurrent(activityToken, isFinishing = true) {
                TransferJob.end(this)
                copier.clearAll()
            }
        }
        super.onDestroy()
    }

    override fun cleanUpFlutterEngine(flutterEngine: FlutterEngine) {
        pendingQrScan = null
        launches.detach()
        networkBridge?.stop()
        networkBridge = null
        if (TransferJob.onStop === transferStop) TransferJob.onStop = null
        transferStop = null
        // Detach only this dying engine's stop callback so a destroyed
        // FlutterEngine is not leaked and TransferJob.stoppedByPerson() falls
        // back to TransferJob.end() if Stop is tapped while detached.
        // TransferJob.end(this) and copier.clearAll() run strictly in onDestroy()
        // when isFinishing is true.
        super.cleanUpFlutterEngine(flutterEngine)
    }

    /**
     * Launches [QrScanActivity] and holds the Dart [MethodChannel.Result] in
     * [pendingQrScan]. Because [MainActivity] extends [FlutterActivity] rather
     * than a `ComponentActivity` with `ActivityResultRegistry`, this callback
     * lives only in memory: if Android recreates [MainActivity] or kills the
     * process while the camera is open, the pending callback is cleared and
     * manual code entry / clipboard paste remain available (ADR 0023).
     */
    private fun startQrScan(result: MethodChannel.Result) {
        if (pendingQrScan != null) {
            result.success(mapOf("outcome" to QrScanActivity.OUTCOME_CANCELLED))
            return
        }
        pendingQrScan = result
        try {
            @Suppress("DEPRECATION")
            startActivityForResult(Intent(this, QrScanActivity::class.java), REQUEST_QR_SCAN)
        } catch (e: Exception) {
            pendingQrScan = null
            android.util.Log.w("TotalDrop", "QR scanner could not start: ${e.javaClass.simpleName}")
            result.success(mapOf("outcome" to QrScanActivity.OUTCOME_UNAVAILABLE))
        }
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQUEST_QR_SCAN) return
        val callback = pendingQrScan ?: return
        pendingQrScan = null
        val outcome = if (resultCode == RESULT_OK) {
            data?.getStringExtra(QrScanActivity.EXTRA_OUTCOME) ?: QrScanActivity.OUTCOME_CANCELLED
        } else {
            QrScanActivity.OUTCOME_CANCELLED
        }
        val link = data?.getStringExtra(QrScanActivity.EXTRA_LINK)
        callback.success(mapOf("outcome" to outcome, "link" to link))
    }

    /** Asked once per launch at most. The transfer runs without it too; the
     * notification is then hidden. */
    private fun askForNotifications() {
        if (askedForNotifications) return
        askedForNotifications = true
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
        }
    }

    private var askedForNotifications = false
    private var activityToken: Long = 0L
    private var transferStop: (() -> Unit)? = null
    private var pendingQrScan: MethodChannel.Result? = null
    private var networkBridge: NetworkBridge? = null
    private val launches = Launches()
    private val main = Handler(Looper.getMainLooper())
    private val copier by lazy { copierFor(this) }

    companion object {
        // One for the process: a copy of an activity that went away still
        // runs on its thread, before the next activity's clear-up.
        private var sharedCopier: ShareCopier? = null
        internal val teardownGuard = ActivityTeardownGuard()
        private val nextShare = AtomicLong()
        private const val REQUEST_QR_SCAN = 2901

        @Synchronized
        private fun ensureProcessCopier(activity: Activity): Boolean {
            if (sharedCopier != null) return false
            sharedCopier = ShareCopier(
                File(activity.noBackupFilesDir, "shared"),
                activity.applicationContext.contentResolver,
                activity.applicationContext.packageManager,
                activity.packageName,
            ).also { it.clearAll() }
            return true
        }

        @Synchronized
        private fun copierFor(activity: Activity): ShareCopier {
            ensureProcessCopier(activity)
            return checkNotNull(sharedCopier)
        }

        const val CHANNEL = "app.totaldrop/transfer_job"
        const val SHARE_CHANNEL = "app.totaldrop/launch"
        const val BACKGROUND_CHANNEL = "app.totaldrop/background"
        const val STORAGE_CHANNEL = "app.totaldrop/storage"
        const val QR_SCAN_CHANNEL = "app.totaldrop/qr_scan"
        const val NETWORK_CHANNEL = "app.totaldrop/network"
        const val OPEN_URL_CHANNEL = "app.totaldrop/open_url"
        // The launcher shortcuts (res/xml/shortcuts.xml).
        const val ACTION_SHORTCUT_SEND = Launches.ACTION_SHORTCUT_SEND
        const val ACTION_SHORTCUT_RECEIVE = Launches.ACTION_SHORTCUT_RECEIVE
        const val ACTION_SHORTCUT_CLIPBOARD = Launches.ACTION_SHORTCUT_CLIPBOARD
    }
}

/** Tracks the process-wide current [MainActivity] instance so a delayed
 * finishing `onDestroy()` from a replaced activity cannot tear down the
 * replacement's transfer job or staged share directory (#1038). */
internal class ActivityTeardownGuard {
    private val nextToken = AtomicLong(0L)
    private val currentToken = AtomicLong(0L)

    /** Claims process-wide ownership for a newly created activity and returns
     * its positive, monotonically increasing token. */
    fun claim(): Long {
        val token = nextToken.incrementAndGet()
        currentToken.set(token)
        return token
    }

    /** Runs [teardown] only when [isFinishing] is true and [token] still owns
     * the process-wide active slot, clearing the slot atomically so stale or
     * duplicate calls cannot tear down a replacement activity. */
    fun teardownIfCurrent(
        token: Long,
        isFinishing: Boolean,
        teardown: () -> Unit,
    ): Boolean {
        if (!isFinishing || token <= 0L) return false
        if (!currentToken.compareAndSet(token, 0L)) return false
        teardown()
        return true
    }
}
