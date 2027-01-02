package com.xgrass.chat.domain

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

class HostVoiceTest {
    @Test
    fun voiceCatalogNormalizesLegacyAndUnknownIds() {
        assertEquals("mili-tts", VoiceCatalog.normalizeTts("mili-tts"))
        assertEquals("zhima-tts", VoiceCatalog.normalizeTts("zhima-tts"))
        assertEquals(VoiceCatalog.OFF, VoiceCatalog.normalizeTts("off"))
        assertEquals(VoiceCatalog.OFF, VoiceCatalog.normalizeTts("false"))
        assertEquals(VoiceCatalog.OFF, VoiceCatalog.normalizeTts("unknown"))
        assertEquals("sensevoice-small", VoiceCatalog.normalizeAsr("sensevoice-small"))
        assertEquals(VoiceCatalog.OFF, VoiceCatalog.normalizeAsr("off"))
        assertEquals("linxi", VoiceCatalog.speakVoice("mili-tts", "linxi"))
        assertEquals("suqing", VoiceCatalog.speakVoice("mili-tts", "missing"))
        assertTrue(VoiceCatalog.isNeedModel("no SenseVoice ASR session is loaded"))
        assertTrue(VoiceCatalog.isMicDenied("Permission denied"))
        assertFalse(VoiceCatalog.isNeedModel("empty recording"))
    }

    @Test
    fun ttsSpeakKeyPrefersEntryId() {
        assertEquals("a1", TtsSpeak.key("a1", "hello"))
        assertEquals("hello", TtsSpeak.key("  ", "hello"))
        assertEquals("hi", TtsSpeak.key("", "  hi  "))
    }

    @Test
    fun ttsSpeakDecodesRiffWavBase64AndRejectsJunk() {
        val riff = byteArrayOf(
            'R'.code.toByte(), 'I'.code.toByte(), 'F'.code.toByte(), 'F'.code.toByte(),
            0, 0, 0, 0,
            'W'.code.toByte(), 'A'.code.toByte(), 'V'.code.toByte(), 'E'.code.toByte(),
            1, 2, 3, 4,
        )
        val encoded = java.util.Base64.getEncoder().encodeToString(riff)
        assertArrayEquals(riff, TtsSpeak.wavBytes(encoded))
        assertTrue(TtsSpeak.isRiffWav(riff))
        assertEquals(null, TtsSpeak.wavBytes("not-wav"))
        assertEquals(null, TtsSpeak.wavBytes(""))
        assertFalse(TtsSpeak.isRiffWav("JSON".toByteArray()))
    }

    @Test
    fun voicePrefsMigratesLegacySettings() {
        assertEquals(VoicePrefs(autoTts = true), voicePrefsFrom(autoTts = true))
        assertEquals(
            VoicePrefs(autoTts = true, ttsModel = "zhima-tts", autoAsr = true),
            voicePrefsFrom(legacyTts = "zhima-tts", legacyAsr = "sensevoice-small"),
        )
        assertEquals(VoicePrefs(autoAsrSend = true), voicePrefsFrom(legacyTts = "off", autoAsrSend = true))
        assertEquals(
            VoicePrefs(ttsModel = "lvdou-tts"),
            voicePrefsFrom(autoTts = false, ttsModel = "lvdou-tts", legacyTts = "zhima-tts"),
        )
    }

    @Test
    fun voicePrefsStartsOnlyChangedEngines() {
        val off = VoicePrefs()
        val on = VoicePrefs(autoTts = true)
        assertFalse(off.copy(ttsModel = "zhima-tts").modelsToStart(off).autoTts)
        assertTrue(on.modelsToStart(off).autoTts)
        assertTrue(on.copy(ttsModel = "zhima-tts").modelsToStart(on).autoTts)
        val both = on.copy(autoAsr = true).modelsToStart(on)
        assertFalse(both.autoTts)
        assertTrue(both.autoAsr)
    }

    @Test
    fun dictationPartialOverlayIsReplacedThenCommitted() {
        val first = DictationText.mergePartial("", "", "你好")
        assertEquals("你好", first.first)
        assertEquals("你好", first.second)
        val second = DictationText.mergePartial(first.first, first.second, "你好世界")
        assertEquals("你好世界", second.first)
        val committed = DictationText.commit(second.first, second.second, listOf("你好世界"))
        assertEquals("你好世界", committed.first)
        assertEquals("", committed.second)
        val latin = DictationText.mergePartial("Say", "", "hello")
        assertEquals("Say hello", latin.first)
    }

    @Test
    fun holdSpeakCancelZoneUsesUpwardTranslation() {
        assertFalse(HoldSpeak.cancelling(0f))
        assertFalse(HoldSpeak.cancelling(-40f))
        assertTrue(HoldSpeak.cancelling(-80f))
        assertEquals(HoldSpeak.barCount, HoldSpeak.barHeights(0f).size)
        assertTrue(HoldSpeak.barHeights(1f).all { it >= 4f })
        assertTrue(HoldSpeak.barCount(320f) > HoldSpeak.barCount)
        assertEquals(HoldSpeak.maxBarCount, HoldSpeak.barCount(800f))
        assertEquals(40, HoldSpeak.barHeights(0.8f, 40).size)
    }

    @Test
    fun ensureAsrIdStartsSenseVoiceWhenAutoOff() {
        assertEquals("sensevoice-small", VoiceCatalog.ensureAsrId("off"))
        assertEquals("sensevoice-small", VoiceCatalog.ensureAsrId(null))
        assertEquals("sensevoice-small", VoiceCatalog.ensureAsrId("sensevoice-small"))
    }

    @Test
    fun ensureTtsIdStartsMiliWhenAutoOff() {
        assertEquals("mili-tts", VoiceCatalog.ensureTtsId("off"))
        assertEquals("mili-tts", VoiceCatalog.ensureTtsId(null))
        assertEquals("zhima-tts", VoiceCatalog.ensureTtsId("zhima-tts"))
    }

    @Test
    fun pcmResampleClipAndLittleEndianEncode() {
        assertArrayEquals(floatArrayOf(1f, 2f, 3f, 4f), HostPcm.resample(floatArrayOf(1f, 2f, 3f, 4f), 2, 2), 0f)
        assertArrayEquals(floatArrayOf(1f, 2f), HostPcm.clip(floatArrayOf(1f, 2f, 3f, 4f), 2, 1), 0f)
        val down = HostPcm.resample(floatArrayOf(0f, 1f, 0f, -1f), 4, 2)
        assertEquals(2, down.size)
        assertEquals(0f, down[0])
        val encoded = HostPcm.encodeF32LeBase64(floatArrayOf(1f, -1f))
        val bytes = java.util.Base64.getDecoder().decode(encoded)
        assertEquals(8, bytes.size)
        val buffer = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(1f, buffer.float)
        assertEquals(-1f, buffer.float)
        val prepared = HostPcm.prepare(floatArrayOf(0.5f, -0.5f), VoiceCatalog.sampleRate)
        assertEquals(VoiceCatalog.sampleRate, prepared.second)
        assertEquals(2, prepared.first.size)
        assertTrue(prepared.third.isNotEmpty())
    }
}
