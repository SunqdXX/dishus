package org.dishus.app

import android.content.pm.ApplicationInfo
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.Text
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.fragment.app.FragmentActivity
import org.dishus.app.ui.DishusTheme
import org.dishus.app.ui.HomeScreen
import org.dishus.app.ui.LockScreen
import org.dishus.app.ui.RemoteScreen
import org.dishus.app.ui.SshLink
import org.dishus.app.ui.SshScreen
import org.dishus.app.ui.TermuxTerminal
import org.dishus.app.ui.screenPc

/** FragmentActivity (not ComponentActivity) because BiometricPrompt needs it. */
class MainActivity : FragmentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Secure from the first frame; Root relaxes it only when unlocked AND the user allowed
        // screenshots in Settings.
        window.setFlags(WindowManager.LayoutParams.FLAG_SECURE, WindowManager.LayoutParams.FLAG_SECURE)
        enableEdgeToEdge()
        val app = application as DishusApp
        setContent {
            DishusTheme {
                // The Surface supplies the theme background AND the content colour; without it
                // plain Text falls back to black and is invisible on a dark window.
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0) {
                        // Debug APKs are test builds for developers; say so on every screen.
                        Column {
                            Text("TEST BUILD · for developers, not the official app",
                                color = Color.White, fontSize = 12.sp, textAlign = TextAlign.Center,
                                modifier = Modifier.fillMaxWidth().background(Color(0xFFB3261E))
                                    .windowInsetsPadding(WindowInsets.statusBars).padding(vertical = 4.dp))
                            Box(Modifier.weight(1f).consumeWindowInsets(WindowInsets.statusBars)) { Root(app, this@MainActivity) }
                        }
                    } else Root(app, this)
                }
            }
        }
    }
}

@Composable
private fun Root(app: DishusApp, activity: FragmentActivity) {
    val locked by app.locked.collectAsState()
    val shotsAllowed by app.screenshotsAllowed.collectAsState()
    // The lock screen (password entry) is always protected; elsewhere it's the user's choice.
    val secure = locked || !shotsAllowed
    SideEffect {
        if (secure) activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        else activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }
    var remotePc by rememberSaveable { mutableStateOf<String?>(null) }
    // The SSH session lives here, not in its screen: it has to survive going from the terminal to
    // the split (PC screen + terminal) and to the PC screen. Locking ends it.
    val link = remember { SshLink() }
    DisposableEffect(Unit) { onDispose { link.close() } }
    LaunchedEffect(locked) { if (locked) link.close() }

    if (locked) {
        remotePc = null
        LockScreen(app, activity)
        return
    }
    // Fast connect: straight to the last PC after each unlock.
    LaunchedEffect(Unit) {
        if (app.prefs.autoConnect) {
            val pcs = runCatching { app.core.pairedPcs() }.getOrDefault(emptyList())
            val target = pcs.firstOrNull { it.id == app.prefs.lastPcId } ?: pcs.singleOrNull()
            if (target != null) remotePc = target.id
        }
    }
    var ssh by rememberSaveable { mutableStateOf(false) }
    // PC screen + SSH terminal together. Not saved: after the process dies there is no session to show.
    var split by remember { mutableStateOf(false) }
    val pc = remotePc
    // Back on the home screen with no SSH screen open, nothing may keep a shell running unseen.
    LaunchedEffect(ssh, remotePc) { if (!ssh && remotePc == null) link.close() }
    val splitPc = remember(link.term, link.pcId) { if (link.live) link.screenPc(app) else null }
    val inSplit = split && link.live && pc != null
    // The terminal under (or beside) the PC screen; typed explicitly so it is a composable lambda.
    val splitTerminal: @Composable (Modifier) -> Unit = { m ->
        link.term?.let { t ->
            TermuxTerminal(
                t, link.label, modifier = m, split = true,
                onClose = { link.close(); split = false; ssh = false },
                onFull = { split = false; ssh = true; remotePc = null },
                onHide = { split = false; ssh = false },
            )
        }
    }
    when {
        // One call site for the PC screen, so the stream stays up when the terminal comes and goes.
        pc != null && (inSplit || !ssh) -> RemoteScreen(
            app, pc,
            // Back/Disconnect: with an SSH session open that is the terminal alone, else the home screen.
            onExit = { split = false; ssh = link.live; remotePc = null },
            terminal = if (inSplit) splitTerminal else null,
            onShowTerminal = if (!inSplit && link.live) ({ split = true; ssh = true }) else null,
        )
        ssh -> SshScreen(
            app, link,
            onSplit = splitPc?.let { id -> ({ remotePc = id; split = true }) },
            onExit = { ssh = false },
        )
        else -> HomeScreen(app, onConnect = { id -> app.prefs.lastPcId = id; remotePc = id }, onSsh = { ssh = true })
    }
}
