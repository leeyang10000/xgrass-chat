/** Host SenseVoice ASR helpers. The graph is loaded by Local Models; chat only posts PCM. */

export const ASR_SAMPLE_RATE = 16_000;
export const ASR_MAX_SECONDS = 60;
/** Ignore a second mic click for this long; WKWebView often synthesizes one. */
export const ASR_LISTEN_ARM_MS = 600;

const RECORDER_MIME_CANDIDATES = [
  "audio/mp4",
  "audio/aac",
  "audio/webm;codecs=opus",
  "audio/webm",
];

export function pickRecorderMime(): string | undefined {
  if (typeof MediaRecorder === "undefined") return undefined;
  return RECORDER_MIME_CANDIDATES.find((type) => MediaRecorder.isTypeSupported(type));
}

export function dictationFailureReason(error: unknown): string {
  if (error instanceof DOMException && error.name) return error.name;
  if (error instanceof Error && error.name && error.name !== "Error") return error.name;
  if (error instanceof Error && error.message) return error.message;
  const text = String(error ?? "").trim();
  return text || "unknown";
}

export function mergeFloat32(chunks: Float32Array[]): Float32Array {
  const total = chunks.reduce((sum, chunk) => sum + chunk.length, 0);
  const out = new Float32Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.length;
  }
  return out;
}

export function clipToMaxSeconds(
  samples: Float32Array,
  sampleRate: number,
  maxSeconds = ASR_MAX_SECONDS,
): Float32Array {
  const max = Math.max(1, Math.floor(sampleRate * maxSeconds));
  return samples.length > max ? samples.subarray(0, max) : samples;
}

export function resampleLinear(input: Float32Array, fromRate: number, toRate: number): Float32Array {
  if (!input.length || fromRate <= 0 || toRate <= 0) return new Float32Array(0);
  if (fromRate === toRate) return input;
  const ratio = fromRate / toRate;
  const length = Math.max(1, Math.round(input.length / ratio));
  const out = new Float32Array(length);
  for (let index = 0; index < length; index += 1) {
    const position = index * ratio;
    const left = Math.min(input.length - 1, Math.floor(position));
    const right = Math.min(input.length - 1, left + 1);
    const mix = position - left;
    out[index] = input[left] * (1 - mix) + input[right] * mix;
  }
  return out;
}

export function encodePcmF32LeBase64(samples: Float32Array): string {
  const bytes = new Uint8Array(samples.length * 4);
  const view = new DataView(bytes.buffer);
  for (let index = 0; index < samples.length; index += 1) {
    view.setFloat32(index * 4, samples[index] ?? 0, true);
  }
  if (typeof Buffer !== "undefined") {
    return Buffer.from(bytes).toString("base64");
  }
  let binary = "";
  for (let index = 0; index < bytes.length; index += 1) {
    binary += String.fromCharCode(bytes[index] ?? 0);
  }
  return btoa(binary);
}

export function prepareHostAsrPcm(
  chunks: Float32Array[],
  fromRate: number,
): { samples: Float32Array; sampleRate: number; pcmBase64: string } {
  const merged = clipToMaxSeconds(mergeFloat32(chunks), fromRate);
  const samples = resampleLinear(merged, fromRate, ASR_SAMPLE_RATE);
  return {
    samples,
    sampleRate: ASR_SAMPLE_RATE,
    pcmBase64: encodePcmF32LeBase64(samples),
  };
}
