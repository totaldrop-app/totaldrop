// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

package app.totaldrop.totaldrop

import android.app.job.JobInfo
import android.app.job.JobParameters
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** What a stop of the transfer job by the system or the person does to the
 * transfer (#260, #593) and how radio/CPU locks follow its lifecycle (#340).
 * The job's own Android framework calls are replaced with [FakeLocks] and
 * [FakeRunningJob] here. */
class TransferJobTest {
    private class FakeLocks : TransferJob.Locks {
        var acquires = 0
        var releases = 0
        var held = false

        override fun acquire() {
            acquires += 1
            held = true
        }

        override fun release() {
            releases += 1
            held = false
        }
    }

    private val notice = TransferJob.Notice("channel", "title", "text", "stop")
    private var stops = 0
    private lateinit var locks: FakeLocks

    @Before
    fun listen() {
        stops = 0
        locks = FakeLocks()
        TransferJob.locks = locks
        TransferJob.onStop = { stops += 1 }
    }

    @After
    fun forget() {
        TransferJob.clearActive()
        TransferJob.locks = null
        TransferJob.onStop = null
    }

    /** Airplane mode, a tunnel, a Wi-Fi that drops: the job loses its
     * network constraint and the system stops it. The transfer goes on and
     * rides out the gap; the job runs again when the network is back, and
     * the locks stay held across the gap (#260, #340). */
    @Test
    fun losingTheNetworkDoesNotStopTheTransferOrReleaseLocks() {
        val generation = TransferJob.prepare(notice)
        assertTrue(locks.held)
        assertEquals(1, locks.acquires)

        val again = TransferJob.stoppedBySystem(
            generation,
            JobParameters.STOP_REASON_CONSTRAINT_CONNECTIVITY,
        )

        assertEquals("the transfer was stopped", 0, stops)
        assertTrue("the job was not asked to run again", again)
        assertTrue("the job that runs again was refused", TransferJob.accepts(generation))
        assertTrue("locks were dropped during connectivity gap", locks.held)
        assertEquals(0, locks.releases)
    }

    /** Every other stop still ends the transfer and releases the locks, such
     * as the system's own limits. (Stop in the system's task manager kills
     * the process without calling onStopJob.) */
    @Test
    fun anyOtherStopStillStopsTheTransferAndReleasesLocks() {
        val reasons = listOf(
            JobParameters.STOP_REASON_USER,
            JobParameters.STOP_REASON_TIMEOUT,
            JobParameters.STOP_REASON_QUOTA,
            JobParameters.STOP_REASON_SYSTEM_PROCESSING,
            JobParameters.STOP_REASON_UNDEFINED,
        )
        for (reason in reasons) {
            val generation = TransferJob.prepare(notice)
            assertTrue("reason $reason: locks were not acquired", locks.held)

            val again = TransferJob.stoppedBySystem(generation, reason)

            assertFalse("reason $reason: the job runs again", again)
            assertFalse("reason $reason: the job is still accepted", TransferJob.accepts(generation))
            assertFalse("reason $reason: locks were left held", locks.held)
        }
        assertEquals(reasons.size, stops)
        assertEquals(reasons.size, locks.acquires)
        assertEquals(reasons.size, locks.releases)
    }

    /** Ending a transfer normally releases the locks and rejects the finished
     * generation. */
    @Test
    fun finishingTheTransferReleasesLocks() {
        val generation = TransferJob.prepare(notice)
        assertTrue(locks.held)

        TransferJob.clearActive()

        assertFalse(locks.held)
        assertEquals(1, locks.releases)
        assertFalse(TransferJob.accepts(generation))
    }

    /** A job of a transfer that was replaced stops nothing and leaves the
     * replacement transfer's locks held. */
    @Test
    fun aStaleJobStopsNothingAndKeepsReplacementLocks() {
        val old = TransferJob.prepare(notice)
        val current = TransferJob.prepare(notice)

        val again = TransferJob.stoppedBySystem(old, JobParameters.STOP_REASON_USER)

        assertFalse(again)
        assertEquals(0, stops)
        assertTrue(TransferJob.accepts(current))
        assertTrue(locks.held)
        assertEquals(0, locks.releases)
    }

    /** The partial wake lock is bounded to 6 hours and the manifest declares
     * both install-time lock permissions (#340). */
    @Test
    fun wakeLockCapAndManifestPermissionsAreConfigured() {
        assertEquals(6L * 60 * 60 * 1000, TransferJob.MAX_LOCK_MS)
        val candidates = listOf(
            java.io.File("src/main/AndroidManifest.xml"),
            java.io.File("app/src/main/AndroidManifest.xml"),
        )
        val manifest = candidates.first { it.isFile }.readText()
        assertTrue(
            manifest.contains("""android:name="android.permission.WAKE_LOCK""""),
        )
        assertTrue(
            manifest.contains("""android:name="android.permission.ACCESS_WIFI_STATE""""),
        )
    }

    /** Known non-negative sizes pass through; missing or negative values map
     * to JobInfo.NETWORK_BYTES_UNKNOWN (#593). */
    @Test
    fun networkBytesMapsKnownAndUnknownValues() {
        val unknown = JobInfo.NETWORK_BYTES_UNKNOWN.toLong()
        assertEquals(unknown, TransferJob.networkBytes(null))
        assertEquals(unknown, TransferJob.networkBytes(-1L))
        assertEquals(0L, TransferJob.networkBytes(0L))
        assertEquals(5_368_709_120L, TransferJob.networkBytes(5_368_709_120L))
    }

    /** Tapping Stop on the notification dismisses the job immediately and
     * still notifies Dart so a stalled socket cannot leave the notice up (#593).
     *
     * This host-JVM test verifies the dismiss-before-stop ordering via the
     * lambda overload; `end(context)`'s `JobScheduler` and `NotificationManager`
     * calls belong to the Android framework and are not executed here. */
    @Test
    fun stoppedByPersonDismissesImmediatelyThenNotifiesDart() {
        val generation = TransferJob.prepare(notice)
        val events = mutableListOf<String>()
        TransferJob.onStop = { events += "stop" }

        TransferJob.stoppedByPerson {
            TransferJob.clearActive()
            events += "dismiss"
        }

        assertEquals(listOf("dismiss", "stop"), events)
        assertFalse(TransferJob.accepts(generation))
        assertFalse(locks.held)

        // Without an attached engine, dismissing still clears the active job.
        val orphan = TransferJob.prepare(notice)
        assertTrue(locks.held)
        TransferJob.onStop = null
        TransferJob.stoppedByPerson {
            TransferJob.clearActive()
            events += "dismiss-orphan"
        }
        assertEquals(listOf("dismiss", "stop", "dismiss-orphan"), events)
        assertFalse(TransferJob.accepts(orphan))
        assertFalse(locks.held)
    }

    private class FakeRunningJob : TransferJob.RunningJob {
        var finished = 0
        val updates = mutableListOf<Pair<Long, Long>>()

        override fun finish() {
            finished += 1
        }

        override fun updateEstimatedNetworkBytes(downloadBytes: Long, uploadBytes: Long) {
            updates += downloadBytes to uploadBytes
        }
    }

    /** Updating the receive byte estimate after the offer arrives calls
     * `updateEstimatedNetworkBytes` on the running job and never finishes it
     * or changes its generation (#593). */
    @Test
    fun estimateUpdateDoesNotFinishTheRunningJob() {
        val unknown = JobInfo.NETWORK_BYTES_UNKNOWN.toLong()
        val generation = TransferJob.prepare(notice)
        val running = FakeRunningJob()
        assertTrue(TransferJob.attachStarted(generation, running))

        assertTrue(TransferJob.update(downloadBytes = 4096L))

        assertEquals(0, running.finished)
        assertEquals(listOf(4096L to unknown), running.updates)
        assertTrue(TransferJob.accepts(generation))
        assertEquals(0, stops)

        // Starting a new transfer still finishes the previous running job.
        TransferJob.prepare(notice)
        assertEquals(1, running.finished)
    }

    /** An estimate update arriving before `onStartJob` (or while waiting for a
     * network reconnect) is applied as soon as the job starts (#593). */
    @Test
    fun estimateUpdateBeforeStartAppliesWhenJobStarts() {
        val unknown = JobInfo.NETWORK_BYTES_UNKNOWN.toLong()
        val generation = TransferJob.prepare(notice)

        assertTrue(TransferJob.update(downloadBytes = 8192L))

        val running = FakeRunningJob()
        assertTrue(TransferJob.attachStarted(generation, running))
        assertEquals(0, running.finished)
        assertEquals(listOf(8192L to unknown), running.updates)
    }

    /** Estimate updates do nothing when no transfer is active or both counts
     * are unknown/negative (#593). */
    @Test
    fun estimateUpdateIgnoresInactiveOrUnknown() {
        assertFalse(TransferJob.update(downloadBytes = 1024L))

        val generation = TransferJob.prepare(notice)
        val running = FakeRunningJob()
        assertTrue(TransferJob.attachStarted(generation, running))

        assertFalse(TransferJob.update(downloadBytes = null, uploadBytes = null))
        assertFalse(TransferJob.update(downloadBytes = -1L, uploadBytes = -5L))
        assertEquals(0, running.finished)
        assertTrue(running.updates.isEmpty())
    }
}
