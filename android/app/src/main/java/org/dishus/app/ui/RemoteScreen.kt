package org.dishus.app.ui

import android.app.Activity
import android.content.res.Configuration
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import org.dishus.app.DishusApp
import org.dishus.app.RemoteController
import uniffi.dishus_core.StreamQuality
import uniffi.dishus_core.StreamSettings

@Composable
fun RemoteScreen(app: DishusApp, pcId: String, onExit: () -> Unit) {
    val controller = remember(pcId) { RemoteController(app, pcId) }
    val ui by controller.ui.collectAsState()
    val bg by app.backgrounded.collectAsState()
    var sheet by remember { mutableStateOf(false) }

    // Never keep controlling the PC from a pocket: drop the session when backgrounded, release
    // everything, and reconnect (fast) when the app comes back.
    LaunchedEffect(bg) { if (bg) controller.stop() else controller.start() }
    DisposableEffect(controller) { onDispose { controller.shutdown() } }
    BackHandler { controller.releaseAll(); onExit() }

    // Landscape: immersive (system bars hidden, an edge swipe shows them for a moment), the PC
    // screen takes the whole display and the keyboard comes and goes with the bottom handle.
    // Rotation doesn't recreate the activity (manifest configChanges): session and stream stay.
    val landscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    var keyboardInLandscape by remember { mutableStateOf(false) }
    val view = LocalView.current
    DisposableEffect(landscape) {
        val window = (view.context as? Activity)?.window
        val bars = window?.let { WindowCompat.getInsetsController(it, view) }
        if (landscape) {
            keyboardInLandscape = false
            bars?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            bars?.hide(WindowInsetsCompat.Type.systemBars())
        }
        onDispose { bars?.show(WindowInsetsCompat.Type.systemBars()) }
    }
    val showKeyboard = !landscape || keyboardInLandscape

    Column(
        Modifier.fillMaxSize().background(Color.Black)
            .then(if (landscape) Modifier else Modifier.safeDrawingPadding()),
    ) {
        // ---- PC screen: 60 % in portrait, all of it in landscape unless the keyboard is up ----
        // Landscape gives the keyboard half the height: at 40 % its seven rows were too flat to hit.
        val keyboardShare = if (landscape) 0.5f else 0.4f
        Box(Modifier.fillMaxWidth().weight(if (showKeyboard) 1f - keyboardShare else 1f)) {
            ScreenView(controller, ui.width, ui.height, app.prefs.pointerSpeed, Modifier.fillMaxSize())
            Row(
                Modifier.align(Alignment.TopEnd).windowInsetsPadding(WindowInsets.displayCutout).padding(8.dp)
                    .glass(P).padding(start = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                // White when live, clay while (re)connecting: the app's only colour.
                Box(Modifier.size(7.dp).background(if (ui.connected) P.label else P.accent, CircleShape))
                // "Direct · 4 ms": the path and the app's own round trip (details in the sheet).
                val kind = ui.path.substringBefore(" ·").replaceFirstChar { it.uppercase() }
                Text(
                    if (ui.connected) "$kind · ${ui.rttMs} ms" else "Connecting",
                    color = P.label, style = MaterialTheme.typography.labelMedium, modifier = Modifier.padding(start = 8.dp),
                )
                if (ui.audioSupported) {
                    // One tap: PC sound on/off (off until first turned on).
                    IconButton(onClick = { controller.setAudio(!ui.audioOn) }) {
                        Icon(
                            if (ui.audioOn) SoundOn else SoundOff,
                            if (ui.audioOn) "Turn PC sound off" else "Turn PC sound on",
                            tint = if (ui.audioOn) P.label else P.secondary, modifier = Modifier.size(20.dp),
                        )
                    }
                }
                IconButton(onClick = { sheet = true }) {
                    Icon(Icons.Filled.Settings, "Stream settings", tint = P.label, modifier = Modifier.size(20.dp))
                }
            }
            if (!ui.connected) {
                Text(
                    ui.status, color = P.secondary, modifier = Modifier.align(Alignment.Center).padding(24.dp),
                    style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center,
                )
            }
            if (landscape) {
                KeyboardHandle(keyboardInLandscape, Modifier.align(Alignment.BottomCenter)) { keyboardInLandscape = it }
            }
        }
        // ---- 40 %: keyboard ----
        if (showKeyboard) {
            PcKeyboard(controller, ui.mods, app.prefs.haptics, Modifier.fillMaxWidth().weight(keyboardShare))
        }
    }

    ui.notice?.let { n ->
        AlertDialog(
            onDismissRequest = { controller.clearNotice() },
            text = { Text(n) },
            confirmButton = { TextButton(onClick = { controller.clearNotice() }) { Text("OK") } },
        )
    }
    if (ui.fatal) {
        AlertDialog(
            onDismissRequest = onExit,
            title = { Text("Session ended") },
            text = { Text(ui.status) },
            confirmButton = { TextButton(onClick = onExit) { Text("Back") } },
        )
    }
    if (sheet) QuickSettings(app, controller, onDismiss = { sheet = false }, onDisconnect = { sheet = false; onExit() })
}

/** Small pill above the bottom edge (clear of the system's home swipe): tap toggles the
 * keyboard, a drag up shows it, a drag down hides it. Its own gestures only, so touches on the
 * PC screen (the mouse) can't trigger it. */
@Composable
private fun KeyboardHandle(shown: Boolean, modifier: Modifier, onChange: (Boolean) -> Unit) {
    var drag by remember { mutableStateOf(0f) }
    Box(
        modifier.padding(bottom = 6.dp).size(width = 96.dp, height = 28.dp)
            .clickable { onChange(!shown) }
            .pointerInput(shown) {
                detectVerticalDragGestures(
                    onDragStart = { drag = 0f },
                    onDragEnd = {
                        if (drag < -24.dp.toPx()) onChange(true) else if (drag > 24.dp.toPx()) onChange(false)
                    },
                ) { _, dy -> drag += dy }
            },
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.size(width = 44.dp, height = 5.dp).glass(P, RoundedCornerShape(3.dp)).background(Color(0x80FFFFFF)))
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun QuickSettings(app: DishusApp, c: RemoteController, onDismiss: () -> Unit, onDisconnect: () -> Unit) {
    val ui by c.ui.collectAsState()
    var s by remember { mutableStateOf(app.prefs.stream) }
    var appSettings by remember { mutableStateOf(false) }
    fun apply(n: StreamSettings) { s = n; c.applyStream(n) }

    ModalBottomSheet(onDismissRequest = onDismiss, containerColor = Color(0xFF0A0A0A), scrimColor = Color(0x99000000)) {
        Column(Modifier.padding(horizontal = 20.dp).navigationBarsPadding().padding(bottom = 12.dp).verticalScroll(rememberScrollState())) {
            Row(Modifier.fillMaxWidth().padding(bottom = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Stream", style = MaterialTheme.typography.headlineSmall, color = P.label)
                    // One line of state: path, round trip, picture size and encoder.
                    val kind = ui.path.substringBefore(" ·").replaceFirstChar { it.uppercase() }
                    Text(
                        if (ui.connected) "$kind · ${ui.rttMs} ms · ${ui.width}×${ui.height} · ${ui.encoder}" else ui.status,
                        style = MaterialTheme.typography.bodySmall, color = P.secondary, maxLines = 2,
                    )
                }
                QuietButton("Done", onClick = onDismiss)
            }
            Section {
                SegmentedRow("Frame rate", listOf("Auto" to 0, "30" to 30, "60" to 60), s.fps.toInt()) { apply(s.copy(fps = it.toUByte())) }
                RowDivider()
                SegmentedRow(
                    "Quality",
                    listOf("Auto" to StreamQuality.AUTO, "Low" to StreamQuality.LOW, "Medium" to StreamQuality.MEDIUM, "High" to StreamQuality.HIGH),
                    s.quality,
                ) { apply(s.copy(quality = it)) }
                RowDivider()
                SegmentedRow(
                    "Resolution",
                    listOf("Phone" to org.dishus.app.data.Prefs.PHONE_HEIGHT, "Native" to 0, "1080p" to 1080, "720p" to 720),
                    s.maxHeight.toInt(),
                ) { apply(s.copy(maxHeight = it.toUShort())) }
                if (ui.monitors.size > 1) {
                    RowDivider()
                    SegmentedRow("Monitor", ui.monitors.map { it.name to it.index.toInt() }, s.monitor.toInt()) { apply(s.copy(monitor = it.toUByte())) }
                }
            }
            if (ui.audioSupported) {
                Section {
                    SwitchRow("PC sound", ui.audioOn) { c.setAudio(it) }
                    if (ui.audioOn) {
                        RowDivider()
                        var vol by remember { mutableStateOf(app.prefs.audioVolume) }
                        Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                            Icon(SoundOff, "Quieter", tint = P.tertiary, modifier = Modifier.size(18.dp))
                            Slider(value = vol, onValueChange = { vol = it; c.setVolume(it) }, modifier = Modifier.weight(1f).padding(horizontal = 10.dp))
                            Icon(SoundOn, "Louder", tint = P.tertiary, modifier = Modifier.size(18.dp))
                        }
                    }
                }
            }
            val soon = expiresSoon(ui.expiresAt)
            Section(
                footer = if (ui.connected) null else "Connect to renew.",
            ) {
                ListRow(
                    "Renew pairing", subtitle = expiryText(ui.expiresAt).replaceFirstChar { it.uppercase() },
                    subtitleColor = if (soon) P.accent else null,
                    trailing = {
                        if (ui.connected) {
                            PillButton("30 days") { c.renew(30) }
                            Spacer(Modifier.width(8.dp))
                            PillButton("6 months") { c.renew(180) }
                            Spacer(Modifier.width(12.dp))
                        }
                    },
                )
            }
            Section {
                ListRow("Release all keys", onClick = { c.releaseAll() })
                RowDivider()
                ListRow("App settings", chevron = true, onClick = { appSettings = true })
                RowDivider()
                ListRow("Disconnect", destructive = true, onClick = { c.releaseAll(); onDisconnect() })
            }
        }
    }
    if (appSettings) AppSettingsDialog(app) { appSettings = false }
}
