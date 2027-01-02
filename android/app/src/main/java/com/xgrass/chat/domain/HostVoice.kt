package com.xgrass.chat.domain

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Base64

data class HoldSpeakChrome(
    val active: Boolean = false,
    val cancelling: Boolean = false,
    val level: Float = 0f,
)

object HoldSpeak {
    const val cancelDistance = 72f
    const val overlayHeight = 360f
    const val barCount = 28
    const val maxBarCount = 56
    const val barWidth = 3f
    const val barSpacing = 2.5f

    fun cancelling(translationY: Float): Boolean = translationY < -cancelDistance

    fun barCount(forWidth: Float): Int {
        val pitch = barWidth + barSpacing
        if (forWidth <= pitch) return barCount
        return minOf(maxBarCount, maxOf(barCount, ((forWidth + barSpacing) / pitch).toInt()))
    }

    fun barHeights(level: Float, count: Int = barCount, phase: Float = 0f): List<Float> {
        val strength = level.coerceIn(0.22f, 1f)
        return List(count) { index ->
            val wave = kotlin.math.abs(kotlin.math.sin(index * 0.55 + phase))
            6f + (22f * strength * (0.28f + 0.72f * wave))
        }
    }
}

object VoiceCatalog {
    const val OFF = "off"
    val ttsIds = listOf("mili-tts", "zhima-tts", "lvdou-tts")
    val asrIds = listOf("sensevoice-small")
    const val sampleRate = 16_000
    const val maxSeconds = 60
    const val streamMs = 200L
    const val listenArmMs = 600L

    fun normalizeTts(value: String?): String = normalize(value, ttsIds.toSet())
    fun normalizeAsr(value: String?): String = normalize(value, asrIds.toSet())

    /** Hold-to-speak always starts a catalog ASR model, even when auto ASR is Off. */
    fun ensureAsrId(value: String?): String {
        val id = normalizeAsr(value)
        return if (id == OFF) asrIds.first() else id
    }

    /** Speak always starts a catalog TTS model, even when auto TTS is Off. */
    fun ensureTtsId(value: String?): String {
        val id = normalizeTts(value)
        return if (id == OFF) ttsIds.first() else id
    }

    fun ttsLabel(id: String): String = when (id) {
        "mili-tts" -> "mili-tts"
        "zhima-tts" -> "芝麻 TTS"
        "lvdou-tts" -> "绿豆 TTS"
        else -> "关闭"
    }

    fun asrLabel(id: String): String = if (id == "sensevoice-small") "SenseVoice" else "关闭"

    fun speakVoice(catalogId: String, stored: String?): String? {
        val kept = stored?.trim().orEmpty()
        val catalog = normalizeTts(catalogId)
        if (catalog == OFF) return kept.ifEmpty { null }
        val allowed = voices(catalog)
        if (kept in allowed) return kept
        return allowed.firstOrNull()
    }

    fun isNeedModel(reason: String): Boolean =
        Regex("not loaded|no SenseVoice|onnx host is not attached|Start a TTS|Start mili|Start zhima|Start lvdou")
            .containsMatchIn(reason)

    fun isMicDenied(reason: String): Boolean =
        Regex("notallowed|permission|denied|not authorized|not permitted|tcc", RegexOption.IGNORE_CASE)
            .containsMatchIn(reason)

    private fun normalize(value: String?, allowed: Set<String>): String {
        val id = value?.trim().orEmpty()
        if (id.isEmpty() || id == OFF || id == "none" || id == "false") return OFF
        return if (id in allowed) id else OFF
    }

    private fun voices(catalog: String): List<String> = when (catalog) {
        "zhima-tts" -> listOf("zhima")
        "lvdou-tts" -> listOf("lvdou", "robot", "child", "uncle", "elf", "drama", "cold", "crowd")
        "mili-tts" -> listOf("suqing", "linxi", "luchuan")
        else -> emptyList()
    }
}

object TtsSpeak {
    fun key(entryId: String?, text: String): String {
        val id = entryId?.trim().orEmpty()
        return id.ifEmpty { text.trim() }
    }

    /** Host `speak` / `speak/next` put each sentence in `wavBase64`. The clip store keeps only the first sentence. */
    fun wavBytes(base64: String?): ByteArray? {
        val trimmed = base64?.trim().orEmpty()
        if (trimmed.isEmpty()) return null
        val bytes = runCatching { Base64.getMimeDecoder().decode(trimmed) }.getOrNull() ?: return null
        return bytes.takeIf { isRiffWav(it) }
    }

