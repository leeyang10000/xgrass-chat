import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import {
  SseParser,
  consumeSseBody,
  parseSseChatEvent,
  type SseFrame,
} from "./harnessClient.ts";

function fixture(name: string): any {
  const path = fileURLToPath(new URL(`../../contracts/v1/${name}`, import.meta.url));
  return JSON.parse(readFileSync(path, "utf8"));
}

test("contract SSE fixture survives UTF-8 split chunks, CRLF, heartbeat and multiline data", async () => {
  const sse = fixture("sse.json");
  const chunks: Uint8Array[] = sse.chunks.map((chunk: string) =>
    new Uint8Array(Buffer.from(chunk, "base64")),
  );
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      for (const chunk of chunks) controller.enqueue(chunk);
      controller.close();
    },
  });
  const frames: SseFrame[] = [];
  await consumeSseBody(body, (frame) => frames.push(frame));
  const events = frames
    .map((frame) => parseSseChatEvent(frame))
    .filter((event): event is NonNullable<ReturnType<typeof parseSseChatEvent>> => event !== null);
  assert.deepEqual(events, sse.expected_events);
});

test("SSE parser handles every split boundary, CRLF split across chunks and comments", () => {
  const raw = ": ping\r\n\r\ndata: {\"type\":\"text-delta\",\rdata: \"delta\":\"你\"}\r\n\r\ndata: {\"type\":\"done\"}\r\n\r\n";
  for (let cut = 1; cut < raw.length; cut += 1) {
    const parser = new SseParser();
    const frames = [
      ...parser.push(raw.slice(0, cut)),
      ...parser.push(raw.slice(cut)),
      ...parser.finish(),
    ];
    const data = frames.map((frame) => frame.data);
    assert.equal(data.length, 2, `split at ${cut}`);
    assert.deepEqual(JSON.parse(data[0]), { type: "text-delta", delta: "你" });
    assert.deepEqual(JSON.parse(data[1]), { type: "done" });
  }
});

test("contract fixtures parse for UI meta, error and app open shapes", () => {
  const meta = fixture("meta.json");
  assert.equal(meta.protocol_version, 1);
  assert.equal(typeof meta.harness_id, "string");
  assert.equal(typeof meta.capabilities.apps_remote, "boolean");

  const error = fixture("error_unauthorized.json");
  assert.equal(typeof error.code, "string");
  assert.equal(typeof error.message, "string");

  const open = fixture("app_open.json");
  assert.ok(open.url.startsWith("/apps/"));
  assert.ok(!open.url.includes("://"));
  assert.equal(open.launch_url, "/apps/__launch");
  assert.ok(open.launch_ticket.startsWith("lt_"));
  assert.equal(open.app.uiType, "static");
  assert.equal(typeof open.app.multiInstance, "boolean");

  const claim = fixture("claim_response.json");
  assert.equal(typeof claim.key.token, "string");
  assert.equal(claim.key.frp_endpoint, null);
  assert.equal(claim.key.local, false);
  assert.equal(claim.key.relay_status, "disabled");
  assert.equal(claim.key.relay_endpoint, null);
  assert.equal(typeof claim.key.relay_policy_epoch, "number");
  assert.equal(typeof claim.key.added_at, "string");
});
