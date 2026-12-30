// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

package app.totaldrop.totaldrop

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.wifi.WifiManager
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.os.PowerManager
import android.util.Log

/**
 * Keeps a send or a receive alive while TotalDrop is in the background
 * (#194, #340). Android cuts the network of an app that is not visible,
 * which drops the code at the rendezvous server. A user-initiated data
 * transfer job (Android 14+) tells the system the person started this
 * transfer so the process keeps its network and shows an ongoing
 * notification with a Stop action; alongside it, [Locks] holds a bounded
 * Wi-Fi lock and a bounded partial CPU wake lock (60 min max, 60 s offline
 * wait; pending API 35 screen-locked measurement to confirm whether UIDT
 * alone is sufficient). The transfer itself still runs in the Rust core.
 *
 * Everything here runs on the main thread.
 */
object TransferJob {
    private const val JOB_ID = 194
    private const val NOTIFICATION_ID = 194
    private const val CHANNEL_ID = "transfers"
    private const val LOCK_TAG = "TotalDrop:transfer"
    const val ACTION_STOP = "app.totaldrop.totaldrop.STOP_TRANSFER"

    /** Upper bound on both the partial wake lock and the Wi-Fi lock
     * (60 minutes, well below Android Vitals' 2 h / 24 h excessive wake-lock
     * threshold) so a wedged session never holds CPU or radio awake (#340). */
    internal const val MAX_LOCK_MS = 60L * 60 * 1000

    /** Upper bound on holding locks across a transient connectivity drop
     * (`STOP_REASON_CONSTRAINT_CONNECTIVITY`): longer than QUIC's 30 s idle
     * timeout (#185), but short enough to avoid draining battery while
     * offline (#340). */
    internal const val OFFLINE_LOCK_MS = 60L * 1000

    internal interface Locks {
        fun acquire(timeoutMs: Long)
        fun release()
    }

    /** What the notification says, in the person's language (from Dart). */
    data class Notice(
        val channel: String,
        val title: String,
        val text: String,
        val stop: String,
    )

    private const val GENERATION = "generation"

    /** Thin handle over the active [JobService] execution so JVM unit tests
     * can verify in-place estimate updates never finish the running job (#593). */
    internal interface RunningJob {
        fun finish()
        fun updateEstimatedNetworkBytes(downloadBytes: Long, uploadBytes: Long)
    }

    private class AndroidRunningJob(
        private val service: TransferJobService,
        private val params: JobParameters,
    ) : RunningJob {
        override fun finish() {
            service.jobFinished(params, false)
        }

        override fun updateEstimatedNetworkBytes(downloadBytes: Long, uploadBytes: Long) {
            service.updateEstimatedNetworkBytes(params, downloadBytes, uploadBytes)
        }
    }

    private val UNKNOWN_BYTES: Long = JobInfo.NETWORK_BYTES_UNKNOWN.toLong()

    private var notice: Notice? = null
    private var running: RunningJob? = null
    private var pendingDownloadBytes: Long = UNKNOWN_BYTES
    private var pendingUploadBytes: Long = UNKNOWN_BYTES
    internal var locks: Locks? = null

    /** Which transfer a job belongs to. The system hands each callback its
     * own JobParameters, so they cannot be compared by identity. */
    private var generation = 0L

    /** Called when the person or the system stops the transfer. */
    var onStop: (() -> Unit)? = null

    /** Maps a byte count to a `JobInfo` network byte estimate. */
    internal fun networkBytes(value: Long?): Long =
        if (value != null && value >= 0L) value else UNKNOWN_BYTES

    /** Start holding the process up. Must be called while the app is visible. */
    fun begin(
        context: Context,
        notice: Notice,
        downloadBytes: Long? = null,
        uploadBytes: Long? = null,
    ): Boolean {
        val app = context.applicationContext
        if (locks == null) locks = AndroidLocks(app)
        val dl = networkBytes(downloadBytes)
        val ul = networkBytes(uploadBytes)
        return beginWithScheduler(notice) { generation ->
            val scheduler = app.getSystemService(JobScheduler::class.java) ?: return@beginWithScheduler false
            val builder = JobInfo.Builder(JOB_ID, ComponentName(app, TransferJobService::class.java))
                .setUserInitiated(true)
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .setExtras(PersistableBundle().apply { putLong(GENERATION, generation) })
            if (dl != UNKNOWN_BYTES || ul != UNKNOWN_BYTES) {
                builder.setEstimatedNetworkBytes(dl, ul)
            }
            scheduler.schedule(builder.build()) == JobScheduler.RESULT_SUCCESS
        }
    }

