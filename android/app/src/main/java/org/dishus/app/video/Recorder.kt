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
 * Records the stream as it arrives. The PC's H.264 frames go into MP4 with MediaMuxer as they
 * are: the picture is never decoded or re-encoded. The PC's sound (Opus, when [audio] is set)
 * is turned into AAC on the way, because Android's MP4 writer takes no Opus (seen on a Galaxy
 * Z Fold7, Android 16); that uses the phone's own codecs, ~20 ms of sound at a time.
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
    private var aac: AacConverter? = null

    @Volatile var error: String? = null
        private set
    /** The sound couldn't be converted on this phone: the recording has no sound. */
    @Volatile var silent = false
        private set
    @Volatile var started = false
        private set

    fun video(data: ByteArray, ptsUs: Long, keyframe: Boolean) = submit { onVideo(data, ptsUs, keyframe) }

    fun audio(data: ByteArray, ptsUs: Long) = submit { onAudio(data, ptsUs) }

    /** Finish the file; returns every file written (more than one after a size change). */
    fun stop(): List<File> {
        runCatching { worker.submit { closePart(); aac?.release(); aac = null } }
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
        if (t < 0) return // before the first frame
        val a = aac ?: return
        try {
            a.convert(data, t) { buf, info ->
                if (info.presentationTimeUs > lastAudio) { // never backwards (a muxer rule)
                    lastAudio = info.presentationTimeUs
                    m.writeSampleData(audioTrack, buf, info)
                }
            }
        } catch (e: Exception) {
            Log.w("DishusRecord", "sound conversion failed: $e")
            silent = true; audioTrack = -1
            aac?.release(); aac = null
        }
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
                if (aac == null) aac = AacConverter(audio)
                m.addTrack(aacFormat(audio))
            } catch (e: Exception) {
                Log.w("DishusRecord", "no sound in this recording: $e")
                silent = true
                aac?.release(); aac = null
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

    /** Opus packet in, AAC frames out (via PCM), on the recorder's thread. */
    private class AacConverter(a: AudioSpec) {
        private val dec = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_AUDIO_OPUS)
        private val enc = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC)
        private val info = MediaCodec.BufferInfo()
        private val bytesPerUs = a.sampleRate * a.channels * 2 / 1e6

        init {
            try {
                dec.configure(opusFormat(a), null, null, 0)
                enc.configure(
                    MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, a.sampleRate, a.channels).apply {
                        setInteger(MediaFormat.KEY_AAC_PROFILE, android.media.MediaCodecInfo.CodecProfileLevel.AACObjectLC)
                        setInteger(MediaFormat.KEY_BIT_RATE, 160_000)
                        setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 16 * 1024)
                    },
                    null, null, MediaCodec.CONFIGURE_FLAG_ENCODE,
                )
                dec.start(); enc.start()
            } catch (e: Exception) {
                release(); throw e
            }
        }

        fun convert(opus: ByteArray, ptsUs: Long, out: (ByteBuffer, MediaCodec.BufferInfo) -> Unit) {
            val i = dec.dequeueInputBuffer(20_000)
            if (i < 0) return // decoder full: drop 20 ms rather than block the video
            dec.getInputBuffer(i)!!.apply { clear(); put(opus) }
            dec.queueInputBuffer(i, 0, opus.size, ptsUs, 0)
            while (true) {
                val o = dec.dequeueOutputBuffer(info, 0)
                if (o < 0) break
                if (info.size > 0) toEncoder(dec.getOutputBuffer(o)!!, info.offset, info.size, info.presentationTimeUs)
                dec.releaseOutputBuffer(o, false)
            }
            drainEncoder(out)
        }

        private fun toEncoder(pcm: ByteBuffer, offset: Int, size: Int, ptsUs: Long) {
            var done = 0
            while (done < size) {
                val i = enc.dequeueInputBuffer(20_000)
                if (i < 0) return
                val dst = enc.getInputBuffer(i)!!.apply { clear() }
                val n = minOf(dst.remaining(), size - done)
                val src = pcm.duplicate().apply { position(offset + done); limit(offset + done + n) }
                dst.put(src)
                enc.queueInputBuffer(i, 0, n, ptsUs + (done / bytesPerUs).toLong(), 0)
                done += n
            }
        }

        private fun drainEncoder(out: (ByteBuffer, MediaCodec.BufferInfo) -> Unit) {
            while (true) {
                val o = enc.dequeueOutputBuffer(info, 0)
                if (o < 0) break
                val config = info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0
                if (!config && info.size > 0) {
                    val buf = enc.getOutputBuffer(o)!!.apply { position(info.offset); limit(info.offset + info.size) }
                    out(buf, info)
                }
                enc.releaseOutputBuffer(o, false)
            }
        }

        fun release() {
            runCatching { dec.stop() }; runCatching { dec.release() }
            runCatching { enc.stop() }; runCatching { enc.release() }
        }
    }

    companion object {
        private const val MAX_QUEUED = 900

        /** AAC-LC in MP4. csd-0 is the AudioSpecificConfig (ISO 14496-3): object type 2, the
         *  sample-rate index and the channel count, so the track can be added before any sound. */
        fun aacFormat(a: AudioSpec): MediaFormat {
            val rates = intArrayOf(96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000)
            val idx = rates.indexOf(a.sampleRate).also { require(it >= 0) { "no AAC rate ${a.sampleRate}" } }
            val asc = (2 shl 11) or (idx shl 7) or (a.channels shl 3)
            return MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, a.sampleRate, a.channels).apply {
                setInteger(MediaFormat.KEY_AAC_PROFILE, android.media.MediaCodecInfo.CodecProfileLevel.AACObjectLC)
                setByteBuffer("csd-0", ByteBuffer.wrap(byteArrayOf((asc shr 8).toByte(), asc.toByte())))
            }
        }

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
