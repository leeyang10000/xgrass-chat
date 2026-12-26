export type JsonObject = Record<string, unknown>;
export type JsonArray = unknown[];

export function isObject(value: unknown): value is JsonObject {
  return Boolean(value) && typeof value === 'object' && !Array.isArray(value);
}

export function parseJson(text: string | null | undefined): unknown {
  if (!text) return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

export function parseJsonObject(text: string | null | undefined): JsonObject | null {
  const value = parseJson(text);
  return isObject(value) ? value : null;
}

export function str(obj: JsonObject | null | undefined, key: string, fallback = ''): string {
  if (!obj) return fallback;
  const value = obj[key];
  return typeof value === 'string' ? value : typeof value === 'number' ? String(value) : fallback;
}

export function strOrNull(obj: JsonObject | null | undefined, key: string): string | null {
  if (!obj) return null;
  const value = obj[key];
  return typeof value === 'string' ? value : null;
}

export function int(obj: JsonObject | null | undefined, key: string, fallback = 0): number {
  if (!obj) return fallback;
  const value = obj[key];
  if (typeof value === 'number' && Number.isFinite(value)) return Math.trunc(value);
  if (typeof value === 'string') {
    const parsed = Number.parseInt(value, 10);
    return Number.isFinite(parsed) ? parsed : fallback;
  }
  return fallback;
}

export function intOrNull(obj: JsonObject | null | undefined, key: string): number | null {
  if (!obj) return null;
  const value = obj[key];
  if (typeof value === 'number' && Number.isFinite(value)) return Math.trunc(value);
  if (typeof value === 'string' && /^-?\d+$/.test(value)) return Number.parseInt(value, 10);
  return null;
}

export function long(obj: JsonObject | null | undefined, key: string, fallback = 0): number {
  return int(obj, key, fallback);
}

export function longOrNull(obj: JsonObject | null | undefined, key: string): number | null {
  return intOrNull(obj, key);
}

export function bool(obj: JsonObject | null | undefined, key: string, fallback = false): boolean {
  if (!obj) return fallback;
  const value = obj[key];
  if (typeof value === 'boolean') return value;
  if (typeof value === 'string') return value.toLowerCase() === 'true';
  return fallback;
}

export function obj(objValue: JsonObject | null | undefined, key: string): JsonObject | null {
  if (!objValue) return null;
  const value = objValue[key];
  return isObject(value) ? value : null;
}

export function arr(objValue: JsonObject | null | undefined, key: string): JsonArray {
  if (!objValue) return [];
  const value = objValue[key];
  return Array.isArray(value) ? value : [];
}

export function objects(value: unknown): JsonObject[] {
  return Array.isArray(value) ? value.filter(isObject) : [];
}

export function objectArray(objValue: JsonObject | null | undefined, key: string): JsonObject[] {
  return objects(arr(objValue, key));
}

export function strings(objValue: JsonObject | null | undefined, key: string): string[] {
  return arr(objValue, key).filter((item): item is string => typeof item === 'string');
}

export function makeObject(entries: Record<string, unknown>): JsonObject {
  const out: JsonObject = {};
  for (const [key, value] of Object.entries(entries)) {
    if (value !== undefined) out[key] = value;
  }
  return out;
}

export function isJsonObject(value: unknown): value is JsonObject {
  return isObject(value);
}
