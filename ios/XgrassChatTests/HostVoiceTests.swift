import XCTest
@testable import XgrassChat

final class HostVoiceTests: XCTestCase {
    func testVoiceCatalogNormalizesLegacyAndUnknownIds() {
        XCTAssertEqual(VoiceCatalog.normalizeTts("mili-tts"), "mili-tts")
        XCTAssertEqual(VoiceCatalog.normalizeTts("zhima-tts"), "zhima-tts")
        XCTAssertEqual(VoiceCatalog.normalizeTts("off"), VoiceCatalog.off)
        XCTAssertEqual(VoiceCatalog.normalizeTts("false"), VoiceCatalog.off)
        XCTAssertEqual(VoiceCatalog.normalizeTts("unknown"), VoiceCatalog.off)
        XCTAssertEqual(VoiceCatalog.normalizeAsr("sensevoice-small"), "sensevoice-small")
        XCTAssertEqual(VoiceCatalog.normalizeAsr("off"), VoiceCatalog.off)
        XCTAssertEqual(VoiceCatalog.speakVoice(catalogId: "mili-tts", stored: "linxi"), "linxi")
        XCTAssertEqual(VoiceCatalog.speakVoice(catalogId: "mili-tts", stored: "missing"), "suqing")
        XCTAssertTrue(VoiceCatalog.isNeedModel("no SenseVoice ASR session is loaded"))
        XCTAssertTrue(VoiceCatalog.isMicDenied("Permission denied"))
        XCTAssertFalse(VoiceCatalog.isNeedModel("empty recording"))
    }

    func testTtsSpeakKeyPrefersEntryId() {
        XCTAssertEqual(TtsSpeak.key(entryId: "a1", text: "hello"), "a1")
        XCTAssertEqual(TtsSpeak.key(entryId: "  ", text: "hello"), "hello")
        XCTAssertEqual(TtsSpeak.key(entryId: "", text: "  hi  "), "hi")
    }

    func testTtsSpeakDecodesRiffWavBase64AndRejectsJunk() {
        var riff = Data("RIFF".utf8)
        riff.append(contentsOf: [0, 0, 0, 0])
        riff.append(contentsOf: Data("WAVE".utf8))
        riff.append(contentsOf: [1, 2, 3, 4])
        let encoded = riff.base64EncodedString()
        let decoded = TtsSpeak.wavData(from: ["wavBase64": .string(encoded)])
        XCTAssertEqual(decoded, riff)
        XCTAssertTrue(TtsSpeak.isRiffWav(riff))
        XCTAssertNil(TtsSpeak.wavData(from: ["wavBase64": .string("not-wav")]))
        XCTAssertNil(TtsSpeak.wavData(from: ["id": .string("clip-1")]))
        XCTAssertFalse(TtsSpeak.isRiffWav(Data("JSON".utf8)))
    }

    func testVoicePrefsMigratesLegacyAutoTtsBool() {
        let legacy = VoicePrefs.from(.object(["autoTts": .bool(true)]))
        XCTAssertEqual(legacy.ttsModel, "mili-tts")
        XCTAssertTrue(legacy.autoTts)
        let off = VoicePrefs.from(.object(["autoTtsModel": .string("off"), "autoAsrSend": .bool(true)]))
        XCTAssertEqual(off.ttsModel, "mili-tts")
        XCTAssertFalse(off.autoTts)
        XCTAssertTrue(off.autoAsrSend)
    }

    func testVoicePrefsStartsOnlyChangedEngines() {
        let off = VoicePrefs()
        let on = VoicePrefs(autoTts: true)
        XCTAssertFalse(VoicePrefs(ttsModel: "zhima-tts").modelsToStart(after: off).autoTts)
        XCTAssertTrue(on.modelsToStart(after: off).autoTts)
        XCTAssertTrue(VoicePrefs(autoTts: true, ttsModel: "zhima-tts").modelsToStart(after: on).autoTts)
        let both = VoicePrefs(autoTts: true, autoAsr: true).modelsToStart(after: on)
        XCTAssertFalse(both.autoTts)
        XCTAssertTrue(both.autoAsr)
    }

    func testDictationPartialOverlayIsReplacedThenCommitted() {
        let first = DictationText.mergePartial(value: "", tail: "", partial: "你好")
        XCTAssertEqual(first.value, "你好")
        XCTAssertEqual(first.tail, "你好")
        let second = DictationText.mergePartial(value: first.value, tail: first.tail, partial: "你好世界")
        XCTAssertEqual(second.value, "你好世界")
        let committed = DictationText.commit(value: second.value, tail: second.tail, utterances: ["你好世界"])
        XCTAssertEqual(committed.value, "你好世界")
        XCTAssertEqual(committed.tail, "")
        let latin = DictationText.mergePartial(value: "Say", tail: "", partial: "hello")
        XCTAssertEqual(latin.value, "Say hello")
    }

