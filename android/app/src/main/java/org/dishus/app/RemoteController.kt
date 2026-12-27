package org.dishus.app

import android.os.Build
import android.util.Log
import android.view.Surface
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.cancel
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.dishus.app.audio.AudioPlayer
import org.dishus.app.input.Evdev
import org.dishus.app.video.H264Decoder
import org.dishus.app.video.Recorder
import org.dishus.app.data.PhoneDownloads
import uniffi.dishus_core.ControlEvent
import uniffi.dishus_core.DeclineReason
import uniffi.dishus_core.IncomingFile
import uniffi.dishus_core.DishusException
import uniffi.dishus_core.FileSend
import uniffi.dishus_core.FilesInfo
import uniffi.dishus_core.Monitor
import uniffi.dishus_core.RemoteSession
import uniffi.dishus_core.StreamSettings
import java.util.concurrent.Executors
import kotlinx.coroutines.asCoroutineDispatcher

enum class ModState { OFF, STICKY, LOCKED }

/** Captures being copied to the gallery: not offered again meanwhile, also not by a new session. */
private val saving = java.util.concurrent.ConcurrentHashMap.newKeySet<java.io.File>()

/** Recording stops below this much free space (and doesn't start below twice that). */
private const val MIN_FREE_RECORDING = 300L shl 20
private const val EXPIRED_MSG = "The pairing with this PC has expired. Run `dishus renew` on the PC, or pair again."
private const val LOCKDOWN_MSG = "The PC is locked down (dishus kill). Waiting for `dishus unlock` on the PC…"

data class RemoteUi(
    val status: String = "Connecting…",
    val connected: Boolean = false,
    val path: String = "",
    val rttMs: Long = 0,
    val encoder: String = "",
    val width: Int = 0,
    val height: Int = 0,
    val fps: Int = 0,
    val bitrateKbps: Int = 0,
    val monitors: List<Monitor> = emptyList(),
    /** Index of the monitor being watched (the PC falls back to 0 if it's gone). */
    val monitor: Int = 0,
    val expiresAt: Long = 0,
    val notice: String? = null,
    /** Set when retrying makes no sense (revoked, killed, expired). */
    val fatal: Boolean = false,
    val mods: Map<Int, ModState> = emptyMap(),
    /** The PC can send audio (its DiShus speaks session/2). */
    val audioSupported: Boolean = false,
    val audioOn: Boolean = false,
    /** The PC's DiShus can take files (session/3); [filesInfo] says whether it does now. */
    val filesSupported: Boolean = false,
    val filesInfo: FilesInfo? = null,
    val transfer: Transfer? = null,
    /** A file the PC offers, waiting for Accept or Decline. */
    val offer: Offer? = null,
    /** With [notice]: a received file the user can open. */
    val openUri: android.net.Uri? = null,
    val openMime: String? = null,
    /** With [notice]: screenshots or recordings in the app's folder, for "Save to gallery". */
    val galleryFiles: List<java.io.File> = emptyList(),
    /** Recording since (elapsedRealtime ms); null when not recording. */
    val recordingSince: Long? = null,
)

/** A file going to the PC, or coming from it ([fromPc]). [index] counts from 1 of [count]. */
data class Transfer(
    val name: String, val sent: Long, val size: Long, val index: Int, val count: Int, val mbPerSec: Double,
    val fromPc: Boolean = false,
)

data class Offer(val name: String, val size: Long)

/**
 * Owns one remote session: connect with backoff, pump video into the decoder, surface control
 * events as [ui], and translate keyboard/touch actions into protocol messages.
 */
