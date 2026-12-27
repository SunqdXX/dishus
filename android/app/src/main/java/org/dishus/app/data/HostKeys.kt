package org.dishus.app.data

import com.jcraft.jsch.JSch
import com.jcraft.jsch.Session
import com.jcraft.jsch.UIKeyboardInteractive
import com.jcraft.jsch.UserInfo
import java.io.File

/** An SSH server whose key this phone has not confirmed yet, or ([changed]) not the one it knows. */
class HostKeyQuestion(val host: String, val fingerprint: String, val changed: Boolean)

/**
 * SSH to an address the user typed. Its host key is checked against the ones confirmed before
 * ([file]); for anything else [ask] decides, before the password is sent. (Through DiShus the
 * tunnel already proves which PC it is.)
 */
fun checkedSession(file: File, user: String, host: String, port: Int, ask: (HostKeyQuestion) -> Boolean): Session {
    file.createNewFile() // JSch only writes to a file that exists
    val jsch = JSch().apply { setKnownHosts(file.path) }
    val name = if (port == 22) host else "[$host]:$port"
    val known = jsch.hostKeyRepository.getHostKey(name, null).orEmpty().isNotEmpty()
    return jsch.getSession(user, host, port).apply {
        setConfig("StrictHostKeyChecking", "ask")
        setUserInfo(object : UserInfo, UIKeyboardInteractive {
            override fun promptYesNo(message: String) =
                ask(HostKeyQuestion(name, Regex("SHA256:[A-Za-z0-9+/=]+").find(message)?.value ?: message, known))
            override fun showMessage(message: String) {}
            // The password is set on the session; nothing else is ever asked for.
            override fun getPassphrase(): String? = null
            override fun getPassword(): String? = null
            override fun promptPassword(message: String) = false
            override fun promptPassphrase(message: String) = false
            override fun promptKeyboardInteractive(
                destination: String?, name: String?, instruction: String?, prompt: Array<out String>?, echo: BooleanArray?,
            ): Array<String>? = null
        })
    }
}
