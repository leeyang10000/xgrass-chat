import { ClaimedKey, nodeKeySortRank } from './models';

export type AccountDeviceDecision =
  | { kind: 'connect'; key: ClaimedKey }
  | { kind: 'history-missing'; harnessId: string }
  | { kind: 'zero-devices' }
  | { kind: 'multiple-devices'; keys: ClaimedKey[] };

/**
 * Pure account-device selection used after login/restore. Port of
 * android/.../AccountDeviceSelector.kt: collapse multiple claimed keys for the
 * same harness_id by node key rank, and treat saved history as exact.
 */
export function dedupeClaimedKeys(keys: ClaimedKey[]): ClaimedKey[] {
  const byHarness = new Map<string, ClaimedKey>();
  for (const key of keys) {
    const id = key.harnessId.trim();
    if (!id) continue;
    const existing = byHarness.get(id);
    if (!existing || nodeKeySortRank(key) < nodeKeySortRank(existing)) {
      byHarness.set(id, key);
    }
  }
  return Array.from(byHarness.values());
}

export function decideAccountDevice(
  keys: ClaimedKey[],
  lastDeviceId: string | null | undefined,
): AccountDeviceDecision {
  const history = (lastDeviceId ?? '').trim();
  if (history) {
    const match = keys.find(key => key.harnessId.trim() === history);
    return match
      ? { kind: 'connect', key: match }
      : { kind: 'history-missing', harnessId: history };
  }
  const unique = dedupeClaimedKeys(keys);
  if (unique.length === 0) return { kind: 'zero-devices' };
  if (unique.length === 1) return { kind: 'connect', key: unique[0] };
  return { kind: 'multiple-devices', keys: unique };
}

export interface ConnectionAttemptGate {
  sequence: number;
  current: number;
}

export function createAttemptGate(): ConnectionAttemptGate {
  return { sequence: 0, current: 0 };
}

export function beginAttempt(gate: ConnectionAttemptGate): number {
  gate.sequence += 1;
  gate.current = gate.sequence;
  return gate.current;
}

export function invalidateAttempts(gate: ConnectionAttemptGate) {
  gate.sequence += 1;
  gate.current = gate.sequence;
}

export function isAttemptCurrent(gate: ConnectionAttemptGate, attempt: number): boolean {
  return attempt !== 0 && gate.current === attempt;
}

export function lastDeviceMapKey(serverUrl: string, userId: string): string {
  return `${encodeURIComponent(serverUrl)}|${encodeURIComponent(userId)}`;
}

export function parseLastDeviceMap(raw: string | null | undefined): Record<string, string> {
  if (!raw) return {};
  try {
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {};
    const out: Record<string, string> = {};
    for (const [key, value] of Object.entries(parsed)) {
      if (typeof value === 'string' && value.trim()) out[key] = value.trim();
    }
    return out;
  } catch {
    return {};
  }
}

export function withLastDevice(
  raw: string | null | undefined,
  serverUrl: string,
  userId: string,
  harnessId: string,
): string {
  const next = { ...parseLastDeviceMap(raw) };
  const key = lastDeviceMapKey(serverUrl, userId);
  if (harnessId.trim()) next[key] = harnessId.trim();
  else delete next[key];
  return JSON.stringify(next);
}
