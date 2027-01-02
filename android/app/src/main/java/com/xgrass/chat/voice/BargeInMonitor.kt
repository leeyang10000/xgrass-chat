package com.xgrass.chat.voice

import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.NoiseSuppressor
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.max
import kotlin.math.sqrt

/**
 * Watches the mic while TTS is playing. SpeechRecognizer cannot share the
 * audio path with speaker playback on many OEMs, so barge-in uses a short
 * AudioRecord + AEC and looks for a speech onset over the echo floor.
 */
internal class BargeInMonitor(
    private val onBargeIn: () -> Unit,
) {
    private val wanted = AtomicBoolean(false)
    private val lock = Any()
    private var record: AudioRecord? = null
    private var aec: AcousticEchoCanceler? = null
    private var ns: NoiseSuppressor? = null
    private var thread: Thread? = null

    fun setEnabled(enabled: Boolean) {
        if (enabled) start() else stop()
    }

    fun start() {
        wanted.set(true)
        synchronized(lock) {
            if (thread?.isAlive == true && record != null) return
            stopLocked()
            val rec = buildRecord() ?: run {
                wanted.set(false)
                return
            }
            val aecFx = runCatching {
                if (AcousticEchoCanceler.isAvailable()) {
                    AcousticEchoCanceler.create(rec.audioSessionId)?.also { it.enabled = true }
                } else {
                    null
                }
            }.getOrNull()
            val nsFx = runCatching {
                if (NoiseSuppressor.isAvailable()) {
                    NoiseSuppressor.create(rec.audioSessionId)?.also { it.enabled = true }
                } else {
                    null
                }
            }.getOrNull()
            val started = runCatching { rec.startRecording() }.isSuccess &&
                rec.recordingState == AudioRecord.RECORDSTATE_RECORDING
            if (!started) {
                runCatching { aecFx?.release() }
                runCatching { nsFx?.release() }
                runCatching { rec.release() }
                wanted.set(false)
                return
            }
            record = rec
            aec = aecFx
            ns = nsFx
            thread = Thread({ loop(rec) }, "xgrass-barge-in").apply {
                isDaemon = true
                start()
            }
        }
    }

    fun stop() {
        wanted.set(false)
        synchronized(lock) { stopLocked() }
    }

    private fun stopLocked() {
        val rec = record
        record = null
        val aecFx = aec
        aec = null
        val nsFx = ns
        ns = null
        runCatching { rec?.stop() }
        runCatching { aecFx?.release() }
        runCatching { nsFx?.release() }
        runCatching { rec?.release() }
        thread = null
    }

    private fun loop(rec: AudioRecord) {
        val buf = ShortArray(FRAME)
        var warmup = 0
        var slow = 0.0
        var fast = 0.0
        var primed = false
        var hot = 0
        try {
            while (wanted.get() && rec.state == AudioRecord.STATE_INITIALIZED) {
                val n = rec.read(buf, 0, buf.size)
                if (n <= 0) continue
                var sum = 0.0
                for (i in 0 until n) {
                    val v = buf[i].toDouble()
                    sum += v * v
                }
                val rms = sqrt(sum / n)
                warmup++
                if (warmup < WARMUP_FRAMES) continue
                if (!primed) {
                    slow = rms
                    fast = rms
                    primed = true
                    continue
                }
                slow = slow * 0.96 + rms * 0.04
                fast = fast * 0.55 + rms * 0.45
                val floor = max(slow, MIN_FLOOR)
                if (fast > floor * ONSET_RATIO && fast > MIN_VOICE && rms > floor + MIN_DELTA) {
                    hot++
                    if (hot >= HOT_FRAMES) {
                        wanted.set(false)
                        synchronized(lock) {
                            if (record === rec) stopLocked()
                        }
                        onBargeIn()
                        break
                    }
                } else {
                    hot = 0
                }
            }
        } finally {
            synchronized(lock) {
                if (record === rec) stopLocked()
            }
        }
    }

    private fun buildRecord(): AudioRecord? {
        val min = AudioRecord.getMinBufferSize(SAMPLE_HZ, CHANNEL, ENCODING)
        if (min <= 0) return null
        val size = max(min, FRAME * 4 * 2)
        for (source in intArrayOf(
            MediaRecorder.AudioSource.VOICE_COMMUNICATION,
            MediaRecorder.AudioSource.MIC,
        )) {
            val rec = runCatching {
                AudioRecord(source, SAMPLE_HZ, CHANNEL, ENCODING, size)
            }.getOrNull() ?: continue
            if (rec.state == AudioRecord.STATE_INITIALIZED) return rec
            runCatching { rec.release() }
        }
        return null
    }

    companion object {
        private const val SAMPLE_HZ = 16_000
        private const val FRAME = 320
        private const val CHANNEL = AudioFormat.CHANNEL_IN_MONO
        private const val ENCODING = AudioFormat.ENCODING_PCM_16BIT
        private const val WARMUP_FRAMES = 16
        private const val HOT_FRAMES = 7
        private const val ONSET_RATIO = 1.45
        private const val MIN_FLOOR = 280.0
        private const val MIN_VOICE = 900.0
        private const val MIN_DELTA = 350.0
    }
}