    fun isRiffWav(bytes: ByteArray): Boolean {
        if (bytes.size < 12) return false
        return bytes[0] == 'R'.code.toByte() &&
            bytes[1] == 'I'.code.toByte() &&
            bytes[2] == 'F'.code.toByte() &&
            bytes[3] == 'F'.code.toByte() &&
            bytes[8] == 'W'.code.toByte() &&
            bytes[9] == 'A'.code.toByte() &&
            bytes[10] == 'V'.code.toByte() &&
            bytes[11] == 'E'.code.toByte()
    }
}

data class VoicePrefs(
    val autoTts: Boolean = false,
    val ttsModel: String = VoiceCatalog.ttsIds.first(),
    val autoAsr: Boolean = false,
    val asrModel: String = VoiceCatalog.asrIds.first(),
    val autoAsrSend: Boolean = false,
) {
    /** Engines to start after a settings change: newly enabled, or switched while enabled. */
    fun modelsToStart(previous: VoicePrefs): VoicePrefs = copy(
        autoTts = autoTts && (!previous.autoTts || previous.ttsModel != ttsModel),
        autoAsr = autoAsr && (!previous.autoAsr || previous.asrModel != asrModel),
    )
}

/** [legacyTts] and [legacyAsr] come from older builds, where "off" disabled auto mode. */
fun voicePrefsFrom(
    autoTts: Boolean? = null,
    ttsModel: String? = null,
    autoAsr: Boolean? = null,
    asrModel: String? = null,
    autoAsrSend: Boolean = false,
    legacyTts: String? = null,
    legacyAsr: String? = null,
): VoicePrefs = VoicePrefs(
    autoTts = autoTts ?: (VoiceCatalog.normalizeTts(legacyTts) != VoiceCatalog.OFF),
    ttsModel = VoiceCatalog.ensureTtsId(ttsModel ?: legacyTts),
    autoAsr = autoAsr ?: (VoiceCatalog.normalizeAsr(legacyAsr) != VoiceCatalog.OFF),
    asrModel = VoiceCatalog.ensureAsrId(asrModel ?: legacyAsr),
    autoAsrSend = autoAsrSend,
)

object DictationText {
    fun append(base: String, text: String): String {
        if (base.isEmpty()) return text
        if (text.isEmpty()) return base
        if (base.last().isWhitespace()) return base + text
        val latin = { ch: Char -> ch.isLetterOrDigit() }
        if (latin(base.last()) && latin(text.first())) return "$base $text"
        return base + text
    }

    fun stripPartial(value: String, tail: String): String {
        if (tail.isEmpty()) return value
        return if (value.endsWith(tail)) value.dropLast(tail.length) else value
    }

    fun mergePartial(value: String, tail: String, partial: String): Pair<String, String> {
        val base = stripPartial(value, tail)
        val text = partial.trim()
        if (text.isEmpty()) return base to ""
        val next = append(base, text)
        return next to next.substring(base.length)
    }

    fun commit(value: String, tail: String, utterances: List<String>): Pair<String, String> {
        var current = stripPartial(value, tail)
        for (raw in utterances) {
            val text = raw.trim()
            if (text.isNotEmpty()) current = append(current, text)
        }
        return current to ""
    }
}

object HostPcm {
    fun resample(input: FloatArray, fromRate: Int, toRate: Int): FloatArray {
        if (input.isEmpty() || fromRate <= 0 || toRate <= 0) return FloatArray(0)
        if (fromRate == toRate) return input
        val ratio = fromRate.toDouble() / toRate.toDouble()
        val length = maxOf(1, kotlin.math.round(input.size / ratio).toInt())
        val last = input.lastIndex
        val out = FloatArray(length)
        for (index in 0 until length) {
            val position = index * ratio
            val left = minOf(last, kotlin.math.floor(position).toInt())
            val right = minOf(last, left + 1)
            val mix = (position - left).toFloat()
            out[index] = input[left] * (1 - mix) + input[right] * mix
        }
        return out
    }

    fun clip(samples: FloatArray, sampleRate: Int, maxSeconds: Int = VoiceCatalog.maxSeconds): FloatArray {
        val maxCount = maxOf(1, sampleRate * maxSeconds)
        return if (samples.size > maxCount) samples.copyOf(maxCount) else samples
    }

    fun encodeF32LeBase64(samples: FloatArray): String {
        val bytes = ByteArray(samples.size * 4)
        ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN).asFloatBuffer().put(samples)
        return Base64.getEncoder().encodeToString(bytes)
    }

    fun prepare(chunks: FloatArray, fromRate: Int): Triple<FloatArray, Int, String> {
        val merged = clip(chunks, fromRate)
        val samples = resample(merged, fromRate, VoiceCatalog.sampleRate)
        return Triple(samples, VoiceCatalog.sampleRate, encodeF32LeBase64(samples))
    }
}
