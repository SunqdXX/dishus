package org.dishus.app.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.termux.terminal.TerminalSession
import org.dishus.app.DishusApp
import uniffi.dishus_core.SshTunnel

/**
 * The live SSH session. It belongs to the app's root, not to a screen, so it survives moving between
 * the terminal, the split (PC screen above the terminal) and the PC screen. It ends when you close
 * it, when the app locks, or when you leave for the home screen.
 */
class SshLink {
    var term by mutableStateOf<TerminalSession?>(null)
    var tunnel: SshTunnel? = null

    /** What the terminal's title bar says: `user@pc`. */
    var label by mutableStateOf("")

    /** The paired PC the session runs through; "" when it was reached by a typed address. */
    var pcId by mutableStateOf("")

    val live: Boolean get() = term != null

    fun close() {
        term?.finishIfRunning(); term = null
        runCatching { tunnel?.stop(); tunnel?.close() }; tunnel = null
    }
}

/**
 * The PC whose screen goes with this session: the paired PC it runs through or, for a typed
 * address, the only paired PC there is. Null when it isn't clear which one (then no split).
 */
fun SshLink.screenPc(app: DishusApp): String? =
    pcId.takeIf { it.isNotEmpty() }
        ?: runCatching { app.core.pairedPcs() }.getOrDefault(emptyList()).singleOrNull()?.id
