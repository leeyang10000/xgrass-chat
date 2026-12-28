/** First non-empty line of a dispatch instruction. */
export function taskFirstLine(task: string): string {
  return (
    task
      .split(/\r?\n/)
      .map((line) => line.trim())
      .find(Boolean) ?? ""
  );
}

/**
 * Compact task-row label: `#id` plus the dispatch short title, else the first
 * line of the full instruction (legacy cards).
 */
export function taskRowTitle(
  taskId: number,
  task: string,
  shortTitle?: string | null,
): string {
  const label = (shortTitle ?? "").trim() || taskFirstLine(task);
  return label ? `#${taskId} ${label}` : `#${taskId}`;
}
