// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

package app.totaldrop.totaldrop

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Pure-JVM lifecycle teardown ownership tests for [ActivityTeardownGuard] (#1038). */
class MainActivityLifecycleTest {
    @Test
    fun finishingDestroyOfCurrentActivityRunsTeardownOnce() {
        val guard = ActivityTeardownGuard()
        var teardowns = 0

        val token = guard.claim()
        assertTrue(guard.teardownIfCurrent(token, isFinishing = true) { teardowns += 1 })
        assertEquals(1, teardowns)

        // Duplicate finishing destroy on the same token must be a no-op.
        assertFalse(guard.teardownIfCurrent(token, isFinishing = true) { teardowns += 1 })
        assertEquals(1, teardowns)
    }

    @Test
    fun nonFinishingDestroyPreservesOwnershipAndSkipsTeardown() {
        val guard = ActivityTeardownGuard()
        var teardowns = 0

        val token = guard.claim()
        assertFalse(guard.teardownIfCurrent(token, isFinishing = false) { teardowns += 1 })
        assertEquals(0, teardowns)

        // The same token still owns teardown when a real exit happens later.
        assertTrue(guard.teardownIfCurrent(token, isFinishing = true) { teardowns += 1 })
        assertEquals(1, teardowns)
    }

    @Test
    fun recreationReplacesTokenAfterNonFinishingDestroy() {
        val guard = ActivityTeardownGuard()
        var teardowns = 0

        val oldToken = guard.claim()
        assertFalse(guard.teardownIfCurrent(oldToken, isFinishing = false) { teardowns += 1 })
        val newToken = guard.claim()

        assertFalse(guard.teardownIfCurrent(oldToken, isFinishing = true) { teardowns += 1 })
        assertEquals(0, teardowns)
        assertTrue(guard.teardownIfCurrent(newToken, isFinishing = true) { teardowns += 1 })
        assertEquals(1, teardowns)
    }

    @Test
    fun staleFinishingDestroyAfterReplacementCreateSkipsTeardown() {
        val guard = ActivityTeardownGuard()
        var teardowns = 0

        val first = guard.claim()
        val second = guard.claim()

        // Android delivers the old finishing activity's onDestroy after the replacement's onCreate.
        assertFalse(guard.teardownIfCurrent(first, isFinishing = true) { teardowns += 1 })
        assertEquals(0, teardowns)

        // Replacement still owns teardown.
        assertTrue(guard.teardownIfCurrent(second, isFinishing = true) { teardowns += 1 })
        assertEquals(1, teardowns)
    }

    @Test
    fun unclaimedTokenNeverRunsTeardownOrClearsActiveOwner() {
        val guard = ActivityTeardownGuard()
        var teardowns = 0

        assertFalse(guard.teardownIfCurrent(0L, isFinishing = true) { teardowns += 1 })
        assertFalse(guard.teardownIfCurrent(-1L, isFinishing = true) { teardowns += 1 })
        assertEquals(0, teardowns)

        val active = guard.claim()
        assertFalse(guard.teardownIfCurrent(0L, isFinishing = true) { teardowns += 1 })
        assertEquals(0, teardowns)
        assertTrue(guard.teardownIfCurrent(active, isFinishing = true) { teardowns += 1 })
        assertEquals(1, teardowns)
    }

    @Test
    fun multipleRapidReplacementsOnlyAllowLatestOwnerToTeardown() {
        val guard = ActivityTeardownGuard()
        val teardowns = mutableListOf<Long>()

        val tokens = listOf(guard.claim(), guard.claim(), guard.claim(), guard.claim())
        for (stale in tokens.dropLast(1)) {
            assertFalse(guard.teardownIfCurrent(stale, isFinishing = true) { teardowns += stale })
        }
        assertTrue(teardowns.isEmpty())

        val latest = tokens.last()
        assertTrue(guard.teardownIfCurrent(latest, isFinishing = true) { teardowns += latest })
        assertEquals(listOf(latest), teardowns)
    }
}