    /** Prepare [notice] and acquire locks only after [schedule] succeeds;
     * on failure, clears active state so neither [notice] nor locks linger. */
    internal fun beginWithScheduler(
        notice: Notice,
        schedule: (Long) -> Boolean,
    ): Boolean {
        val generation = prepare(notice)
        val scheduled = schedule(generation)
        if (!scheduled) {
            clearActive()
            return false
        }
        locks?.acquire(MAX_LOCK_MS)
        return true
    }

    /**
     * Update the estimated network bytes on the running user-initiated job
     * in place (API 34+ [JobService.updateEstimatedNetworkBytes]) without
     * finishing or re-scheduling it (#593). If the job has not entered
     * [started] yet (or is awaiting a network reconnect), the estimate is
     * remembered and applied as soon as it starts.
     */
    fun update(
        downloadBytes: Long? = null,
        uploadBytes: Long? = null,
    ): Boolean {
        if (notice == null) return false
        val dl = networkBytes(downloadBytes)
        val ul = networkBytes(uploadBytes)
        if (dl == UNKNOWN_BYTES && ul == UNKNOWN_BYTES) return false
        pendingDownloadBytes = dl
        pendingUploadBytes = ul
        running?.updateEstimatedNetworkBytes(dl, ul)
        return true
    }

    /** Make [notice]'s transfer the one under way and return its generation.
     * Radio/CPU locks are acquired only once scheduling succeeds in
     * [beginWithScheduler] (or re-armed in [attachStarted]). */
    internal fun prepare(notice: Notice): Long {
        // A job still running from the transfer before ends quietly:
        // replacing it would stop it, and that reads as a stop of this one.
        running?.finish()
        running = null
        pendingDownloadBytes = UNKNOWN_BYTES
        pendingUploadBytes = UNKNOWN_BYTES
        this.notice = notice
        generation += 1
        return generation
    }

    /** Whether a job of [generation] belongs to the transfer under way. */
    internal fun accepts(generation: Long): Boolean =
        notice != null && generation == this.generation

    /** Clears the active transfer state and releases radio/CPU locks, returning
     * the running job, if any. */
    internal fun clearActive(): RunningJob? {
        notice = null
        generation += 1
        pendingDownloadBytes = UNKNOWN_BYTES
        pendingUploadBytes = UNKNOWN_BYTES
        val r = running
        running = null
        locks?.release()
        return r
    }

    /** The transfer ended: drop the job, its locks, and its notification. */
    fun end(context: Context) {
        val r = clearActive()
        val app = context.applicationContext
        if (r != null) {
            r.finish()
        } else {
            // Also a job waiting to run again after the network went away.
            app.getSystemService(JobScheduler::class.java)?.cancel(JOB_ID)
        }
        // The job leaves its notification behind (see [started]).
        app.getSystemService(NotificationManager::class.java)?.cancel(NOTIFICATION_ID)
    }

    /** Records a started job for [generation], re-arms locks with
     * [MAX_LOCK_MS], and applies any estimate update that arrived before
     * `onStartJob`. */
    internal fun attachStarted(generation: Long, job: RunningJob): Boolean {
        if (!accepts(generation)) return false
        running = job
        locks?.acquire(MAX_LOCK_MS)
        if (pendingDownloadBytes != UNKNOWN_BYTES || pendingUploadBytes != UNKNOWN_BYTES) {
            job.updateEstimatedNetworkBytes(pendingDownloadBytes, pendingUploadBytes)
        }
        return true
    }

    internal fun started(service: TransferJobService, params: JobParameters): Boolean {
        val n = notice ?: return false
        val jobGeneration = params.extras.getLong(GENERATION)
        if (!accepts(jobGeneration)) return false
        service.setNotification(
            params,
            NOTIFICATION_ID,
            build(service, n),
            // Kept when the job stops, so that while the network is away
            // the transfer stays visible and can still be stopped (#260);
            // [end] and [stoppedBySystem] remove it.
            JobService.JOB_END_NOTIFICATION_POLICY_DETACH,
        )
        return attachStarted(jobGeneration, AndroidRunningJob(service, params))
    }

    /** The system stopped the job; see [stoppedBySystem]. */
    internal fun stoppedBySystem(context: Context, params: JobParameters): Boolean {
        val again = stoppedBySystem(params.extras.getLong(GENERATION), params.stopReason)
        if (!again && notice == null) {
            context.getSystemService(NotificationManager::class.java)?.cancel(NOTIFICATION_ID)
        }
        return again
    }

