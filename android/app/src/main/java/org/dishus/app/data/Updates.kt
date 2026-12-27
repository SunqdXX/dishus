package org.dishus.app.data

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.os.Build
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import org.dishus.app.BuildConfig
import org.dishus.app.DishusApp
import uniffi.dishus_core.UpdateOffer
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

/**
 * Update check and install (see crates/dishus-proto/src/update.rs).
 *
 * The only request without a tap is a GET of GitHub's release list, at most once a day, with
 * the User-Agent `DiShus/<version>`. The APK and its SHA256SUMS are downloaded only when the
 * user taps Download. Before Android's installer sees the APK it must: match SHA256SUMS, be
 * org.dishus.app, be newer than this app, and be signed with this app's key. The user then
 * taps Install in Android's own dialog. Android keeps the app's data (pairings) because the key
 * is the same.
 */
class Updates(private val app: DishusApp) {
    sealed interface State {
        data object Idle : State
        data object Checking : State
        data class Downloading(val done: Long, val total: Long) : State
        data object Verifying : State
        /** "Install unknown apps" is off for DiShus; Settings has to be opened first. */
        data object NeedsPermission : State
        data object Installing : State
        data class Failed(val message: String) : State
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val dir = File(app.cacheDir, "updates")
    private val listFile = File(dir, "releases.json")

    private val _offer = MutableStateFlow<UpdateOffer?>(null)
    /** A newer release, or null when up to date (or never checked). */
    val offer: StateFlow<UpdateOffer?> = _offer
    private val _state = MutableStateFlow<State>(State.Idle)
    val state: StateFlow<State> = _state

    /** On app start: old downloads go, the last list is re-read, and GitHub asked if a day has passed. */
    fun onAppStart() {
        scope.launch {
            dir.listFiles { f -> f.name.endsWith(".apk") }?.forEach { it.delete() }
            if (listFile.isFile) evaluate(listFile.readText())
            if (app.prefs.updateCheck && due(app.prefs.lastUpdateCheck, System.currentTimeMillis())) check()
        }
    }

    /** "Check now" in Settings, or after turning beta updates on/off. */
    fun checkNow() {
        scope.launch { check() }
    }

    /** Re-reads the last list with the current beta setting (no request). */
    fun reevaluate() {
        scope.launch { if (listFile.isFile) evaluate(listFile.readText()) else _offer.value = null }
    }

    /** Settings turned checking off: forget what was found. */
    fun forget() {
        _offer.value = null
        listFile.delete()
    }

    private fun check() {
        val s = _state.value
        if (s != State.Idle && s !is State.Failed) return
        if (!_state.compareAndSet(s, State.Checking)) return
        // Recorded before asking: a failed request still counts, so still at most once a day.
        app.prefs.lastUpdateCheck = System.currentTimeMillis()
        try {
            val json = String(get(apiUrl(), MAX_API_BYTES), Charsets.UTF_8)
            evaluate(json)
            dir.mkdirs()
            listFile.writeText(json)
            _state.value = State.Idle
        } catch (e: Exception) {
            _state.value = State.Failed("Could not check for updates: ${e.message ?: e.javaClass.simpleName}")
        }
    }

    private fun evaluate(json: String) {
        _offer.value = runCatching {
            uniffi.dishus_core.pickUpdate(json, BuildConfig.VERSION_NAME, app.prefs.betaUpdates)
        }.getOrNull()
    }

    fun clearError() {
        if (_state.value is State.Failed || _state.value == State.NeedsPermission) _state.value = State.Idle
    }

    /** Download, verify, then hand over to Android's installer. */
    fun downloadAndInstall(o: UpdateOffer) {
        val s = _state.value
        if (s !is State.Idle && s !is State.Failed && s != State.NeedsPermission) return
        if (!app.packageManager.canRequestPackageInstalls()) {
            _state.value = State.NeedsPermission
            return
        }
        // Set before the work starts, so a second tap can't start a second download.
        if (!_state.compareAndSet(s, State.Downloading(0, o.apkSize.toLong()))) return
        scope.launch {
            try {
                val apk = download(o)
                _state.value = State.Verifying
                checkApk(apk)
                _state.value = State.Installing
                install(apk)
            } catch (e: Exception) {
                _state.value = State.Failed(e.message ?: e.javaClass.simpleName)
            }
        }
    }

    private fun download(o: UpdateOffer): File {
        val sums = String(get(o.sumsUrl, MAX_SUMS_BYTES), Charsets.UTF_8)
        val want = uniffi.dishus_core.expectedSha256(sums, o.apkName)
            ?: throw IOException("The release's SHA256SUMS doesn't list ${o.apkName}. Nothing was installed.")
        val total = o.apkSize.toLong()
        dir.mkdirs()
        val f = File(dir, "update.apk")
        f.delete()
        val sha = MessageDigest.getInstance("SHA-256")
        val c = open(o.apkUrl)
        try {
            if (c.responseCode != 200) throw IOException("Download failed: HTTP ${c.responseCode}")
            c.inputStream.use { inp ->
                f.outputStream().use { out ->
                    val buf = ByteArray(64 shl 10)
                    var done = 0L
                    var lastShown = 0L
                    while (true) {
                        val n = inp.read(buf)
                        if (n < 0) break
                        done += n
                        if (done > total) throw IOException("The download is larger than the release says. Nothing was installed.")
                        sha.update(buf, 0, n)
                        out.write(buf, 0, n)
                        if (done - lastShown >= 256 shl 10) { lastShown = done; _state.value = State.Downloading(done, total) }
                    }
                    if (done != total) throw IOException("The download stopped early. Try again.")
                }
            }
        } catch (e: Exception) {
            f.delete()
            throw e
        } finally {
            c.disconnect()
        }
        val got = sha.digest().joinToString("") { "%02x".format(it) }
        if (got != want) {
            f.delete()
            throw IOException("The download doesn't match the release's SHA256SUMS. Nothing was installed.")
        }
        return f
    }

