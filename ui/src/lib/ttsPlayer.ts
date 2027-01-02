import { HarnessError } from "../harnessClient";
import { transport } from "../transport";
import { toast } from "./toastStore";

type Listener = () => void;

let audio: HTMLAudioElement | null = null;
let objectUrl: string | null = null;
let activeKey: string | null = null;
let busy = false;
let generation = 0;
const listeners = new Set<Listener>();

function emit() {
  for (const listener of listeners) listener();
}

function releaseAudio() {
  if (audio) {
    audio.onended = null;
    audio.onerror = null;
    audio.pause();
    audio.src = "";
    audio = null;
  }
  if (objectUrl) {
    URL.revokeObjectURL(objectUrl);
    objectUrl = null;
  }
}

function stopInternal() {
  generation += 1;
  busy = false;
  activeKey = null;
  releaseAudio();
  emit();
}

async function playBlob(blob: Blob, key: string, token: number) {
  if (token !== generation) return;
  releaseAudio();
  const url = URL.createObjectURL(blob);
  objectUrl = url;
  const next = new Audio(url);
  audio = next;
  next.onended = () => {
    if (token !== generation) return;
    stopInternal();
  };
  next.onerror = () => {
    if (token !== generation) return;
    stopInternal();
  };
  busy = false;
  activeKey = key;
  emit();
  try {
    await next.play();
  } catch {
    if (token === generation) stopInternal();
  }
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
}

export async function playTtsClip(id: string, key = `clip:${id}`) {
  const token = ++generation;
  busy = true;
  activeKey = key;
  emit();
  try {
    const blob = await transport.ttsClip(id);
    await playBlob(blob, key, token);
  } catch (error) {
    if (token !== generation) return;
    stopInternal();
    const message =
      error instanceof HarnessError ? error.message : error instanceof Error ? error.message : "";
    toast.error(message || ttsErrorCopy());
  }
}

export async function speakText(text: string, key: string) {
  const trimmed = text.trim();
  if (!trimmed) return;
  if (activeKey === key && (busy || audio)) {
    stopInternal();
    return;
  }
  const token = ++generation;
  busy = true;
  activeKey = key;
  emit();
  try {
    const spoken = await transport.ttsSpeak({ text: trimmed, play: false });
    if (token !== generation) return;
    const blob = await transport.ttsClip(spoken.id);
    await playBlob(blob, key, token);
  } catch (error) {
    if (token !== generation) return;
    stopInternal();
    const message =
      error instanceof HarnessError ? error.message : error instanceof Error ? error.message : "";
    toast.error(message || ttsErrorCopy());
  }
}

function ttsErrorCopy() {
  const lang = document.documentElement.lang || "";
  return lang.toLowerCase().startsWith("zh") ? "朗读失败" : "Could not speak this reply";
}
