import { HarnessError } from "../harnessClient";
import {
  isTauri,
  ttsEnqueueWav,
  ttsFinish,
  ttsPlayWav,
  ttsStop as desktopTtsStop,
} from "../desktopBridge";
import { detectLocale, translate } from "../locale/translate";
import { transport } from "../transport";
import { toast } from "./toastStore";
import { withVoiceEnsure } from "./voiceEnsure";
import {
  VOICE_OFF,
  preferredTtsCatalogId,
  speakVoiceForCatalog,
} from "./voiceCatalog";

type Listener = () => void;

let activeKey: string | null = null;
let busy = false;
let playing = false;
let generation = 0;
let endTimer: ReturnType<typeof setTimeout> | null = null;
const listeners = new Set<Listener>();

function emit() {
  for (const listener of listeners) listener();
}

function clearEndTimer() {
  if (endTimer === null) return;
  clearTimeout(endTimer);
  endTimer = null;
}

function stopInternal() {
  generation += 1;
  busy = false;
  playing = false;
  activeKey = null;
  clearEndTimer();
  emit();
}

function armEndTimer(token: number, durationMs: number) {
  clearEndTimer();
  const wait = Math.max(50, durationMs || 0);
  endTimer = setTimeout(() => {
    if (token !== generation) return;
    stopInternal();
  }, wait);
}

function bytesFromBase64(value: string): Uint8Array {
  const binary = atob(value.trim());
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

function isRiffWav(bytes: Uint8Array): boolean {
  return (
    bytes.length >= 44 &&
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46
  );
}

async function playClipBytes(id: string, token: number, durationMs = 0, wavBase64?: string) {
  const bytes = wavBase64
    ? bytesFromBase64(wavBase64)
    : new Uint8Array(await (await transport.ttsClip(id)).arrayBuffer());
  if (token !== generation) return;
  if (!isRiffWav(bytes)) {
    throw new Error(ttsErrorCopy());
  }
  await ttsPlayWav(bytes);
  if (token !== generation) {
    void desktopTtsStop();
    return;
  }
  busy = false;
  playing = true;
  emit();
  const waitMs =
    durationMs > 0 ? durationMs : Math.max(400, Math.round(Math.max(0, bytes.length - 44) / 48) + 280);
  armEndTimer(token, waitMs);
}

export function subscribeTts(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function ttsActiveKey(): string | null {
  return activeKey;
}

export function ttsBusy(): boolean {
  return busy;
}

export function stopTts() {
  stopInternal();
  void desktopTtsStop();
  void transport.ttsStop();
}

export async function playTtsClip(id: string, key = `clip:${id}`, durationMs = 0) {
  if (!isTauri) {
    toast.error(ttsErrorCopy());
    return;
  }
  const token = ++generation;
  busy = true;
  playing = false;
  activeKey = key;
  clearEndTimer();
  emit();
  try {
    await playClipBytes(id, token, durationMs);
  } catch (error) {
    if (token !== generation) return;
    stopInternal();
    toast.error(ttsFailureCopy(error));
  }
}

export async function speakText(text: string, key: string) {
  const trimmed = text.trim();
  if (!trimmed) return;
  if (!isTauri) {
    toast.error(ttsErrorCopy());
    return;
  }
  const token = ++generation;
  try {
    const catalogId = preferredTtsCatalogId();
    const ensured = await withVoiceEnsure(
      () =>
        transport.ttsEnsure(
          catalogId !== VOICE_OFF ? { catalogId } : {},
        ),
      {
        preparing: translate(detectLocale(), "tts.preparing"),
        ready: translate(detectLocale(), "tts.ready"),
      },
      () => transport.ttsStatus(),
    );
    if (token !== generation) return;
    busy = true;
    playing = false;
    activeKey = key;
    clearEndTimer();
    emit();
    const status = await transport.ttsStatus();
    const spoken = await transport.ttsSpeak({
      text: trimmed,
      voice: speakVoiceForCatalog(catalogId, status.voice ?? ensured.voice),
      play: false,
      stream: true,
    });
    if (token !== generation) return;
    let totalMs = spoken.durationMs || 0;
    const playFirst = playClipBytes(spoken.id, token, totalMs, spoken.wavBase64);
    let nextPromise = spoken.hasMore ? transport.ttsSpeakNext(spoken.id) : null;
    await playFirst;
    if (token !== generation) return;
    const playStarted = Date.now();
    const bumpTimer = () =>
      armEndTimer(token, Math.max(50, totalMs - (Date.now() - playStarted) + 280));
    while (nextPromise) {
      const next = await nextPromise;
      if (token !== generation) return;
      if (!next || next.done || !next.wavBase64) break;
      const bytes = bytesFromBase64(next.wavBase64);
      if (!isRiffWav(bytes)) {
        throw new Error(ttsErrorCopy());
      }
      const enqueue = ttsEnqueueWav(bytes);
      totalMs += next.durationMs || 0;
      bumpTimer();
      nextPromise = next.hasMore ? transport.ttsSpeakNext(spoken.id) : null;
      await enqueue;
      if (token !== generation) return;
    }
    if (token === generation) await ttsFinish();
  } catch (error) {
    if (token !== generation) return;
    stopInternal();
    toast.error(ttsFailureCopy(error));
  }
}

export function isTtsNeedModel(reason: string): boolean {
  return /start (?:mili-tts|zhima-tts|lvdou-tts|a tts model) in local models first/i.test(reason);
}

function ttsErrorCopy() {
  return translate(detectLocale(), "tts.error");
}

function ttsFailureCopy(error: unknown): string {
  const message =
    error instanceof HarnessError ? error.message : error instanceof Error ? error.message : "";
  if (isTtsNeedModel(message)) return translate(detectLocale(), "tts.needModel");
  return message.trim() || ttsErrorCopy();
}
