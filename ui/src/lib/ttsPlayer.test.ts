import test, { beforeEach } from "node:test";
import assert from "node:assert/strict";

const callbacks = new Map<number, (event: unknown) => void>();
let onEvent: ((event: unknown) => void) | undefined;
let nativeInterrupts = 0;
let calls: string[] = [];

// Simulate a Tauri webview before importing modules that capture `isTauri`.
(globalThis as unknown as { window: unknown }).window = {
  __TAURI_INTERNALS__: {
    transformCallback: (callback: (event: unknown) => void) => {
      callbacks.set(callbacks.size + 1, callback);
      return callbacks.size;
    },
    invoke: async (cmd: string, args: Record<string, unknown> = {}) => {
      calls.push(cmd);
      if (cmd === "plugin:event|listen") {
        onEvent = callbacks.get(args.handler as number);
        return 1;
      }
      if (cmd === "tts_interrupts") return nativeInterrupts;
      if (cmd === "tts_play") return args.interrupts === nativeInterrupts;
      return null;
    },
  },
};

const { transport } = await import("../transport.ts");
const { playTtsClip, speakText, stopTts, ttsActiveKey, ttsBusy } = await import("./ttsPlayer.ts");

const wav = Buffer.alloc(64);
wav.write("RIFF");
const spoken = { id: "c1", voice: "v", durationMs: 60_000, wavBase64: wav.toString("base64") };
const api = transport as unknown as Record<string, (...args: unknown[]) => Promise<unknown>>;

function deliverInterrupt() {
  onEvent?.({ event: "tts-interrupted", id: 1, payload: nativeInterrupts });
}

function interrupt() {
  nativeInterrupts += 1;
  deliverInterrupt();
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => (resolve = done));
  return { promise, resolve };
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 5));

beforeEach(() => {
  api.ttsStop = async () => {
    calls.push("host_stop");
    return { stopped: true };
  };
  api.ttsEnsure = async () => ({ ready: true, loaded: true });
  api.ttsStatus = async () => ({ ready: true, loaded: true });
  api.ttsSpeak = async () => spoken;
  api.ttsClip = async () => new Blob([wav]);
  stopTts();
  calls = [];
});

test("system interrupt stops playback and resets the control", async () => {
  await speakText("hello", "a1");
  assert.equal(ttsActiveKey(), "a1");
  interrupt();
  assert.equal(ttsActiveKey(), null);
  assert.equal(ttsBusy(), false);
  assert.ok(calls.includes("tts_stop"));
  assert.ok(calls.includes("host_stop"));

  await playTtsClip("c2", "clip:c2", 60_000);
  assert.equal(ttsActiveKey(), "clip:c2");
  stopTts();
});

test("interrupt while idle leaves other devices' playback alone", async () => {
  await speakText("hello", "a1");
  stopTts();
  calls = [];
  interrupt();
  assert.deepEqual(calls, []);
});

test("interrupt during model preparation cancels the pending playback", async () => {
  const ensure = deferred<unknown>();
  api.ttsEnsure = () => ensure.promise;
  const pending = speakText("hello", "a1");
  await tick();
  interrupt();
  ensure.resolve({ ready: true });
  await pending;
  assert.equal(ttsActiveKey(), null);
  assert.ok(!calls.includes("tts_play"));
});

test("audio arriving after wake but before the event is dropped", async () => {
  const speech = deferred<unknown>();
  api.ttsSpeak = () => speech.promise;
  const pending = speakText("hello", "a1");
  await tick();
  assert.equal(ttsBusy(), true);
  nativeInterrupts += 1;
  speech.resolve(spoken);
  await pending;
  assert.equal(ttsActiveKey(), null);
  assert.equal(ttsBusy(), false);

  // The late event must not cancel playback the user started afterwards.
  api.ttsSpeak = async () => spoken;
  await speakText("again", "a2");
  deliverInterrupt();
  assert.equal(ttsActiveKey(), "a2");
  stopTts();
});