    /** The system stopped a job of [generation] for [stopReason] (one of
     * `JobParameters.STOP_REASON_*`). Returns whether the system should
     * run the job again. */
    internal fun stoppedBySystem(generation: Long, stopReason: Int): Boolean {
        // Only the job of the transfer under way; not one that was replaced
        // or ended.
        if (!accepts(generation)) return false
        running = null
        if (stopReason == JobParameters.STOP_REASON_CONSTRAINT_CONNECTIVITY) {
            // The network went away (airplane mode, a tunnel, a Wi-Fi that
            // drops): the transfer goes on, and the core can ride out a gap
            // shorter than QUIC's 30-second idle timeout (#185). Cap locks to
            // [OFFLINE_LOCK_MS] so an offline wait never drains battery (#340).
            locks?.acquire(OFFLINE_LOCK_MS)
            return true
        }
        notice = null
        pendingDownloadBytes = UNKNOWN_BYTES
        pendingUploadBytes = UNKNOWN_BYTES
        this.generation += 1
        locks?.release()
        onStop?.invoke()
        return false
    }

    internal fun stoppedByPerson(context: Context) {
        stoppedByPerson { end(context) }
    }

    /**
     * Dismisses the job and its notification at once via [dismiss], then
     * notifies [onStop] so the notification never lingers while a stalled
     * socket closes (#593).
     *
     * Kotlin cannot cancel the Rust `Stopper` directly: that handle lives in
     * the Dart isolate and is triggered through [onStop] (wired to the
     * `MethodChannel` in `MainActivity`). Dismissing first immediately drops
     * Android's UIDT background network exemption and removes the notification
     * even if the Flutter engine is no longer attached (`MainActivity` detaches
     * [onStop] in `cleanUpFlutterEngine`, calls [end] in `onDestroy` only when
     * `isFinishing` is true, and everything here runs on the main thread).
     */
    internal fun stoppedByPerson(dismiss: () -> Unit) {
        val stop = onStop
        dismiss()
        stop?.invoke()
    }

    private class AndroidLocks(app: Context) : Locks {
        private val handler = Handler(Looper.getMainLooper())
        private val wifiTimeout = Runnable { releaseWifi() }

        private val wakeLock: PowerManager.WakeLock? =
            app.getSystemService(PowerManager::class.java)
                ?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, LOCK_TAG)
                ?.apply { setReferenceCounted(false) }

        // Note: on API 34+ (`minSdk 35`), Android maps WIFI_MODE_FULL_HIGH_PERF
        // to WIFI_MODE_FULL_LOW_LATENCY, which may deactivate when the screen
        // turns off. Kept here behind a bounded timer only until the live
        // API 35 screen-locked measurement decides whether UIDT alone suffices (#340).
        @Suppress("DEPRECATION")
        private val wifiLock: WifiManager.WifiLock? =
            app.getSystemService(WifiManager::class.java)
                ?.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, LOCK_TAG)
                ?.apply { setReferenceCounted(false) }

        override fun acquire(timeoutMs: Long) {
            handler.removeCallbacks(wifiTimeout)
            tryLock("wake acquire") { wakeLock?.acquire(timeoutMs) }
            tryLock("wifi acquire") {
                if (wifiLock?.isHeld == false) {
                    wifiLock.acquire()
                }
            }
            handler.postDelayed(wifiTimeout, timeoutMs)
        }

        override fun release() {
            handler.removeCallbacks(wifiTimeout)
            releaseWifi()
            tryLock("wake release") {
                if (wakeLock?.isHeld == true) {
                    wakeLock.release()
                }
            }
        }

        private fun releaseWifi() {
            tryLock("wifi release") {
                if (wifiLock?.isHeld == true) {
                    wifiLock.release()
                }
            }
        }

        private inline fun tryLock(action: String, block: () -> Unit) {
            try {
                block()
            } catch (e: Exception) {
                Log.w("TotalDrop", "transfer lock $action failed: ${e.javaClass.simpleName}")
            }
        }
    }

    private fun build(context: Context, n: Notice): Notification {
        val manager = context.getSystemService(NotificationManager::class.java)
        manager?.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, n.channel, NotificationManager.IMPORTANCE_LOW),
        )
        val open = PendingIntent.getActivity(
            context,
            0,
            Intent(context, MainActivity::class.java)
                .setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stop = PendingIntent.getBroadcast(
            context,
            1,
            Intent(context, StopTransferReceiver::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return Notification.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_transfer)
            .setContentTitle(n.title)
            .setContentText(n.text)
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_PROGRESS)
            .addAction(Notification.Action.Builder(null, n.stop, stop).build())
            .build()
    }
}

/** Runs while a transfer is under way; see [TransferJob]. */
class TransferJobService : JobService() {
    override fun onStartJob(params: JobParameters): Boolean = TransferJob.started(this, params)

    override fun onStopJob(params: JobParameters): Boolean =
        TransferJob.stoppedBySystem(this, params)
}

/** The Stop action on the notification. Not exported: only our own
 * PendingIntent reaches it. */
class StopTransferReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == TransferJob.ACTION_STOP) TransferJob.stoppedByPerson(context)
    }
}
