package org.dishus.app.video

import android.media.MediaCodec
import android.media.MediaFormat
import android.media.MediaMuxer
import android.util.Log
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/**
 * Records the stream as it arrives: the PC's H.264 frames, and its Opus sound when [audio] is
 * set, go into MP4 with MediaMuxer. Nothing is decoded or re-encoded.
 *
 * Starts at the next keyframe. A keyframe with different parameter sets means the picture size
 * changed (the PC's size ladder, or another resolution chosen): the file is closed and the next
 * one ("…-2.mp4") starts at that keyframe. An MP4 video track has one size, and players handle
 * a size change inside one file badly; a clean cut keeps every part playable everywhere.
 *
 * The stream threads only queue samples; one thread does all muxer work. The queue is bounded:
 * if the phone can't keep up writing, the recording stops (with what it has) instead of
 * growing in memory. [size] gives the stream's current width and height for a new file.
 */
class Recorder(
    private val dir: File,
    private val base: String,
    private val audio: AudioSpec?,
    private val size: () -> Pair<Int, Int>,
) {
    data class AudioSpec(val sampleRate: Int, val channels: Int)

    private val worker = Executors.newSingleThreadExecutor { r -> Thread(r, "recorder").apply { isDaemon = true } }
    private val queued = AtomicInteger(0)

    // worker thread only
    private var muxer: MediaMuxer? = null
    private var file: File? = null
    private var sps: ByteArray? = null
    private var videoTrack = -1
    private var audioTrack = -1
    private var t0 = 0L
    private var lastVideo = -1L
    private var lastAudio = -1L
    private var part = 0
    private val done = mutableListOf<File>()

    @Volatile var error: String? = null
        private set
    /** This phone's muxer took no Opus track: the recording has no sound. */
    @Volatile var silent = false
        private set
    @Volatile var started = false
        private set

    fun video(data: ByteArray, ptsUs: Long, keyframe: Boolean) = submit { onVideo(data, ptsUs, keyframe) }

    fun audio(data: ByteArray, ptsUs: Long) = submit { onAudio(data, ptsUs) }

    /** Finish the file; returns every file written (more than one after a size change). */
    fun stop(): List<File> {
        runCatching { worker.submit { closePart() } }
        worker.shutdown()
        worker.awaitTermination(10, TimeUnit.SECONDS)
        return done.toList()
    }

    private fun submit(job: () -> Unit) {
        if (error != null) return
        // ~10 s of 60 fps video plus sound: far more than a working phone ever has waiting
        if (queued.incrementAndGet() > MAX_QUEUED) {
            queued.decrementAndGet()
            fail("the phone could not write the recording fast enough")
            return
        }
        runCatching {
            worker.execute {
                queued.decrementAndGet()
                if (error == null) {
                    try { job() } catch (e: Exception) { fail(e.message ?: e.toString()) }
                }
            }
        }
    }

    private fun fail(why: String) {
        if (error != null) return
        error = why
        Log.w("DishusRecord", "recording stopped: $why")
        runCatching { worker.execute { closePart() } }
    }

    private fun onVideo(data: ByteArray, ptsUs: Long, keyframe: Boolean) {
        if (keyframe) {
            val ps = H264Decoder.extractParameterSets(data)
            if (ps != null && (muxer == null || !ps.first.contentEquals(sps))) {
                closePart()
                openPart(ps, ptsUs)
            }
        }
        val m = muxer ?: return // waiting for the first keyframe
        val t = ptsUs - t0
        if (t <= lastVideo) return // never backwards (a muxer rule)
        lastVideo = t
        val info = MediaCodec.BufferInfo().apply {
            set(0, data.size, t, if (keyframe) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
        }
        m.writeSampleData(videoTrack, ByteBuffer.wrap(data), info)
    }

    private fun onAudio(data: ByteArray, ptsUs: Long) {
        val m = muxer ?: return
        if (audioTrack < 0) return
        val t = ptsUs - t0
        if (t < 0 || t <= lastAudio) return // before the first frame, or late / duplicate
        lastAudio = t
        val info = MediaCodec.BufferInfo().apply { set(0, data.size, t, 0) }
        m.writeSampleData(audioTrack, ByteBuffer.wrap(data), info)
    }

    private fun openPart(ps: Pair<ByteArray, ByteArray>, ptsUs: Long) {
        part++
        val f = File(dir, if (part == 1) "$base.mp4" else "$base-$part.mp4")
        val m = MediaMuxer(f.path, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
        val (w, h) = size()
        val vf = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h).apply {
            setByteBuffer("csd-0", ByteBuffer.wrap(ps.first))
            setByteBuffer("csd-1", ByteBuffer.wrap(ps.second))
        }
        videoTrack = m.addTrack(vf)
        audioTrack = -1
        if (audio != null && !silent) {
            audioTrack = try {
                m.addTrack(opusFormat(audio))
            } catch (e: Exception) {
                Log.w("DishusRecord", "no Opus in MP4 on this phone: $e")
                silent = true
                -1
            }
        }
        m.start()
        muxer = m; file = f; sps = ps.first
        t0 = ptsUs; lastVideo = -1; lastAudio = -1
        started = true
    }

    private fun closePart() {
        val m = muxer ?: return
        muxer = null
        val f = file
        val ok = runCatching { m.stop() }.isSuccess
        runCatching { m.release() }
        if (f != null) { if (ok && f.length() > 0) done += f else f.delete() }
    }

    companion object {
        private const val MAX_QUEUED = 900

        /** Opus in MP4: the OpusHead header (RFC 7845) plus pre-skip and seek pre-roll in ns. */
        fun opusFormat(a: AudioSpec): MediaFormat {
            val preSkip = 312 // libopus' usual encoder delay at 48 kHz
            val head = ByteBuffer.allocate(19).order(ByteOrder.LITTLE_ENDIAN)
                .put("OpusHead".toByteArray()).put(1).put(a.channels.toByte())
                .putShort(preSkip.toShort()).putInt(a.sampleRate).putShort(0).put(0)
            head.flip()
            fun ns(v: Long) = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putLong(v).apply { flip() }
            return MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_OPUS, a.sampleRate, a.channels).apply {
                setByteBuffer("csd-0", head)
                setByteBuffer("csd-1", ns(preSkip * 1_000_000_000L / 48_000))
                setByteBuffer("csd-2", ns(80_000_000L))
            }
        }
    }
}
