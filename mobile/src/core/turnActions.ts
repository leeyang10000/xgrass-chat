export interface TurnFooterTarget {
  entryId: string;
  /** Exact assistant text used by copy/share/full text. */
  text: string;
  durationMs: number;
  toolSteps: number;
  hasProcess: boolean;
}

/** Helper shape to avoid a circular import from chatDomain. */
export interface TurnFooterEntry {
  kind: string;
  id: string;
  text?: string;
  live?: boolean;
  taskReports?: unknown[];
  thinking?: string;
  tools?: Array<{ name: string }>;
  durationMs?: number;
}

/**
 * Derive the single trailing reply action row per turn. Port of TurnActions.kt:
 * - User/reminder starts a new turn; compaction breaks the current turn but
 *   does not carry it forward.
 * - The target is the last assistant entry with non-blank text and no task
 *   report payload.
 * - A turn containing a live assistant entry shows no actions.
 */
export function deriveTurnFooters(
  entries: TurnFooterEntry[],
): Record<string, TurnFooterTarget> {
  const targets: Record<string, TurnFooterTarget> = {};
  let turn: TurnFooterEntry[] = [];
  const flush = () => {
    if (!turn.length) return;
    const generating = turn.some(entry => entry.live);
    if (!generating) {
      const candidates = turn.filter(
        entry =>
          (entry.text ?? '').trim().length > 0 &&
          !(entry.taskReports && entry.taskReports.length > 0),
      );
      const candidate = candidates[candidates.length - 1];
      if (candidate) {
        const tools = candidate.tools ?? [];
        targets[candidate.id] = {
          entryId: candidate.id,
          text: candidate.text ?? '',
          durationMs: Math.max(0, candidate.durationMs ?? 0),
          toolSteps: tools.filter(tool => tool.name.trim() && tool.name !== 'job').length,
          hasProcess: Boolean((candidate.thinking ?? '').trim()) || tools.length > 0,
        };
      }
    }
    turn = [];
  };
  for (const entry of entries) {
    if (entry.kind === 'assistant') {
      turn.push(entry);
    } else if (entry.kind === 'user' || entry.kind === 'reminder') {
      flush();
      turn = [];
    } else if (entry.kind === 'compact') {
      flush();
    }
  }
  flush();
  return targets;
}

export function formatTurnDuration(ms: number, locale = 'zh'): string {
  if (ms <= 0) return '';
  const en = locale === 'en';
  if (ms < 1000) return en ? `${ms}ms` : `${ms} 毫秒`;
  if (ms < 60_000) {
    const seconds = ms / 1000;
    const text = (seconds >= 10 ? seconds.toFixed(0) : seconds.toFixed(1)).replace(/\.0$/, '');
    return en ? `${text}s` : `${text} 秒`;
  }
  const totalSeconds = Math.round(ms / 1000);
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return en ? `${minutes}m ${seconds}s` : `${minutes} 分 ${seconds} 秒`;
}

export function turnFootnoteLabel(
  durationMs: number,
  toolSteps: number,
  locale = 'zh',
): string {
  const parts: string[] = [];
  if (durationMs > 0) parts.push(formatTurnDuration(durationMs, locale));
  if (toolSteps > 0) {
    parts.push(locale === 'en' ? `${toolSteps} steps` : `${toolSteps} 步`);
  }
  return parts.join(' · ');
}
