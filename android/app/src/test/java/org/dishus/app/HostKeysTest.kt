package org.dishus.app

import java.io.File
import org.dishus.app.data.HostKeyQuestion
import org.dishus.app.data.checkedSession
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test

/** Against a real sshd; set SSHD_PORTS="a,b" (two servers with different keys) to run it. */
class HostKeysTest {
    @Test fun unknownIsAskedKnownIsNotChangedWarns() {
        val ports = System.getenv("SSHD_PORTS")?.split(",")?.map { it.toInt() }
        assumeTrue(ports != null)
        val file = File.createTempFile("known", null).apply { delete() }
        val asked = mutableListOf<HostKeyQuestion>()
        // Nobody can log in there: what counts is whether it got as far as the login.
        fun reachesLogin(port: Int, answer: Boolean): Boolean {
            val s = checkedSession(file, "nobody", "127.0.0.1", port) { asked += it; answer }
            s.setPassword("x")
            return runCatching { s.connect(5000) }.exceptionOrNull()!!.also { println("$port: $it") }.message!!.contains("Auth", true)
        }
        val (a, b) = ports!!
        assertFalse("refused, so no password is sent", reachesLogin(a, false))
        assertTrue(reachesLogin(a, true))
        assertEquals(2, asked.size)
        assertTrue(asked.all { !it.changed && it.fingerprint.startsWith("SHA256:") })
        assertTrue("known now", reachesLogin(a, false))
        assertEquals(2, asked.size)
        // The same address suddenly has another server's key.
        file.writeText(file.readText().replace("]:$a", "]:$b"))
        assertFalse(reachesLogin(b, false))
        assertTrue(asked.last().changed && asked.last().fingerprint.startsWith("SHA256:"))
        assertTrue("trusted anew", reachesLogin(b, true))
        assertTrue(reachesLogin(b, false))
    }
}
