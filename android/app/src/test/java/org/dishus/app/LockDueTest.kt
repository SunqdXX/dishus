package org.dishus.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LockDueTest {
    private val min = 60_000L

    @Test fun neverLeft() = assertFalse(lockDue(null, 99 * min, 5))

    @Test fun backInTime() = assertFalse(lockDue(10 * min, 14 * min, 5))

    /** Timers stand still while the phone sleeps, so being away an hour must count by itself. */
    @Test fun sleptPastTheLimit() = assertTrue(lockDue(10 * min, 70 * min, 5))

    /** The file picker's grace is still running: leaving hasn't begun. */
    @Test fun pickerGrace() = assertFalse(lockDue(11 * min, 10 * min, 0))

    @Test fun lockOnLeavingAfterThePickerGrace() = assertTrue(lockDue(11 * min, 12 * min, 0))
}
