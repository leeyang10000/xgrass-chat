import assert from "node:assert/strict";
import test from "node:test";
import {
  ASR_SAMPLE_RATE,
  clipToMaxSeconds,
  dictationFailureReason,
  encodePcmF32LeBase64,
  isDictationMicDenied,
  isDictationNeedModel,
  mergeFloat32,
  prepareHostAsrPcm,
  resampleLinear,
} from "./asr.ts";

test("merges, resamples and encodes little-endian f32 PCM", () => {
  const merged = mergeFloat32([new Float32Array([1, 2]), new Float32Array([3])]);
  assert.deepEqual(Array.from(merged), [1, 2, 3]);
  const clipped = clipToMaxSeconds(new Float32Array([1, 2, 3, 4]), 2, 1);
  assert.deepEqual(Array.from(clipped), [1, 2]);
  const down = resampleLinear(new Float32Array([0, 1, 0, -1]), 4, 2);
  assert.equal(down.length, 2);
  assert.equal(down[0], 0);
  const encoded = encodePcmF32LeBase64(new Float32Array([1, -1]));
  const bytes = Buffer.from(encoded, "base64");
  assert.equal(bytes.length, 8);
  assert.equal(bytes.readFloatLE(0), 1);
  assert.equal(bytes.readFloatLE(4), -1);
  const prepared = prepareHostAsrPcm([new Float32Array([0.5, -0.5])], ASR_SAMPLE_RATE);
  assert.equal(prepared.sampleRate, ASR_SAMPLE_RATE);
  assert.equal(prepared.samples.length, 2);
  assert.ok(prepared.pcmBase64.length > 0);
});

test("dictation failure reason prefers DOMException names", () => {
  assert.equal(dictationFailureReason(new DOMException("denied", "NotAllowedError")), "NotAllowedError");
  assert.equal(isDictationMicDenied("failed to open microphone: Permission denied"), true);
  assert.equal(isDictationNeedModel("onnx host is not attached"), true);
  assert.equal(isDictationNeedModel("empty recording"), false);
});
