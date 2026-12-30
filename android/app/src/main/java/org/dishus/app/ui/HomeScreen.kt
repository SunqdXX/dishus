package org.dishus.app.ui

import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import androidx.compose.runtime.collectAsState
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.dishus.app.DishusApp
import uniffi.dishus_core.PcInfo
import uniffi.dishus_core.RelaySettings

fun expiryText(expiresAt: Long): String {
    val left = expiresAt - System.currentTimeMillis() / 1000
    return when {
        left <= 0 -> "expired"
        left >= 86_400 -> "expires in ${(left + 43_200) / 86_400} d"
        else -> "expires in ${left / 3600} h"
    }
}

/** A pairing that needs renewing soon (or already has expired). */
fun expiresSoon(expiresAt: Long) = expiresAt - System.currentTimeMillis() / 1000 < 7 * 86_400

/** Top of a main screen: the brand on the left, the screen's buttons on the right, then the title. */
@Composable
fun ScreenTop(title: String, brand: Boolean = true, actions: @Composable () -> Unit = {}) {
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().height(56.dp), verticalAlignment = Alignment.CenterVertically) {
            if (brand) Brand(Modifier.padding(start = 4.dp))
            Spacer(Modifier.weight(1f))
            actions()
        }
        if (title.isNotEmpty()) {
            Text(title, style = MaterialTheme.typography.headlineLarge, color = P.label, modifier = Modifier.padding(start = 2.dp, top = 20.dp, bottom = 24.dp))
        }
    }
}

