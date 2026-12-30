package org.dishus.app.ui

import com.jcraft.jsch.JSch
import org.junit.Test

class ChannelTransportTest {
    /** The PC ends the session while the terminal is on screen, then the keyboard hides. */
    @Test
    fun resizeAfterCloseIsIgnored() {
        val t = ChannelTransport(JSch().getSession("user", "127.0.0.1", 22)) { }
        t.close()
        t.resize(80, 24)
    }
}
