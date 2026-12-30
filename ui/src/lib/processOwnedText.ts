import type { TurnBlock } from "../types";

/** Last text block index, or -1 when the turn has no reply yet. */
export function lastTextBlockIndex(blocks: readonly TurnBlock[]): number {
  return blocks.reduce(
    (last, block, index) => (block.kind === "text" ? index : last),
    -1,
  );
}

/** True when a later process group still follows this block. */
export function hasProcessAfter(
  blocks: readonly TurnBlock[],
  index: number,
): boolean {
  for (let next = index + 1; next < blocks.length; next += 1) {
    if (blocks[next].kind === "process") return true;
  }
  return false;
}

/**
 * Text that ran between process groups belongs in the preceding group when
 * the policy hides non-final replies. The last text stays outside as the
 * answer only if no process follows it — a live turn that goes back to tools
 * must not paint that commentary as a reply.
 */
export function textsOwnedByProcess(
  blocks: readonly TurnBlock[],
  processIndex: number,
  foldNonFinal: boolean,
): number[] {
  if (!foldNonFinal) return [];
  const lastTextIndex = lastTextBlockIndex(blocks);
  const owned: number[] = [];
  for (let index = processIndex + 1; index < blocks.length; index += 1) {
    const block = blocks[index];
    if (block.kind === "process") break;
    if (block.kind !== "text") continue;
    if (index === lastTextIndex && !hasProcessAfter(blocks, index)) break;
    owned.push(index);
  }
  return owned;
}