    func testHoldSpeakCancelZoneUsesUpwardTranslation() {
        XCTAssertFalse(HoldSpeak.cancelling(translationY: 0))
        XCTAssertFalse(HoldSpeak.cancelling(translationY: -40))
        XCTAssertTrue(HoldSpeak.cancelling(translationY: -80))
        XCTAssertEqual(HoldSpeak.barHeights(level: 0).count, HoldSpeak.barCount)
        XCTAssertTrue(HoldSpeak.barHeights(level: 1).allSatisfy { $0 >= 4 })
        XCTAssertGreaterThan(HoldSpeak.barCount(forWidth: 320), HoldSpeak.barCount)
        XCTAssertEqual(HoldSpeak.barCount(forWidth: 800), HoldSpeak.maxBarCount)
        XCTAssertEqual(HoldSpeak.barHeights(level: 0.8, count: 40).count, 40)
    }

    func testVoicePrefsStoreDefaultsWithoutStore() {
        let prefs = VoicePrefsStore.load(nil)
        XCTAssertFalse(prefs.autoTts)
        XCTAssertFalse(prefs.autoAsr)
        XCTAssertEqual(prefs.ttsModel, "mili-tts")
        XCTAssertEqual(prefs.asrModel, "sensevoice-small")
        XCTAssertFalse(prefs.autoAsrSend)
    }

    func testVoicePrefsStoreMigratesLegacyAndKeepsModelWhenOff() {
        let store = MemorySecureStore()
        store.setPref(VoicePrefsStore.legacyTtsKey, "zhima-tts")
        store.setPref(VoicePrefsStore.legacyAsrKey, "sensevoice-small")
        var prefs = VoicePrefsStore.load(store)
        XCTAssertEqual(prefs, VoicePrefs(autoTts: true, ttsModel: "zhima-tts", autoAsr: true))
        prefs.autoTts = false
        prefs.autoAsr = false
        VoicePrefsStore.save(store, prefs)
        XCTAssertEqual(VoicePrefsStore.load(store), prefs)
    }

    func testEnsureAsrIdStartsSenseVoiceWhenAutoOff() {
        XCTAssertEqual(VoiceCatalog.ensureAsrId("off"), "sensevoice-small")
        XCTAssertEqual(VoiceCatalog.ensureAsrId(nil), "sensevoice-small")
        XCTAssertEqual(VoiceCatalog.ensureAsrId("sensevoice-small"), "sensevoice-small")
    }

    func testEnsureTtsIdStartsMiliWhenAutoOff() {
        XCTAssertEqual(VoiceCatalog.ensureTtsId("off"), "mili-tts")
        XCTAssertEqual(VoiceCatalog.ensureTtsId(nil), "mili-tts")
        XCTAssertEqual(VoiceCatalog.ensureTtsId("zhima-tts"), "zhima-tts")
    }

    func testPcmResampleClipAndLittleEndianEncode() {
        XCTAssertEqual(HostPcm.resample([1, 2, 3, 4], fromRate: 2, toRate: 2), [1, 2, 3, 4])
        XCTAssertEqual(HostPcm.clip([1, 2, 3, 4], sampleRate: 2, maxSeconds: 1), [1, 2])
        let down = HostPcm.resample([0, 1, 0, -1], fromRate: 4, toRate: 2)
        XCTAssertEqual(down.count, 2)
        XCTAssertEqual(down[0], 0)
        let encoded = HostPcm.encodeF32LeBase64([1, -1])
        let bytes = Data(base64Encoded: encoded) ?? Data()
        XCTAssertEqual(bytes.count, 8)
        XCTAssertEqual(bytes.withUnsafeBytes { $0.load(fromByteOffset: 0, as: Float.self) }, 1)
        XCTAssertEqual(bytes.withUnsafeBytes { $0.load(fromByteOffset: 4, as: Float.self) }, -1)
        let prepared = HostPcm.prepare(chunks: [0.5, -0.5], fromRate: VoiceCatalog.sampleRate)
        XCTAssertEqual(prepared.sampleRate, VoiceCatalog.sampleRate)
        XCTAssertEqual(prepared.samples.count, 2)
        XCTAssertFalse(prepared.pcmBase64.isEmpty)
    }
}