    /** The APK must be this app, newer, and signed with this app's key. */
    private fun checkApk(f: File) {
        val pm = app.packageManager
        // Android 9, 10 and 13 read a file's certificates only when the old flag is set too.
        @Suppress("DEPRECATION")
        val flags = PackageManager.GET_SIGNING_CERTIFICATES or PackageManager.GET_SIGNATURES
        val new = pm.getPackageArchiveInfo(f.path, flags)
            ?: fail(f, "The download is not an Android app. Nothing was installed.")
        val mine = pm.getPackageInfo(app.packageName, flags)
        if (new.packageName != app.packageName) fail(f, "The download is a different app (${new.packageName}). Nothing was installed.")
        if (new.longVersionCode <= mine.longVersionCode) fail(f, "The download is not newer than this app. Nothing was installed.")
        if (signers(new) != signers(mine) || signers(mine).isEmpty()) {
            fail(f, "The download is signed with a different key than this app. Nothing was installed.")
        }
    }

    private fun signers(p: PackageInfo): Set<String> {
        val info = p.signingInfo ?: return emptySet()
        if (info.hasMultipleSigners()) return emptySet()
        return info.signingCertificateHistory.orEmpty().takeLast(1).map { sig ->
            MessageDigest.getInstance("SHA-256").digest(sig.toByteArray()).joinToString("") { "%02x".format(it) }
        }.toSet()
    }

    private fun fail(f: File, msg: String): Nothing {
        f.delete()
        throw IOException(msg)
    }

    private fun install(f: File) {
        val pi = app.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(app.packageName)
        val id = pi.createSession(params)
        pi.openSession(id).use { session ->
            session.openWrite("base.apk", 0, f.length()).use { out ->
                f.inputStream().use { it.copyTo(out) }
                session.fsync(out)
            }
            val intent = Intent(app, InstallResult::class.java).setPackage(app.packageName)
            val pending = PendingIntent.getBroadcast(
                app, id, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
            )
            session.commit(pending.intentSender)
        }
    }

    /** Android's own install dialog, kept to open it again: it is lost if it couldn't come up. */
    private var installer: Intent? = null

    internal fun confirmInstall(dialog: Intent) {
        installer = dialog.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        reopenInstaller()
    }

    fun reopenInstaller() {
        installer?.let { runCatching { app.startActivity(it) } }
    }

    internal fun installResult(status: Int, message: String?) {
        when (status) {
            PackageInstaller.STATUS_SUCCESS -> _state.value = State.Idle // usually not seen: the app restarts
            PackageInstaller.STATUS_FAILURE_ABORTED -> _state.value = State.Idle // the user tapped Cancel
            else -> _state.value = State.Failed("Android did not install the update" + (message?.let { ": $it" } ?: "."))
        }
    }

    private fun open(url: String): HttpURLConnection {
        // Release builds only talk https (cleartext is also off in the manifest); a test build
        // may point at a local fake server.
        if (BuildConfig.UPDATE_URL.isEmpty() && !url.startsWith("https://")) throw IOException("Refusing a non-https address")
        val c = URL(url).openConnection() as HttpURLConnection
        c.connectTimeout = 20_000
        c.readTimeout = 30_000
        c.useCaches = false
        c.instanceFollowRedirects = true
        c.setRequestProperty("User-Agent", "DiShus/${BuildConfig.VERSION_NAME}")
        return c
    }

    private fun get(url: String, max: Int): ByteArray {
        val c = open(url)
        if (url == apiUrl()) c.setRequestProperty("Accept", "application/vnd.github+json")
        try {
            val code = c.responseCode
            if (code != 200) throw IOException("GitHub answered HTTP $code")
            c.inputStream.use { inp ->
                val out = java.io.ByteArrayOutputStream()
                val buf = ByteArray(16 shl 10)
                while (true) {
                    val n = inp.read(buf)
                    if (n < 0) break
                    out.write(buf, 0, n)
                    if (out.size() > max) throw IOException("The answer is too large")
                }
                return out.toByteArray()
            }
        } finally {
            c.disconnect()
        }
    }

    companion object {
        const val DAY_MS = 24L * 3600 * 1000
        private const val MAX_API_BYTES = 2 shl 20
        private const val MAX_SUMS_BYTES = 64 shl 10

        fun apiUrl(): String = BuildConfig.UPDATE_URL.ifEmpty { uniffi.dishus_core.updateApiUrl() }

        /** A day since the last request, or the clock went back. */
        fun due(last: Long, now: Long) = now < last || now - last >= DAY_MS
    }
}

/** Android's answer to the install session: ask the user, or report the result. */
class InstallResult : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as DishusApp
        val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            val confirm = if (Build.VERSION.SDK_INT >= 33) {
                intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
            } else {
                @Suppress("DEPRECATION") intent.getParcelableExtra(Intent.EXTRA_INTENT)
            }
            if (confirm != null) {
                app.updates.confirmInstall(confirm)
                return
            }
        }
        app.updates.installResult(status, intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE))
    }
}
