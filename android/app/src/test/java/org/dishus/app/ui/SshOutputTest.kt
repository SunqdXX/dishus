package org.dishus.app.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SshOutputTest {
    @Test fun friendlyErrors() {
        assertEquals("Wrong username or password.", friendlyError(com.jcraft.jsch.JSchException("Auth fail"), "h", "22"))
        assertEquals("No answer from h. Is it on, on the same network, with SSH turned on there?",
            friendlyError(com.jcraft.jsch.JSchException("timeout: socket is not established"), "h", "22"))
        assertTrue(friendlyError(com.jcraft.jsch.JSchException("x", java.net.ConnectException()), "h", "2222").contains("port 2222"))
        assertTrue(friendlyError(com.jcraft.jsch.JSchException("x", java.net.UnknownHostException()), "pc", "22").startsWith("Can't find"))
    }

    @Test fun oldServerIsExplained() {
        val raw = "Algorithm negotiation fail: algorithmName=\"kex\" jschProposal=\"curve25519-sha256,ecdh-sha2-nistp256\" " +
            "serverProposal=\"diffie-hellman-group1-sha1\""
        val direct = friendlyError(com.jcraft.jsch.JSchException(raw), "192.168.1.1", "22")
        assertTrue(direct, direct.startsWith("The SSH server at 192.168.1.1 is too old"))
        assertTrue(direct, direct.contains("only offers: diffie-hellman-group1-sha1"))
        assertTrue(direct, direct.contains("router"))
        val tunnel = friendlyError(com.jcraft.jsch.JSchException(raw), "LS", "22", viaDishus = true)
        assertTrue(tunnel, tunnel.contains("Update the SSH server on that PC"))
        assertTrue(tunnel, !tunnel.contains("router"))
        // No proposal in the message: still the same explanation, without the list.
        assertTrue(friendlyError(com.jcraft.jsch.JSchException("Algorithm negotiation fail"), "h", "22").contains("too old"))
    }

    @Test fun friendlyErrorsViaDishus() {
        assertTrue(friendlyError(RuntimeException("SshOff"), "LS", "22", viaDishus = true).contains("enabled = true"))
        assertTrue(friendlyError(RuntimeException("SshNoServer"), "LS", "22", viaDishus = true).contains("no SSH server is running"))
        assertTrue(friendlyError(RuntimeException("Lockdown"), "LS", "22", viaDishus = true).contains("dishus unlock"))
        assertTrue(friendlyError(RuntimeException("timed out reaching the PC"), "LS", "22", viaDishus = true).startsWith("Can't reach LS"))
        assertEquals("Wrong username or password.", friendlyError(com.jcraft.jsch.JSchException("Auth fail"), "LS", "22", viaDishus = true))
    }
}
