package org.dishus.app.ui

import android.app.Activity
import android.content.res.Configuration
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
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
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Check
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
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.ui.platform.LocalContext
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

/**
 * [terminal] is the SSH terminal shown with the screen (the split): it takes the keyboard's place,
 * under the screen in portrait and beside it in landscape, and is given its size. [onShowTerminal]
 * is set when an SSH session is live but hidden: it adds a button that brings it back.
 */
@Composable
fun RemoteScreen(
    app: DishusApp, pcId: String, onExit: () -> Unit,
    terminal: (@Composable (Modifier) -> Unit)? = null,
    onShowTerminal: (() -> Unit)? = null,
) {
    val controller = remember(pcId) { RemoteController(app, pcId) }
    val ui by controller.ui.collectAsState()
    val bg by app.backgrounded.collectAsState()
    var sheet by remember { mutableStateOf(false) }
    var filesWarning by remember { mutableStateOf(false) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        app.pickerClosed()
        controller.sendFiles(uris)
    }
    fun pickFiles() {
        app.pickerOpening()
        runCatching { picker.launch(arrayOf("*/*")) }.onFailure { app.pickerClosed() }
    }
    fun sendFiles() {
        when {
            ui.transfer != null -> {}
            ui.filesInfo?.enabled != true -> controller.showNotice(FILES_OFF)
            !app.prefs.filesWarned -> filesWarning = true
            else -> pickFiles()
        }
    }

    // Never keep controlling the PC from a pocket: drop the session when backgrounded, release
    // everything, and reconnect (fast) when the app comes back.
    LaunchedEffect(bg) { if (bg) controller.stop() else controller.start() }
    DisposableEffect(controller) { onDispose { controller.shutdown() } }
    BackHandler { controller.releaseAll(); onExit() }
    // Watching the PC or sending a file isn't touching the phone: don't let it sleep meanwhile.
    val view = LocalView.current
    DisposableEffect(ui.connected) {
        view.keepScreenOn = ui.connected
        onDispose { view.keepScreenOn = false }
    }

    // Landscape: immersive (system bars hidden, an edge swipe shows them for a moment), the PC
    // screen takes the whole display and the keyboard comes and goes with the bottom handle.
    // Rotation doesn't recreate the activity (manifest configChanges): session and stream stay.
    val landscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    var keyboardInLandscape by remember { mutableStateOf(false) }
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
    val split = terminal != null
    val showKeyboard = !split && (!landscape || keyboardInLandscape)

    // ---- PC screen: 60 % in portrait, all of it in landscape unless the keyboard is up ----
    // Landscape gives the keyboard half the height: at 40 % its seven rows were too flat to hit.
    val keyboardShare = if (landscape) 0.5f else 0.4f
    val screenBox: @Composable (Modifier) -> Unit = { boxModifier ->
        Box(boxModifier) {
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
                if (ui.connected && ui.monitors.size > 1) {
                    // "1/2": which monitor; a tap goes to the next one.
                    IconButton(
                        onClick = { controller.nextMonitor() },
                        modifier = Modifier.semantics { contentDescription = "Next monitor" },
                    ) {
                        Text("${ui.monitor + 1}/${ui.monitors.size}", color = P.label, style = MaterialTheme.typography.labelMedium)
                    }
                }
                if (onShowTerminal != null) {
                    // An SSH session is open: bring its terminal back under the screen.
                    IconButton(
                        onClick = onShowTerminal,
                        modifier = Modifier.semantics { contentDescription = "Show the SSH terminal" },
                    ) {
                        Text(">_", color = P.label, style = MaterialTheme.typography.labelMedium)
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
            ui.recordingSince?.let { since ->
                // portrait: under the status pill (side by side they collide at large font sizes)
                RecordingPill(
                    since,
                    if (landscape) Modifier.align(Alignment.TopStart).windowInsetsPadding(WindowInsets.displayCutout).padding(8.dp)
                    else Modifier.align(Alignment.TopEnd).padding(top = 64.dp, end = 8.dp),
                ) {
                    controller.stopRecording()
                }
            }
            ui.transfer?.let { t ->
                TransferBar(
                    t, Modifier.align(Alignment.BottomCenter).padding(bottom = if (landscape) 44.dp else 10.dp),
                ) { if (t.fromPc) controller.cancelReceive() else controller.cancelSend() }
            }
            if (landscape && !split) {
                KeyboardHandle(keyboardInLandscape, Modifier.align(Alignment.BottomCenter)) { keyboardInLandscape = it }
            }
        }
    }
    val frame = Modifier.fillMaxSize().background(Color.Black)
    if (terminal != null && landscape) {
        // Split, landscape: the screen on the left, the terminal on the right.
        Row(frame) {
            screenBox(Modifier.fillMaxHeight().weight(0.6f))
            terminal(Modifier.fillMaxHeight().weight(0.4f).windowInsetsPadding(WindowInsets.displayCutout).imePadding())
        }
    } else {
        Column(frame.then(if (landscape) Modifier else Modifier.safeDrawingPadding())) {
            screenBox(Modifier.fillMaxWidth().weight(if (terminal != null) 0.4f else if (showKeyboard) 1f - keyboardShare else 1f))
            // ---- 40 %: keyboard, or the SSH terminal in its place ----
            if (terminal != null) {
                terminal(Modifier.fillMaxWidth().weight(0.6f))
            } else if (showKeyboard) {
                PcKeyboard(
                    controller, ui.mods, app.prefs.haptics,
                    Modifier.fillMaxWidth().weight(keyboardShare)
                        .windowInsetsPadding(if (landscape) WindowInsets.displayCutout.only(WindowInsetsSides.Horizontal) else WindowInsets(0)),
                )
            }
        }
    }

    ui.notice?.let { n ->
        val context = LocalContext.current
        val open = ui.openUri
        AlertDialog(
            onDismissRequest = { controller.clearNotice() },
            text = { Text(n) },
            confirmButton = { TextButton(onClick = { controller.clearNotice() }) { Text("OK") } },
            dismissButton = if (ui.galleryFiles.isNotEmpty()) {
                {
                    val files = ui.galleryFiles
                    TextButton(onClick = { controller.clearNotice(); controller.saveToGallery(files) }) {
                        Text("Save to gallery", color = P.secondary)
                    }
                }
            } else open?.let {
                {
                    TextButton(onClick = {
                        controller.clearNotice()
                        val view = android.content.Intent(android.content.Intent.ACTION_VIEW)
                            .setDataAndType(open, ui.openMime)
                            .addFlags(android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        runCatching { context.startActivity(view) }
                            .onFailure { controller.showNotice("No app on this phone opens this kind of file.") }
                    }) { Text("Open", color = P.secondary) }
                }
            },
        )
    }
    ui.offer?.let { o ->
        AlertDialog(
            onDismissRequest = {},
            title = { Text("File from the PC") },
            text = {
                Column {
                    Text("${o.name}\n${sizeText(o.size)}", color = P.label)
                    Spacer(Modifier.height(12.dp))
                    Text(
                        "Saved in Downloads/DiShus; nothing is replaced. Only accept files you expect. Beta.",
                        color = P.secondary, style = MaterialTheme.typography.bodySmall,
                    )
                }
            },
            confirmButton = { TextButton(onClick = { controller.answerOffer(true) }) { Text("Accept") } },
            dismissButton = { TextButton(onClick = { controller.answerOffer(false) }) { Text("Decline", color = P.secondary) } },
        )
    }
    if (filesWarning) {
        AlertDialog(
            onDismissRequest = { filesWarning = false },
            title = { Text("Send files to the PC") },
            text = { Text(FILES_WARNING, color = P.secondary) },
            confirmButton = {
                TextButton(onClick = { filesWarning = false; app.prefs.filesWarned = true; pickFiles() }) { Text("Choose files") }
            },
            dismissButton = { TextButton(onClick = { filesWarning = false }) { Text("Not now", color = P.secondary) } },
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
    if (sheet) {
        QuickSettings(
            app, controller, onDismiss = { sheet = false }, onDisconnect = { sheet = false; onExit() },
            onSendFiles = { sheet = false; sendFiles() },
            onScreenshot = { sheet = false; controller.screenshot() },
            onRecord = { sheet = false; if (ui.recordingSince == null) controller.startRecording() else controller.stopRecording() },
        )
    }
}

/** Small pill above the bottom edge (clear of the system's home swipe): tap toggles the
 * keyboard, a drag up shows it, a drag down hides it. Its own gestures only, so touches on the
 * PC screen (the mouse) can't trigger it. */
@Composable
private fun KeyboardHandle(shown: Boolean, modifier: Modifier, onChange: (Boolean) -> Unit) {
    var drag by remember { mutableStateOf(0f) }
    Box(
        modifier.size(width = 96.dp, height = 48.dp)
            .clickable(onClickLabel = if (shown) "Hide" else "Show", role = Role.Button) { onChange(!shown) }
            .semantics { contentDescription = "Keyboard" }
            .pointerInput(shown) {
                detectVerticalDragGestures(
                    onDragStart = { drag = 0f },
                    onDragEnd = {
                        if (drag < -24.dp.toPx()) onChange(true) else if (drag > 24.dp.toPx()) onChange(false)
                    },
                ) { _, dy -> drag += dy }
            },
        contentAlignment = Alignment.BottomCenter,
    ) {
        Box(Modifier.padding(bottom = 17.dp).size(width = 44.dp, height = 5.dp).glass(P, RoundedCornerShape(3.dp)).background(Color(0x80FFFFFF)))
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun QuickSettings(
    app: DishusApp, c: RemoteController, onDismiss: () -> Unit, onDisconnect: () -> Unit, onSendFiles: () -> Unit,
    onScreenshot: () -> Unit, onRecord: () -> Unit,
) {
    val ui by c.ui.collectAsState()
    var s by remember { mutableStateOf(c.stream()) }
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
            }
            if (ui.monitors.size > 1) {
                Section("Monitor") {
                    ui.monitors.forEachIndexed { i, m ->
                        if (i > 0) RowDivider()
                        ListRow(
                            m.name, subtitle = "${m.width}×${m.height}", onClick = { apply(s.copy(monitor = m.index)) },
                            trailing = {
                                if (m.index.toInt() == ui.monitor) {
                                    Icon(Icons.Filled.Check, "Watching", tint = P.label, modifier = Modifier.padding(end = 12.dp))
                                }
                            },
                        )
                    }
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
                // title and expiry on one line, the two choices under it: fits large font sizes
                ListRow(
                    "Renew pairing", subtitle = expiryText(ui.expiresAt).replaceFirstChar { it.uppercase() },
                    subtitleColor = if (soon) P.accent else null,
                )
                if (ui.connected) {
                    Row(Modifier.padding(start = 10.dp, end = 16.dp, bottom = 8.dp)) {
                        PillButton("30 days") { c.renew(30) }
                        Spacer(Modifier.width(8.dp))
                        PillButton("6 months") { c.renew(180) }
                    }
                }
            }
            Section(
                "Capture",
                footer = "Saved at the stream's size, without the phone's buttons. Recordings keep the PC's " +
                    "sound when it's on. Files stay in the app until you save them to the gallery.",
            ) {
                ListRow("Screenshot", enabled = ui.connected, onClick = onScreenshot)
                RowDivider()
                ListRow(
                    if (ui.recordingSince == null) "Record" else "Stop recording",
                    enabled = ui.connected || ui.recordingSince != null, onClick = onRecord,
                    destructive = ui.recordingSince != null,
                )
                val kept = remember(ui.recordingSince, ui.notice) { if (ui.recordingSince == null) c.captures() else emptyList() }
                if (kept.isNotEmpty()) {
                    RowDivider()
                    ListRow("Not in the gallery yet", value = "${kept.size}", chevron = true, onClick = { onDismiss(); c.showCaptures(kept) })
                }
            }
            Section {
                if (ui.filesSupported) {
                    ListRow(
                        "Send files to the PC", value = "Beta", chevron = true, onClick = onSendFiles,
                        subtitle = ui.filesInfo?.let { if (it.enabled) "Up to ${it.maxBytes.toLong() shr 20} MB each" else "Off on this PC" },
                    )
                    RowDivider()
                }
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

/** A file on its way, over the bottom of the picture: name, progress, speed, Cancel. */
@Composable
private fun TransferBar(t: org.dishus.app.Transfer, modifier: Modifier, onCancel: () -> Unit) {
    Column(modifier.padding(horizontal = 12.dp).fillMaxWidth().glass(P, RoundedCornerShape(16.dp)).padding(start = 14.dp, top = 8.dp, bottom = 8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                val pct = if (t.size > 0) (t.sent * 100 / t.size).toInt() else 100
                val count = if (t.count > 1) "${t.index}/${t.count} · " else ""
                Text(
                    (if (t.fromPc) "From the PC · " else "To the PC · ") + count + t.name,
                    color = P.label, style = MaterialTheme.typography.labelMedium, maxLines = 1,
                    overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                )
                Text(
                    if (!t.fromPc && t.sent >= t.size) "Saving on the PC…"
                    else "$pct % of ${sizeText(t.size)} · ${"%.1f".format(t.mbPerSec)} MB/s · beta",
                    color = P.secondary, style = MaterialTheme.typography.labelSmall,
                )
            }
            QuietButton("Cancel", color = P.accent, onClick = onCancel)
        }
        LinearProgressIndicator(
            progress = { if (t.size > 0) t.sent.toFloat() / t.size else 1f },
            modifier = Modifier.fillMaxWidth().padding(end = 14.dp, top = 4.dp),
            color = P.label, trackColor = P.fill, drawStopIndicator = {},
        )
    }
}

private fun sizeText(bytes: Long) = if (bytes >= 1_000_000) "%.1f MB".format(bytes / 1e6) else "${(bytes + 999) / 1000} KB"

private const val FILES_OFF =
    "File sending is turned off on this PC. To turn it on, set enabled = true under [files] in DiShus's " +
        "config.toml on the PC and restart DiShus."

private const val FILES_WARNING =
    "Files go to the Downloads/DiShus folder on the PC. DiShus never opens them and never " +
        "replaces a file that is already there.\n\nOnly send files you trust: a file can harm the PC " +
        "if someone opens it there. Keep this screen open until the transfer is done. Beta."

/** Shown while recording: a clay dot, the time, and Stop. */
@Composable
private fun RecordingPill(since: Long, modifier: Modifier, onStop: () -> Unit) {
    var now by remember { mutableStateOf(android.os.SystemClock.elapsedRealtime()) }
    LaunchedEffect(since) {
        while (true) { now = android.os.SystemClock.elapsedRealtime(); kotlinx.coroutines.delay(500) }
    }
    val secs = ((now - since) / 1000).coerceAtLeast(0)
    Row(modifier.glass(P).padding(start = 14.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(8.dp).background(P.accent, CircleShape))
        Text(
            "REC  %d:%02d".format(secs / 60, secs % 60), color = P.label,
            style = MaterialTheme.typography.labelMedium, modifier = Modifier.padding(start = 8.dp),
        )
        QuietButton("Stop", color = P.label, onClick = onStop)
    }
}