@Composable
fun HomeScreen(app: DishusApp, onConnect: (String) -> Unit, onSsh: () -> Unit) {
    var pcs by remember { mutableStateOf(runCatching { app.core.pairedPcs() }.getOrDefault(emptyList())) }
    var pairing by remember { mutableStateOf(false) }
    var pairError by remember { mutableStateOf<String?>(null) }
    var pasteOpen by remember { mutableStateOf(false) }
    var settingsOpen by remember { mutableStateOf(false) }
    var updateOpen by remember { mutableStateOf(false) }
    val update by app.updates.offer.collectAsState()
    var forget by remember { mutableStateOf<PcInfo?>(null) }
    // Confirmed but not yet carried out: hidden from the list, undoable for a few seconds.
    var pendingForget by remember { mutableStateOf<PcInfo?>(null) }
    val scope = rememberCoroutineScope()

    fun commitForget() {
        val pc = pendingForget ?: return
        pendingForget = null
        runCatching { app.core.forgetPc(pc.id); app.persistVault() }
        app.vault.forgetSshLogin(pc.id)
        pcs = runCatching { app.core.pairedPcs() }.getOrDefault(emptyList())
    }
    LaunchedEffect(pendingForget) {
        if (pendingForget != null) { delay(6_000); commitForget() }
    }
    // Leaving the screen or the app carries out a pending forget rather than dropping it; a
    // locked vault can't be changed, so that has to happen before the lock.
    DisposableEffect(Unit) {
        app.onLeaving = { commitForget() }
        onDispose { app.onLeaving = null; commitForget() }
    }

    fun pair(link: String) {
        pairing = true; pairError = null
        scope.launch {
            try {
                val pc = app.core.pair(link.trim(), (Build.MODEL ?: "Android").take(64))
                app.persistVault()
                pcs = app.core.pairedPcs()
                app.prefs.lastPcId = pc.id
            } catch (e: Exception) {
                pairError = e.message ?: "Pairing failed"
            } finally {
                pairing = false
            }
        }
    }

    val scanner = rememberLauncherForActivityResult(ScanContract()) { r -> r.contents?.let { pair(it) } }
    val scan = {
        scanner.launch(
            ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                .setPrompt("Scan the code from dishus pair").setBeepEnabled(false).setOrientationLocked(false),
        )
    }
    val shown = pcs.filter { it.id != pendingForget?.id }
    val firstRun = shown.isEmpty() && pendingForget == null

    LazyColumn(Modifier.fillMaxSize().background(P.bg).safeDrawingPadding().padding(horizontal = 20.dp)) {
        item {
            ScreenTop(if (firstRun) "" else "Your PCs") {
                IconButton(onClick = onSsh) { Icon(Terminal, "SSH", tint = P.secondary) }
                IconButton(onClick = { settingsOpen = true }) { Icon(Icons.Outlined.Settings, "Settings", tint = P.secondary) }
                IconButton(onClick = { app.lockNow() }) { Icon(Icons.Outlined.Lock, "Lock the app", tint = P.secondary) }
            }
        }
        update?.let { o -> item { UpdateRow(o) { updateOpen = true } } }
        if (firstRun) {
            // First run: one thing to do.
            item {
                Column(
                    // The rest of the screen, more when the text needs it (landscape, large fonts).
                    Modifier.heightIn(min = (LocalConfiguration.current.screenHeightDp - 150).dp).fillMaxWidth().padding(horizontal = 4.dp),
                    verticalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column(Modifier.padding(top = 48.dp, bottom = 32.dp)) {
                        SetupSteps(2)
                        Spacer(Modifier.height(24.dp))
                        Text("Pair your\nfirst PC", style = MaterialTheme.typography.headlineLarge, color = P.label)
                        Spacer(Modifier.height(16.dp))
                        Text(
                            buildAnnotatedString {
                                append("Run ")
                                withStyle(SpanStyle(color = P.label, fontFamily = FontFamily.Monospace)) { append("dishus pair") }
                                append(" on the PC, then scan the code it shows.")
                            },
                            style = MaterialTheme.typography.bodyLarge, color = P.secondary,
                        )
                    }
                    // Low on the screen, where the thumb is.
                    Column {
                        pairError?.let {
                            Text(it, style = MaterialTheme.typography.bodyMedium, color = P.accent, modifier = Modifier.padding(bottom = 16.dp))
                        }
                        PrimaryButton(if (pairing) "Pairing…" else "Scan the code", enabled = !pairing) { scan() }
                        Spacer(Modifier.height(4.dp))
                        QuietButton("Paste a link instead", Modifier.fillMaxWidth(), color = P.secondary) { pasteOpen = true }
                    }
                }
            }
            return@LazyColumn
        }
        if (shown.isNotEmpty()) {
            item {
                Section {
                    shown.forEachIndexed { i, pc ->
                        key(pc.id) {
                            if (i > 0) RowDivider()
                            val exp = pc.expiresAt.toLong()
                            val sameName = shown.count { it.name == pc.name } > 1
                            var menu by remember { mutableStateOf(false) }
                            ListRow(
                                pc.name,
                                // Only what needs attention: a pairing running out, or which of two
                                // PCs with the same name (the id prefix `dishus status` shows).
                                subtitle = when {
                                    expiresSoon(exp) -> "Pairing ${expiryText(exp)}"
                                    sameName -> pc.id.take(12)
                                    else -> null
                                },
                                subtitleColor = if (expiresSoon(exp)) P.accent else null,
                                strong = true,
                                onClick = { onConnect(pc.id) },
                                leading = { PcIcon() },
                            ) {
                                Box {
                                    IconButton(onClick = { menu = true }) { Icon(Icons.Filled.MoreVert, "More for ${pc.name}", tint = P.secondary) }
                                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                                        DropdownMenuItem(
                                            text = { Text("Forget this PC…", color = P.accent) },
                                            onClick = { menu = false; forget = pc },
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        pendingForget?.let { pc ->
            item {
                Section {
                    ListRow("Forgot ${pc.name}", trailing = { QuietButton("Undo") { pendingForget = null } })
                }
            }
        }
        item {
            Section(header = "Add a PC", footer = pairError, footerColor = P.accent, plain = true) {
                ListRow(if (pairing) "Pairing…" else "Scan the code", enabled = !pairing, onClick = { scan() }, leading = { RowIcon(ScanFrame) })
                ListRow("Paste a link", enabled = !pairing, onClick = { pasteOpen = true }, leading = { RowIcon(LinkIcon) })
            }
        }
    }

    if (pasteOpen) {
        var link by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { pasteOpen = false },
            title = { Text("Pairing link") },
            text = { Field(link, "dishus://pair?…") { link = it } },
            confirmButton = { TextButton(onClick = { pasteOpen = false; pair(link) }, enabled = link.isNotBlank()) { Text("Pair") } },
            dismissButton = { TextButton(onClick = { pasteOpen = false }) { Text("Cancel", color = P.secondary) } },
        )
    }
    forget?.let { pc ->
        AlertDialog(
            onDismissRequest = { forget = null },
            title = { Text("Forget ${pc.name}?") },
            text = { Text("To also revoke this phone on the PC, run dishus revoke there.", color = P.secondary) },
            confirmButton = {
                TextButton(onClick = {
                    commitForget() // an earlier pending one, if any
                    pendingForget = pc
                    forget = null
                }) { Text("Forget", color = P.accent) }
            },
            dismissButton = { TextButton(onClick = { forget = null }) { Text("Cancel", color = P.secondary) } },
        )
    }
    if (settingsOpen) AppSettingsDialog(app) { settingsOpen = false }
    val shownUpdate = update
    if (updateOpen && shownUpdate != null) UpdateScreen(app, shownUpdate) { updateOpen = false }
}

/** A borderless text field on the control track. */
@Composable
fun Field(value: String, placeholder: String, minLines: Int = 1, onChange: (String) -> Unit) {
    TextField(
        value, onChange, placeholder = { Text(placeholder, color = P.secondary) }, minLines = minLines,
        singleLine = minLines == 1, modifier = Modifier.fillMaxWidth(), shape = MaterialTheme.shapes.small,
        textStyle = MaterialTheme.typography.bodyMedium,
        colors = TextFieldDefaults.colors(
            focusedContainerColor = P.fill, unfocusedContainerColor = P.fill,
            focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
        ),
    )
}

/** Title with its value on the right and a slider under it. */
@Composable
private fun SliderRow(title: String, value: String, v: Float, range: ClosedFloatingPointRange<Float>, onChange: (Float) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 12.dp)) {
        Row {
            Text(title, style = MaterialTheme.typography.bodyLarge, color = P.label, modifier = Modifier.weight(1f))
            Text(value, style = MaterialTheme.typography.bodyMedium, color = P.secondary)
        }
        DishusSlider(v, range = range, onChange = onChange)
    }
}

/** App settings as a full page. Changes apply with Done or Back. */
@Composable
fun AppSettingsDialog(app: DishusApp, onClose: () -> Unit) {
    var relays by remember { mutableStateOf(app.prefs.relays.joinToString("\n")) }
    var noRelay by remember { mutableStateOf(app.prefs.disableRelays) }
    var lockMin by remember { mutableIntStateOf(app.prefs.autoLockMinutes) }
    var autoConnect by remember { mutableStateOf(app.prefs.autoConnect) }
    var haptics by remember { mutableStateOf(app.prefs.haptics) }
    var shots by remember { mutableStateOf(app.prefs.allowScreenshots) }
    var speed by remember { mutableFloatStateOf(app.prefs.pointerSpeed) }
    var updateCheck by remember { mutableStateOf(app.prefs.updateCheck) }
    var beta by remember { mutableStateOf(app.prefs.betaUpdates) }
    val updateState by app.updates.state.collectAsState()
    val offer by app.updates.offer.collectAsState()
    var error by remember { mutableStateOf<String?>(null) }
    val phoneId = remember { runCatching { app.core.phoneId() }.getOrDefault("?") }

    // Applied right away (Check now uses them) and again with Done.
    fun saveUpdates() {
        val betaChanged = beta != app.prefs.betaUpdates
        app.prefs.updateCheck = updateCheck
        app.prefs.betaUpdates = beta
        if (!updateCheck) app.updates.forget() else if (betaChanged) app.updates.reevaluate()
    }

    fun done() {
        val list = relays.split('\n').map { it.trim() }.filter { it.isNotEmpty() }
        try {
            app.core.setRelays(RelaySettings(list, noRelay))
            app.prefs.relays = list
            app.prefs.disableRelays = noRelay
            app.prefs.autoLockMinutes = lockMin
            app.prefs.autoConnect = autoConnect
            app.prefs.haptics = haptics
            app.prefs.allowScreenshots = shots
            app.screenshotsAllowed.value = shots
            app.prefs.pointerSpeed = speed
            saveUpdates()
            onClose()
        } catch (e: Exception) {
            error = e.message ?: "Could not save"
        }
    }

    Dialog(onDismissRequest = { done() }, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        BackHandler { done() }
        Column(
            Modifier.fillMaxSize().background(P.bg).safeDrawingPadding().padding(horizontal = 20.dp)
                .verticalScroll(rememberScrollState()),
        ) {
            ScreenTop("Settings", brand = false) { QuietButton("Done") { done() } }
            Section("Security") {
                SliderRow("Auto-lock", if (lockMin == 0) "On leaving" else "$lockMin min", lockMin.toFloat(), 0f..30f) { lockMin = Math.round(it) }
                RowDivider()
                SwitchRow("Open the last PC on unlock", autoConnect) { autoConnect = it }
                RowDivider()
                SwitchRow("Allow screenshots", shots) { shots = it }
            }
            Section("Input") {
                SliderRow("Pointer speed", "${"%.1f".format(speed)}×", speed, 0.3f..5f) { speed = it }
                RowDivider()
                SwitchRow("Key haptics", haptics) { haptics = it }
            }
            Section(
                "Network", footer = error ?: "Relays, one per line. Empty uses the public ones.",
                footerColor = if (error != null) P.accent else null,
            ) {
                SwitchRow("Direct connections only", noRelay) { noRelay = it }
                RowDivider()
                Box(Modifier.padding(12.dp)) { Field(relays, "https://relay.example", minLines = 2) { relays = it } }
            }
            Section(
                "Updates",
                footer = "Asks GitHub's release list at most once a day. Sends nothing but the app version; GitHub sees your IP address.",
            ) {
                SwitchRow("Check for updates", updateCheck) { updateCheck = it; saveUpdates() }
                RowDivider()
                SwitchRow("Beta updates", beta) { beta = it; saveUpdates() }
                RowDivider()
                val last = app.prefs.lastUpdateCheck
                ListRow(
                    if (updateState == org.dishus.app.data.Updates.State.Checking) "Checking…" else "Check now",
                    enabled = updateCheck && updateState != org.dishus.app.data.Updates.State.Checking,
                    subtitle = when (val st = updateState) {
                        is org.dishus.app.data.Updates.State.Failed -> st.message
                        else -> offer?.let { "DiShus ${it.version} is available (see the home screen)" }
                            ?: if (last > 0) "Up to date (${org.dishus.app.BuildConfig.VERSION_NAME}) · checked ${android.text.format.DateUtils.getRelativeTimeSpanString(last)}"
                            else "This is ${org.dishus.app.BuildConfig.VERSION_NAME}"
                    },
                    subtitleColor = if (updateState is org.dishus.app.data.Updates.State.Failed) P.accent else null,
                    onClick = { saveUpdates(); app.updates.clearError(); app.updates.checkNow() },
                )
            }
            Section("This phone", footer = "Shown by dishus list on the PC.") {
                Text(
                    phoneId, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall, color = P.secondary,
                    modifier = Modifier.padding(16.dp),
                )
            }
        }
    }
}