class RemoteController(private val app: DishusApp, private val pcId: String) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val decodeDispatcher = Executors.newSingleThreadExecutor { r -> Thread(r, "dishus-decode") }.asCoroutineDispatcher()
    private val audioDispatcher = Executors.newSingleThreadExecutor { r -> Thread(r, "dishus-audio") }.asCoroutineDispatcher()
    /** Video arrival minus capture time over the last second (µs, raw clocks), for the A/V log. */
    @Volatile private var videoDelayUs: Long? = null
    private val _ui = MutableStateFlow(RemoteUi())
    val ui: StateFlow<RemoteUi> = _ui

    @Volatile private var session: RemoteSession? = null
    private var decoder: H264Decoder? = null
    private var surface: Surface? = null
    private var runJob: Job? = null
    private val mods = java.util.concurrent.ConcurrentHashMap<Int, ModState>()

    fun start() {
        val old = runJob
        if (old?.isActive == true) return
        // A cancelled previous loop may still be closing its session; let it finish first.
        runJob = scope.launch { old?.join(); runLoop() }
    }

    fun stop() {
        // runLoop owns the session: cancelling it releases keys, closes and destroys the session
        // only after the video/stats children have stopped using it.
        sendJob?.cancel()
        stopRecording()
        runJob?.cancel()
        mods.clear()
        publishMods()
        _ui.update { it.copy(connected = false, status = "Disconnected") }
    }

    fun shutdown() {
        val job = runJob
        stop()
        scope.launch {
            job?.join()
            withContext(decodeDispatcher) { decoder?.release(); decoder = null }
            decodeDispatcher.close()
            audioDispatcher.close()
            scope.cancel()
        }
    }

    fun attachSurface(s: Surface?) {
        scope.launch(decodeDispatcher) {
            decoder?.release()
            surface = s
            decoder = s?.let { H264Decoder(it) }
            runCatching { session?.requestKeyframe() }
        }
    }

    private suspend fun runLoop() {
        var backoff = 1000L
        val deviceName = (Build.MODEL ?: "Android").take(64)
        while (currentCoroutineContext().isActive) {
            _ui.update { it.copy(status = "Connecting…", connected = false) }
            val s = try {
                app.core.connect(pcId, deviceName, app.prefs.toSend(stream()))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                val refusal = (e as? DishusException.Rejected)?.message
                val pc = runCatching { app.core.pairedPcs().firstOrNull { it.id == pcId } }.getOrNull()
                if (refusal == "Expired" || (pc != null && pc.expiresAt.toLong() <= System.currentTimeMillis() / 1000)) {
                    // Retrying can never succeed.
                    _ui.update { it.copy(fatal = true, status = EXPIRED_MSG) }
                    return
                }
                if (refusal == "Lockdown") {
                    // Keep trying slowly: `dishus unlock` at the PC is a deliberate act.
                    _ui.update { it.copy(status = LOCKDOWN_MSG) }
                    backoff = backoff.coerceAtLeast(5_000)
                } else {
                    _ui.update { it.copy(status = "Can't reach PC: ${e.message?.take(120)}") }
                }
                delay(backoff)
                backoff = (backoff * 2).coerceAtMost(15_000)
                continue
            }
            backoff = 1000L
            var reason = "Cancelled"
            try {
                session = s
                val audioOk = s.audioSupported()
                _ui.update { it.copy(
                    audioSupported = audioOk, audioOn = audioOk && app.prefs.audioOn,
                    filesSupported = false, filesInfo = null,
                ) }
                if (audioOk && app.prefs.audioOn) runCatching { s.setAudio(true) }
                coroutineScope {
                    val video = launch(decodeDispatcher) { quietly("video") { videoLoop(s) } }
                    val audio = launch(audioDispatcher) { quietly("audio") { audioLoop(s) } }
                    val stats = launch { quietly("stats") { statsLoop(s) } }
                    val incoming = launch(Dispatchers.IO) { quietly("files in") { incomingLoop(s) } }
                    reason = try {
                        controlLoop(s)
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        "Error: ${e.message?.take(80)}"
                    }
                    video.cancel(); audio.cancel(); stats.cancel(); incoming.cancel()
                }
            } finally {
                session = null
                if (recorder != null) stopRecording("the connection to the PC ended")
                // Runs on cancellation too (stop/background): never leave keys held on the PC.
                withContext(NonCancellable) {
                    runCatching { s.releaseAll() }
                    runCatching { withTimeoutOrNull(1500) { s.disconnect() } }
                    s.destroy()
                }
                mods.clear(); publishMods()
            }
            val fatal = reason in setOf("Revoked", "Killed", "Expired")
            _ui.update { it.copy(
                connected = false,
                fatal = fatal,
                status = when (reason) {
                    "Revoked" -> "This phone's pairing was revoked or expired on the PC."
                    "Killed" -> "The PC cut all sessions (dishus kill). After `dishus unlock` on the PC, tap Connect again."
                    "Replaced" -> "Another session took over."
                    "Expired" -> EXPIRED_MSG
                    "Lockdown" -> LOCKDOWN_MSG
                    else -> "Disconnected ($reason). Reconnecting…"
                },
            ) }
            if (fatal || reason == "Replaced") return
            if (reason == "Lockdown") backoff = backoff.coerceAtLeast(5_000)
            // The PC went quiet (usually the network changed under us): retry at once; if it is
            // really gone, the failed connect falls back to the normal backoff.
            delay(if (reason == "PC not responding") 300L else backoff)
        }
    }

    /** Returns the close reason. */
    private suspend fun controlLoop(s: RemoteSession): String {
        while (true) {
            when (val ev = s.nextControl()) {
                null -> continue
                is ControlEvent.Welcome -> _ui.update { it.copy(
                    connected = true, status = "Connected to ${ev.pcName}",
                    monitors = ev.monitors, expiresAt = ev.expiresAt.toLong(), fatal = false,
                    monitor = stream().monitor.toInt().takeIf { it < ev.monitors.size } ?: 0,
                ) }
                is ControlEvent.StreamInfo -> {
                    _ui.update { it.copy(
                        encoder = ev.encoder, width = ev.width.toInt(), height = ev.height.toInt(),
                        fps = ev.fps.toInt(), bitrateKbps = ev.bitrateKbps.toInt(),
                    ) }
                    withContext(decodeDispatcher) { decoder?.reset(ev.width.toInt(), ev.height.toInt()) }
                }
                is ControlEvent.Renewed -> {
                    _ui.update { it.copy(expiresAt = ev.expiresAt.toLong(), notice = "Pairing renewed") }
                    runCatching { app.core.recordRenewal(pcId, ev.expiresAt); app.persistVault() }
                }
                is ControlEvent.Notice -> _ui.update { it.copy(notice = ev.message) }
                is ControlEvent.AudioStarted -> {
                    Log.i("DishusAudio", "PC audio started: ${ev.sampleRate} Hz, ${ev.channels} ch")
                    audioSpec = Recorder.AudioSpec(ev.sampleRate.toInt(), ev.channels.toInt())
                }
                is ControlEvent.Closed -> return ev.reason
            }
        }
    }

    /** FFI calls on a closed session throw; a dying child must not crash the app. */
    private inline fun quietly(name: String, block: () -> Unit) {
        try { block() } catch (e: CancellationException) { throw e } catch (e: Exception) {
            Log.e("Dishus", "$name loop died", e)
        }
    }

    private suspend fun videoLoop(s: RemoteSession) {
        var lastKfRequest = 0L
        // Once a second in logcat (tag DishusVideo): where frames stop when the picture freezes.
        var rx = 0; var fed = 0; var rejected = 0; var noDecoder = 0; var keys = 0; var kfReq = 0
        var bytes = 0L
        // Delay growth: arrival minus capture time (different clocks), relative to the session's
        // fastest frame. 0 = as fast as the best frame; rising = frames are queueing somewhere.
        var baseDelayUs = Long.MAX_VALUE; var delaySumUs = 0L; var delayMaxUs = 0L
        var lastLog = System.currentTimeMillis()
        while (true) {
            val f = s.nextVideo() ?: return
            recorder?.video(f.data, f.ptsUs.toLong(), f.keyframe)
            rx++; if (f.keyframe) keys++
            bytes += f.data.size
            val delayUs = android.os.SystemClock.elapsedRealtimeNanos() / 1000 - f.ptsUs.toLong()
            if (delayUs < baseDelayUs) baseDelayUs = delayUs
            val extra = delayUs - baseDelayUs
            delaySumUs += extra; if (extra > delayMaxUs) delayMaxUs = extra
            val now = System.currentTimeMillis()
            if (now - lastLog >= 1000) {
                val secs = (now - lastLog) / 1000.0
                val dec = decoder?.takeDecodeStats()
                Log.i("DishusVideo", "rx=$rx keys=$keys fed=$fed rejected=$rejected noDecoder=$noDecoder kfReq=$kfReq " +
                    "rendered=${decoder?.rendered?.getAndSet(0)} surface=${surface != null} " +
                    "kbps=${(bytes * 8 / 1000 / secs).toInt()} delay_avg=${delaySumUs / 1000 / rx}ms " +
                    "delay_max=${delayMaxUs / 1000}ms decode_avg=${dec?.first?.let { "%.1f".format(it) }}ms " +
                    "decode_max=${dec?.second?.let { "%.1f".format(it) }}ms rtt=${s.rttMs()}ms path=${s.path()}")
                videoDelayUs = baseDelayUs + delaySumUs / rx
                rx = 0; fed = 0; rejected = 0; noDecoder = 0; keys = 0; kfReq = 0; lastLog = now
                bytes = 0; delaySumUs = 0; delayMaxUs = 0
            }
            val d = decoder ?: run { noDecoder++; null } ?: continue
            val ok = try {
                d.feed(f.data, f.ptsUs.toLong(), f.keyframe)
            } catch (e: Exception) { // feed() catches everything; belt and braces
                Log.e("DishusVideo", "feed threw", e)
                runCatching { d.release() }
                false
            }
            if (ok) fed++ else rejected++
            if (!ok) {
                if (now - lastKfRequest > 300) {
                    lastKfRequest = now
                    kfReq++
                    runCatching { s.requestKeyframe() }
                }
            }
        }
    }

    /** Only touched on [audioDispatcher]. One per audio stream: the PC numbers packets from 1. */
    private var player: AudioPlayer? = null

    private fun releasePlayer() { player?.release(); player = null }

    /** Plays PC audio while it's on. */
    private suspend fun audioLoop(s: RemoteSession) {
        try {
            while (true) {
                val p = s.nextAudio() ?: return
                if (!_ui.value.audioOn) continue // turned off; stragglers still in flight
                recorder?.audio(p.data, p.ptsUs.toLong())
                val pl = player ?: AudioPlayer(app).also { it.setVolume(app.prefs.audioVolume); player = it }
                pl.play(p.seq.toLong(), p.ptsUs.toLong(), p.data, videoDelayUs)
            }
        } finally {
            withContext(NonCancellable) { releasePlayer() }
        }
    }

    /** One tap: PC audio on or off; remembered for next time. */
    fun setAudio(on: Boolean) {
        if (!_ui.value.audioSupported) return
        app.prefs.audioOn = on
        _ui.update { it.copy(audioOn = on) }
        send { it.setAudio(on) }
        // Off: free the player now (audio focus, the speaker path); a new stream gets a new one.
        if (!on) scope.launch(audioDispatcher) { releasePlayer() }
    }

    fun setVolume(v: Float) {
        app.prefs.audioVolume = v
        scope.launch(audioDispatcher) { player?.setVolume(v) }
    }

    private suspend fun statsLoop(s: RemoteSession) {
        while (true) {
            delay(1000)
            val files = s.files()
            recorder?.let { r ->
                when {
                    r.error != null -> stopRecording()
                    PhoneDownloads.freeBytes() < MIN_FREE_RECORDING -> stopRecording("the phone's storage is almost full")
                }
            }
            _ui.update { it.copy(
                rttMs = s.rttMs().toLong(), path = s.path(),
                filesSupported = files != null, filesInfo = files,
            ) }
        }
    }

    // ---------- files (phone → PC) ----------

    private var sendJob: Job? = null

    /**
     * Send [uris] one after another into the PC's Downloads/DiShus. Stops at the first error;
     * cancelling (or the session ending) stops the current file and the PC deletes its part.
     */
    fun sendFiles(uris: List<android.net.Uri>) {
        if (uris.isEmpty() || sendJob?.isActive == true) return
        sendJob = scope.launch(Dispatchers.IO) {
            val done = mutableListOf<String>()
            var problem: String? = null
            try {
                for ((i, uri) in uris.withIndex()) {
                    // The picker is another app: while it was open Android may have paused this
                    // one long enough for the session to drop; it reconnects within a second or two.
                    val s = connectedSession(20_000) ?: run { problem = "Not connected to the PC"; null } ?: break
                    val (name, size) = describe(uri)
                    if (size == null) { problem = "$name: its size is unknown, so it can't be sent"; break }
                    sendOne(s, uri, name, size, i + 1, uris.size)?.let { done += it }
                }
            } catch (e: CancellationException) {
                // cancelled with the button: the bar going away says enough
            } catch (e: Exception) {
                problem = (e as? DishusException)?.message ?: e.message ?: "failed"
            } finally {
                _ui.update { it.copy(
                    transfer = null,
                    notice = buildString {
                        if (done.isNotEmpty()) append("Sent to Downloads/DiShus on the PC:\n" + done.joinToString("\n"))
                        if (problem != null) { if (isNotEmpty()) append("\n\n"); append(problem) }
                    }.ifEmpty { null },
                ) }
            }
        }
    }

    fun cancelSend() { sendJob?.cancel() }

    private fun describe(uri: android.net.Uri): Pair<String, Long?> {
        app.contentResolver.query(uri, null, null, null, null)?.use { c ->
            if (c.moveToFirst()) {
                val n = c.getColumnIndex(android.provider.OpenableColumns.DISPLAY_NAME)
                val z = c.getColumnIndex(android.provider.OpenableColumns.SIZE)
                val name = if (n >= 0) c.getString(n) else null
                val size = if (z >= 0 && !c.isNull(z)) c.getLong(z) else null
                return (name?.takeIf { it.isNotBlank() } ?: "file") to size
            }
        }
        return "file" to null
    }

    /** Returns the name the PC saved it as. */
    private suspend fun sendOne(s: RemoteSession, uri: android.net.Uri, name: String, size: Long, index: Int, count: Int): String? {
        val shown = name.take(200)
        _ui.update { it.copy(transfer = Transfer(shown, 0, size, index, count, 0.0)) }
        val f: FileSend = s.sendFile(shown, size.toULong())
        try {
            val t0 = System.nanoTime()
            var last = 0L
            app.contentResolver.openInputStream(uri).use { input ->
                input ?: throw IllegalStateException("$name can't be opened")
                val buf = ByteArray(64 * 1024)
                var total = 0L
                while (true) {
                    currentCoroutineContext().ensureActive()
                    val n = input.read(buf)
                    if (n < 0) break
                    if (total + n > size) throw IllegalStateException("$name grew while sending")
                    f.write(if (n == buf.size) buf else buf.copyOf(n))
                    total += n
                    val now = System.nanoTime()
                    if (now - last > 200_000_000L) {
                        last = now
                        val mbs = total / 1e6 / ((now - t0) / 1e9).coerceAtLeast(0.001)
                        _ui.update { it.copy(transfer = Transfer(shown, total, size, index, count, mbs)) }
                    }
                }
                if (total != size) throw IllegalStateException("$name was shorter than its size")
            }
            _ui.update { it.copy(transfer = it.transfer?.copy(sent = size)) }
            return f.finish()
        } catch (e: Throwable) {
            f.cancel()
            throw e
        } finally {
            f.destroy()
        }
    }

    // ---------- files (PC → phone, beta) ----------

    private suspend fun connectedSession(waitMs: Long): RemoteSession? =
        withTimeoutOrNull(waitMs) {
            while (true) {
                val s = session
                if (s != null && _ui.value.connected) return@withTimeoutOrNull s
                delay(100)
            }
            @Suppress("UNREACHABLE_CODE") null
        }

    private var offerReply: kotlinx.coroutines.CompletableDeferred<Boolean>? = null
    private var receiving: IncomingFile? = null

    fun answerOffer(accept: Boolean) { offerReply?.complete(accept) }

    @Volatile private var cancelledHere = false

    fun cancelReceive() { cancelledHere = true; receiving?.cancel() }

    private suspend fun incomingLoop(s: RemoteSession) {
        while (true) {
            val f = s.nextIncomingFile() ?: return
            try { receive(f) } finally { f.destroy() }
        }
    }

    /** One file from the PC: ask, then save into Downloads/DiShus; nothing is kept unless complete. */
    private suspend fun receive(f: IncomingFile) {
        val name = PhoneDownloads.cleanName(f.name())
        // checked in the core with whole 64-bit sizes: as a Long, a huge size turns negative
        val no = uniffi.dishus_core.checkIncomingFile(f.size(), PhoneDownloads.freeBytes().coerceAtLeast(0).toULong())
        if (no != null) {
            runCatching { f.decline(no) }
            val shown = if (f.size() > Long.MAX_VALUE.toULong()) "more than 9 EB" else mb(f.size().toLong())
            showNotice(
                if (no is DeclineReason.TooBig) "The PC tried to send $name ($shown). Files from the PC can be up to ${no.maxBytes shr 20} MB."
                else "The PC tried to send $name ($shown), but there isn't enough free space on this phone."
            )
            return
        }
        val size = f.size().toLong() // at most 4 GB here
        val reply = kotlinx.coroutines.CompletableDeferred<Boolean>()
        offerReply = reply
        _ui.update { it.copy(offer = Offer(name, size)) }
        val ok = try {
            withTimeoutOrNull(60_000) { reply.await() } ?: false
        } finally {
            offerReply = null
            _ui.update { it.copy(offer = null) }
        }
        if (!ok) { runCatching { f.decline(DeclineReason.Declined) }; return }

        var made: PhoneDownloads.Target? = null
        val t = try {
            PhoneDownloads.create(app, name).also { made = it; f.accept() }
        } catch (e: Exception) {
            // Said here: thrown further, it would end the loop and no later file would arrive.
            made?.let { runCatching { it.out.close() }; PhoneDownloads.discard(app, it) }
            f.cancel()
            if (e is CancellationException) throw e
            showNotice("$name from the PC wasn't saved: ${e.message ?: "failed"}.")
            return
        }
        cancelledHere = false
        receiving = f
        var complete = false
        try {
            val t0 = System.nanoTime()
            var last = 0L
            var got = 0L
            _ui.update { it.copy(transfer = Transfer(name, 0, size, 1, 1, 0.0, fromPc = true)) }
            t.out.use { out ->
                while (true) {
                    val c = f.read() ?: break
                    out.write(c)
                    got += c.size
                    val now = System.nanoTime()
                    if (now - last > 200_000_000L) {
                        last = now
                        val mbs = got / 1e6 / ((now - t0) / 1e9).coerceAtLeast(0.001)
                        _ui.update { it.copy(transfer = Transfer(name, got, size, 1, 1, mbs, fromPc = true)) }
                    }
                }
            }
            complete = true
            val saved = PhoneDownloads.publish(app, t)
            runCatching { f.saved(saved) }
            _ui.update { it.copy(
                transfer = null, notice = "Saved in Downloads/DiShus as $saved", openUri = t.uri, openMime = t.mime,
            ) }
        } catch (e: Exception) {
            PhoneDownloads.discard(app, t)
            if (complete) runCatching { f.failed() } else f.cancel()
            val why = when {
                e is java.io.IOException && PhoneDownloads.freeBytes() < (64L shl 20) -> "the phone's storage is full"
                e is DishusException -> e.message ?: "failed"
                else -> e.message ?: "failed"
            }
            // cancelled with the button here: the bar going away says enough
            val notice = if (cancelledHere && !complete) null else "$name from the PC wasn't saved: $why."
            _ui.update { it.copy(transfer = null, notice = notice ?: it.notice) }
            if (e is CancellationException) throw e
        } finally {
            receiving = null
        }
    }

    private fun mb(bytes: Long) = if (bytes >= 1_000_000) "%.1f MB".format(bytes / 1e6) else "${(bytes + 999) / 1000} KB"

    fun clearNotice() { _ui.update { it.copy(notice = null, openUri = null, openMime = null, galleryFiles = emptyList()) } }

    // ---------- capture: screenshot and recording, for demo videos ----------

    @Volatile private var recorder: Recorder? = null
    /** A stopped recording is still being written out. */
    @Volatile private var finishing = false
    private var audioSpec = Recorder.AudioSpec(48_000, 2)
    /** The picture's view, set by ScreenView: screenshots read the decoded frame from it. */
    var textureView: android.view.TextureView? = null

    private fun captureDir(type: String) = java.io.File(app.getExternalFilesDir(type), "DiShus").apply { mkdirs() }
    private fun stamp() = java.text.SimpleDateFormat("yyyy-MM-dd-HHmmss", java.util.Locale.US).format(java.util.Date())

    /** The current frame at the stream's own size, without anything the phone draws on top. */
    fun screenshot() {
        val (w, h) = _ui.value.width to _ui.value.height
        val tv = textureView
        if (tv == null || !_ui.value.connected || w <= 0 || h <= 0) { showNotice("There's no picture to capture yet."); return }
        val bmp = runCatching { tv.getBitmap(w, h) }.getOrNull()
        if (bmp == null) { showNotice("The picture couldn't be captured."); return }
        scope.launch(Dispatchers.IO) {
            val f = java.io.File(captureDir(android.os.Environment.DIRECTORY_PICTURES), "DiShus-${stamp()}.png")
            try {
                f.outputStream().use { if (!bmp.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it)) throw java.io.IOException("PNG failed") }
                _ui.update { it.copy(notice = "Screenshot saved in the app (${bmp.width}×${bmp.height}).", galleryFiles = listOf(f)) }
            } catch (e: Exception) {
                f.delete()
                showNotice("The screenshot wasn't saved: " + (if (PhoneDownloads.freeBytes() < (64L shl 20)) "the phone's storage is full." else e.message))
            } finally {
                bmp.recycle()
            }
        }
    }

    fun startRecording() {
        if (recorder != null || !_ui.value.connected) return
        if (PhoneDownloads.freeBytes() < 2 * MIN_FREE_RECORDING) { showNotice("There isn't enough free space on the phone to record."); return }
        recorder = Recorder(
            captureDir(android.os.Environment.DIRECTORY_MOVIES), "DiShus-${stamp()}",
            if (_ui.value.audioOn) audioSpec else null,
        ) { _ui.value.width to _ui.value.height }
        _ui.update { it.copy(recordingSince = android.os.SystemClock.elapsedRealtime()) }
        // start now rather than at the PC's next keyframe
        runCatching { session?.requestKeyframe() }
    }

    fun stopRecording(why: String? = null) {
        val r = recorder ?: return
        finishing = true
        recorder = null
        val since = _ui.value.recordingSince ?: android.os.SystemClock.elapsedRealtime()
        _ui.update { it.copy(recordingSince = null) }
        scope.launch(Dispatchers.IO) {
            val files = r.stop()
            finishing = false
            val secs = (android.os.SystemClock.elapsedRealtime() - since) / 1000
            val problem = why ?: r.error
            val text = buildString {
                if (files.isEmpty()) append("Nothing was recorded")
                else append("Recording saved in the app, %d:%02d".format(secs / 60, secs % 60))
                if (files.size > 1) append(", in ${files.size} files: the picture size changed while recording")
                append(".")
                if (r.silent && files.isNotEmpty()) append(" No sound: this phone can't put the PC's sound into an MP4.")
                if (problem != null) append(" Stopped because $problem.")
            }
            _ui.update { it.copy(notice = text, galleryFiles = files) }
        }
    }

    /** Finished screenshots and recordings still in the app (their notice was dismissed). */
    fun captures(): List<java.io.File> = if (recorder != null || finishing) emptyList() else
        listOf(android.os.Environment.DIRECTORY_PICTURES, android.os.Environment.DIRECTORY_MOVIES)
            .flatMap { captureDir(it).listFiles().orEmpty().toList() }.filter { it !in saving }.sortedBy { it.lastModified() }

    fun showCaptures(files: List<java.io.File>) {
        val n = if (files.size == 1) "1 capture is" else "${files.size} captures are"
        _ui.update { it.copy(notice = "$n in the app (${mb(files.sumOf { f -> f.length() })}).", galleryFiles = files) }
    }

    /** Moves captures into the phone's gallery (Pictures/DiShus, Movies/DiShus). */
    fun saveToGallery(captures: List<java.io.File>) {
        val files = captures.filter { saving.add(it) }
        if (files.isEmpty()) return
        scope.launch(Dispatchers.IO) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
                showNotice("Saving to the gallery needs Android 10 or newer. The files stay in the app's folder."); return@launch
            }
            try {
                for (f in files) {
                    val png = f.name.endsWith(".png")
                    val values = android.content.ContentValues().apply {
                        put(android.provider.MediaStore.MediaColumns.DISPLAY_NAME, f.name)
                        put(android.provider.MediaStore.MediaColumns.MIME_TYPE, if (png) "image/png" else "video/mp4")
                        put(android.provider.MediaStore.MediaColumns.RELATIVE_PATH,
                            (if (png) android.os.Environment.DIRECTORY_PICTURES else android.os.Environment.DIRECTORY_MOVIES) + "/DiShus")
                        put(android.provider.MediaStore.MediaColumns.IS_PENDING, 1)
                    }
                    val coll = if (png) android.provider.MediaStore.Images.Media.EXTERNAL_CONTENT_URI
                        else android.provider.MediaStore.Video.Media.EXTERNAL_CONTENT_URI
                    val uri = app.contentResolver.insert(coll, values) ?: throw java.io.IOException("the gallery can't be written")
                    try {
                        app.contentResolver.openOutputStream(uri, "w")!!.use { out -> f.inputStream().use { it.copyTo(out) } }
                        app.contentResolver.update(uri, android.content.ContentValues().apply {
                            put(android.provider.MediaStore.MediaColumns.IS_PENDING, 0)
                        }, null, null)
                    } catch (e: Exception) {
                        app.contentResolver.delete(uri, null, null)
                        throw e
                    }
                    f.delete() // it's in the gallery now
                }
                showNotice(if (files.size == 1) "Saved to the gallery." else "${files.size} files saved to the gallery.")
            } catch (e: Exception) {
                showNotice("Not saved to the gallery: " + (if (PhoneDownloads.freeBytes() < (64L shl 20)) "the phone's storage is full." else e.message))
            }
        }.invokeOnCompletion { saving.removeAll(files.toSet()) }
    }

    fun showNotice(text: String) { _ui.update { it.copy(notice = text) } }

    // ---------- input ----------

    private fun send(block: (RemoteSession) -> Unit) {
        val s = session ?: return
        runCatching { block(s) }
    }

    /** Non-modifier key press/release. Releasing a key consumes sticky modifiers. */
    fun key(code: Int, down: Boolean) {
        if (code in Evdev.MODIFIERS) return
        send { it.key(code.toUShort(), down) }
        if (!down) releaseSticky()
    }

    /** Tap on a modifier: OFF → STICKY → OFF; LOCKED → OFF. */
    fun modifierTap(code: Int) {
        when (mods[code] ?: ModState.OFF) {
            ModState.OFF -> { mods[code] = ModState.STICKY; send { it.key(code.toUShort(), true) } }
            ModState.STICKY, ModState.LOCKED -> { mods.remove(code); send { it.key(code.toUShort(), false) } }
        }
        publishMods()
    }

    /** Long-press on a modifier: lock it down until tapped again. */
    fun modifierLock(code: Int) {
        if (mods[code] == null) send { it.key(code.toUShort(), true) }
        mods[code] = ModState.LOCKED
        publishMods()
    }

    private fun releaseSticky() {
        val sticky = mods.filterValues { it == ModState.STICKY }.keys
        if (sticky.isEmpty()) return
        for (c in sticky) { mods.remove(c); send { it.key(c.toUShort(), false) } }
        publishMods()
    }

    private fun publishMods() { _ui.update { it.copy(mods = HashMap(mods)) } }

    fun mouseMove(dx: Int, dy: Int) {
        if (dx == 0 && dy == 0) return
        send { it.mouseMove(dx.coerceIn(-4096, 4096).toShort(), dy.coerceIn(-4096, 4096).toShort()) }
    }

    fun button(b: Int, down: Boolean) {
        send { it.mouseButton(b.toUByte(), down) }
        if (!down) releaseSticky()
    }

    fun click(b: Int) { button(b, true); button(b, false) }

    fun scroll(dx: Int, dy: Int) {
        if (dx == 0 && dy == 0) return
        send { it.scroll(dx.coerceIn(-2400, 2400).toShort(), dy.coerceIn(-2400, 2400).toShort()) }
    }

    fun releaseAll() {
        mods.clear(); publishMods()
        send { it.releaseAll() }
    }

    /** The stream settings, with this PC's own monitor. */
    fun stream(): StreamSettings = app.prefs.stream.copy(monitor = app.prefs.monitorFor(pcId).toUByte())

    fun applyStream(settings: StreamSettings) {
        app.prefs.stream = settings
        app.prefs.setMonitorFor(pcId, settings.monitor.toInt())
        _ui.update { it.copy(monitor = settings.monitor.toInt()) }
        send { it.setStream(app.prefs.toSend(settings)) }
    }

    /** The remote screen's monitor button: the next monitor, same connection. */
    fun nextMonitor() {
        val n = _ui.value.monitors.size
        if (n > 1) applyStream(stream().copy(monitor = ((_ui.value.monitor + 1) % n).toUByte()))
    }

    fun renew(days: Int) = send { it.renew(days.toUShort()) }
}
