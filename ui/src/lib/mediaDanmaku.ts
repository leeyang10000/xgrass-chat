/** Timed bullet comment. `color` is 0xRRGGBB. */

export type DanmakuMode = "scroll" | "top" | "bottom";

export type DanmakuItem = {
  time: number;
  mode: DanmakuMode;
  color: number;
  text: string;
};

const XML_COMMENT = /<d p="([^"]*)"[^>]*>([\s\S]*?)<\/d>/gi;
const MAX_ITEMS = 5000;

export function danmakuModeFromBilibili(mode: number): DanmakuMode {
  if (mode === 4) return "bottom";
  if (mode === 5) return "top";
  return "scroll";
}

export function danmakuModeFromDplayer(type: number): DanmakuMode {
  if (type === 1) return "top";
  if (type === 2) return "bottom";
  return "scroll";
}

export function decodeDanmakuText(raw: string): string {
  return raw
    .replace(/&#x([0-9a-f]+);/gi, (_, hex: string) => {
      const code = Number.parseInt(hex, 16);
      return Number.isFinite(code) ? String.fromCodePoint(code) : "";
    })
    .replace(/&#(\d+);/g, (_, dec: string) => {
      const code = Number.parseInt(dec, 10);
      return Number.isFinite(code) ? String.fromCodePoint(code) : "";
    })
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&amp;/g, "&")
    .replace(/<[^>]+>/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

function pushItem(
  items: DanmakuItem[],
  time: number,
  mode: DanmakuMode,
  color: number,
  text: string,
) {
  if (items.length >= MAX_ITEMS) return;
  const cleaned = decodeDanmakuText(text);
  if (!cleaned || !Number.isFinite(time) || time < 0) return;
  const paint = Number.isFinite(color) && color > 0 ? color & 0xffffff : 0xffffff;
  items.push({ time, mode, color: paint, text: cleaned });
}

export function parseBilibiliXml(source: string): DanmakuItem[] {
  const items: DanmakuItem[] = [];
  XML_COMMENT.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = XML_COMMENT.exec(source))) {
    const fields = (match[1] ?? "").split(",");
    const time = Number(fields[0]);
    const mode = danmakuModeFromBilibili(Number(fields[1] ?? 1));
    const color = Number(fields[3] ?? 0xffffff);
    pushItem(items, time, mode, color, match[2] ?? "");
  }
  items.sort((a, b) => a.time - b.time);
  return items;
}

function parseDplayerRow(row: unknown): DanmakuItem | null {
  if (Array.isArray(row) && row.length >= 5) {
    const time = Number(row[0]);
    const type = Number(row[1]);
    const color = Number(row[2]);
    const text = String(row[4] ?? "");
    if (!Number.isFinite(time) || !text) return null;
    return {
      time,
      mode: danmakuModeFromDplayer(type),
      color: Number.isFinite(color) && color > 0 ? color & 0xffffff : 0xffffff,
      text: decodeDanmakuText(text),
    };
  }
  if (!row || typeof row !== "object") return null;
  const rec = row as Record<string, unknown>;
  const time = Number(rec.time ?? rec.t ?? rec.stime);
  const text = String(rec.text ?? rec.m ?? rec.msg ?? "");
  if (!Number.isFinite(time) || !text) return null;
  const colorRaw = rec.color ?? rec.c ?? 0xffffff;
  const color =
    typeof colorRaw === "string" && colorRaw.startsWith("#")
      ? Number.parseInt(colorRaw.slice(1), 16)
      : Number(colorRaw);
  const modeRaw = rec.mode ?? rec.type ?? rec.position;
  let mode: DanmakuMode = "scroll";
  if (modeRaw === "top" || modeRaw === 1 || modeRaw === 5) mode = "top";
  else if (modeRaw === "bottom" || modeRaw === 2 || modeRaw === 4) mode = "bottom";
  else if (typeof modeRaw === "number") mode = danmakuModeFromBilibili(modeRaw);
  return {
    time,
    mode,
    color: Number.isFinite(color) && color > 0 ? color & 0xffffff : 0xffffff,
    text: decodeDanmakuText(text),
  };
}

export function parseDanmakuJson(source: string): DanmakuItem[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(source);
  } catch {
    return [];
  }
  const rows = Array.isArray(parsed)
    ? parsed
    : parsed && typeof parsed === "object"
      ? ((parsed as { data?: unknown; comments?: unknown; danmaku?: unknown }).data ??
        (parsed as { comments?: unknown }).comments ??
        (parsed as { danmaku?: unknown }).danmaku)
      : null;
  if (!Array.isArray(rows)) return [];
  const items: DanmakuItem[] = [];
  for (const row of rows) {
    if (items.length >= MAX_ITEMS) break;
    const item = parseDplayerRow(row);
    if (item) items.push(item);
  }
  items.sort((a, b) => a.time - b.time);
  return items;
}

export function parseDanmakuSource(source: string, hint = ""): DanmakuItem[] {
  const trimmed = source.trimStart();
  const lower = hint.toLowerCase();
  if (lower.includes("json") || trimmed.startsWith("[") || trimmed.startsWith("{")) {
    const json = parseDanmakuJson(source);
    if (json.length > 0 || trimmed.startsWith("[") || trimmed.startsWith("{")) return json;
  }
  return parseBilibiliXml(source);
}

export function danmakuColorCss(color: number): string {
  return `#${(color & 0xffffff).toString(16).padStart(6, "0")}`;
}
