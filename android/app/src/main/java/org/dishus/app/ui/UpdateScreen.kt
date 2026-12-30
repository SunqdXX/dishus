package org.dishus.app.ui

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import org.dishus.app.BuildConfig
import org.dishus.app.DishusApp
import org.dishus.app.data.Updates
import uniffi.dishus_core.UpdateOffer

/** "Update available" on the home screen; opens [UpdateScreen]. */
@Composable
fun UpdateRow(o: UpdateOffer, onOpen: () -> Unit) {
    Section {
        ListRow(
            "Update available: DiShus ${o.version}",
            subtitle = if (o.prerelease) "Beta · see what's new" else "See what's new",
            subtitleColor = P.accent,
            chevron = true,
            onClick = onOpen,
        )
    }
}

/** Release notes, Download and install, progress and errors. */
@Composable
fun UpdateScreen(app: DishusApp, o: UpdateOffer, onClose: () -> Unit) {
    val state by app.updates.state.collectAsState()
    val ctx = LocalContext.current
    fun close() { app.updates.clearError(); onClose() }
    Dialog(onDismissRequest = { close() }, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        BackHandler { close() }
        Column(
            Modifier.fillMaxSize().background(P.bg).safeDrawingPadding().padding(horizontal = 20.dp)
                .verticalScroll(rememberScrollState()),
        ) {
            ScreenTop("DiShus ${o.version}", brand = false) { QuietButton("Close") { close() } }
            Text(
                "You have ${BuildConfig.VERSION_NAME}." + if (o.prerelease) " This is a beta (pre-release)." else "",
                style = MaterialTheme.typography.bodyMedium, color = P.secondary,
                modifier = Modifier.padding(start = 4.dp, bottom = 16.dp),
            )
            Section("What's new", plain = true) {
                Text(
                    o.notes.ifBlank { "No notes for this release." },
                    style = MaterialTheme.typography.bodyMedium, color = P.secondary, modifier = Modifier.padding(horizontal = 4.dp),
                )
            }
            when (val s = state) {
                is Updates.State.Downloading -> {
                    val f = if (s.total > 0) s.done.toFloat() / s.total else 0f
                    Text("Downloading ${s.done shr 20} of ${s.total shr 20} MB", color = P.secondary, style = MaterialTheme.typography.bodyMedium)
                    Spacer(Modifier.height(8.dp))
                    LinearProgressIndicator(progress = { f }, modifier = Modifier.fillMaxWidth(), color = P.label, trackColor = P.thumb, drawStopIndicator = {})
                }
                Updates.State.Verifying -> Text("Checking the download…", color = P.secondary)
                Updates.State.Installing -> {
                    Text("Tap Install in Android's installer.", color = P.secondary)
                    QuietButton("Open the installer again") { app.updates.reopenInstaller() }
                }
                Updates.State.NeedsPermission -> {
                    Text(
                        "Android needs your OK first: allow \"Install unknown apps\" for DiShus, then come back and tap Download again.",
                        color = P.secondary, style = MaterialTheme.typography.bodyMedium,
                    )
                    Spacer(Modifier.height(12.dp))
                    PrimaryButton("Open Settings") {
                        ctx.startActivity(
                            Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${ctx.packageName}")),
                        )
                        app.updates.clearError()
                    }
                }
                else -> {
                    if (s is Updates.State.Failed) {
                        Text(s.message, color = P.accent, style = MaterialTheme.typography.bodyMedium)
                        Spacer(Modifier.height(12.dp))
                    }
                    PrimaryButton("Download and install (${(o.apkSize.toLong() + (1 shl 19)) shr 20} MB)") {
                        app.updates.downloadAndInstall(o)
                    }
                }
            }
            Spacer(Modifier.height(16.dp))
            Text(
                "The download is checked against the release's SHA256SUMS and must be signed with the same key as this app, " +
                    "so your pairings stay. Android asks before installing.",
                style = MaterialTheme.typography.bodySmall, color = P.secondary,
            )
            QuietButton("Open the release page", color = P.secondary) {
                runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(o.pageUrl))) }
            }
            Spacer(Modifier.height(24.dp))
        }
    }
}
