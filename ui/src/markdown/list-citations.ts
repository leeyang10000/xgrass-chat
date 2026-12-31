import type * as Md from "mdast";
import { fromMarkdown } from "mdast-util-from-markdown";
import { gfmFromMarkdown } from "mdast-util-gfm";
import { gfm } from "micromark-extension-gfm";
import type { Citation } from "../types";

/**
 * Citation resolution for one rendered answer. Legacy unscoped markers resolve
 * only when that number has one unambiguous source in this answer.
 */
export interface CitationResolver {
  readonly citations: readonly Citation[];
  resolveTask(taskId: number, index: number): number | null;
  resolveLegacy(index: number): number | null;
}

export interface ScopedCitationRef {
  taskId?: number;
  index: number;
}

export interface ParsedCitationHref {
  refs: ScopedCitationRef[];
}

function parsePositiveInt(value: string): number | null {
  if (!/^[1-9]\d*$/.test(value)) return null;
  const number = Number(value);
  return Number.isSafeInteger(number) ? number : null;
}

function parsePositiveList(value: string): number[] | null {
  const parts = value.split(",").map((part) => part.trim());
  if (parts.length === 0) return null;
  const numbers: number[] = [];
  for (const part of parts) {
    const number = parsePositiveInt(part);
    if (number === null) return null;
    if (!numbers.includes(number)) numbers.push(number);
  }
  return numbers;
}

/** True for any `cite:` protocol link, including malformed partial markers. */
export function isCitationUrl(url: string | undefined): boolean {
  return Boolean(url && /^\s*cite:/i.test(url));
}

/**
 * Parse task-scoped `cite:t17:1,3;t24:1` and legacy `cite:1,3` destinations.
 * Only positive integers are accepted.
 */
export function parseCitationHref(url: string | undefined): ParsedCitationHref | null {
  if (!url) return null;
  const match = /^\s*cite:(.*)$/i.exec(url);
  if (!match) return null;
  const body = match[1].trim();
  if (!body) return null;
  const refs: ScopedCitationRef[] = [];
  if (body.includes(";") || body.includes(":")) {
    const groups = body.split(";");
    for (const rawGroup of groups) {
      const group = rawGroup.trim();
      const scoped = /^t([1-9]\d*):(.+)$/i.exec(group);
      if (!scoped) return null;
      const taskId = parsePositiveInt(scoped[1]);
      const indices = parsePositiveList(scoped[2]);
      if (taskId === null || indices === null) return null;
      for (const index of indices) refs.push({ taskId, index });
    }
  } else {
    const indices = parsePositiveList(body);
    if (indices === null) return null;
    for (const index of indices) refs.push({ index });
  }
  return refs.length > 0 ? { refs } : null;
}

/** Resolve one parsed marker into unique display numbers, in source order. */
export function resolveCitationRefs(
  refs: readonly ScopedCitationRef[],
  resolver: CitationResolver,
): number[] {
  const numbers: number[] = [];
  for (const ref of refs) {
    const display =
      ref.taskId === undefined
        ? resolver.resolveLegacy(ref.index)
        : resolver.resolveTask(ref.taskId, ref.index);
    if (display !== null && display > 0 && !numbers.includes(display)) {
      numbers.push(display);
    }
  }
  return numbers;
}

export interface LegacyTextMatch {
  start: number;
  end: number;
  replacement: string;
  numbers: number[];
}

export interface LegacyTextScan {
  text: string;
  numbers: number[];
  matches: LegacyTextMatch[];
}

function scanLegacyText(
  value: string,
  resolveLegacy: (index: number) => number | null,
  raw = false,
): LegacyTextScan {
  const matches: LegacyTextMatch[] = [];
  let text = "";
  let cursor = 0;
  let index = 0;

  const resolved = (numbers: number[]) => {
    const found: number[] = [];
    for (const number of numbers) {
      const display = resolveLegacy(number);
      if (display !== null && display > 0 && !found.includes(display)) {
        found.push(display);
      }
    }
    return found;
  };

  while (index < value.length) {
    if (value[index] !== "[") {
      index += 1;
      continue;
    }
    if (raw && index > 0 && value[index - 1] === "\\") {
      index += 1;
      continue;
    }
    const close = value.indexOf("]", index + 1);
    if (close === -1) break;
    const inner = value.slice(index + 1, close);
    if (!inner || inner.includes("[") || inner.includes("]\n") || inner.includes("\n")) {
      index += 1;
      continue;
    }
    const bareIndices = parsePositiveList(inner);
    if (bareIndices !== null) {
      const before = index > 0 ? value[index - 1] : "";
      const after = value.slice(close + 1);
      if (/[A-Za-z0-9_]/.test(before) || after.startsWith("(")) {
        index += 1;
        continue;
      }
      const numbers = resolved(bareIndices);
      if (numbers.length > 0) {
        const start = index;
        const end = close + 1;
        matches.push({ start, end, replacement: "", numbers });
        text += value.slice(cursor, start);
        cursor = end;
      }
      index = close + 1;
      continue;
    }
    // `[Site][1]` / `[CoinGecko][1,3]` full reference.
    if (value[close + 1] === "[") {
      const refClose = value.indexOf("]", close + 2);
      if (refClose !== -1) {
        const refInner = value.slice(close + 2, refClose);
        const refIndices = parsePositiveList(refInner);
        if (refIndices !== null) {
          const numbers = resolved(refIndices);
          if (numbers.length > 0) {
            const start = index;
            const end = refClose + 1;
            const replacement = inner;
            matches.push({ start, end, replacement, numbers });
            text += value.slice(cursor, start) + replacement;
            cursor = end;
            index = refClose + 1;
            continue;
          }
        }
      }
    }
    index = close + 1;
  }
  text += value.slice(cursor);
  const numbers: number[] = [];
  for (const match of matches) {
    for (const number of match.numbers) {
      if (!numbers.includes(number)) numbers.push(number);
    }
  }
  return { text, numbers, matches };
}

export function stripLegacyCitationText(
  value: string,
  resolveLegacy: (index: number) => number | null,
): { text: string; numbers: number[] } {
  const scanned = scanLegacyText(value, resolveLegacy);
  return { text: scanned.text, numbers: scanned.numbers };
}

export interface CitationProjection {
  blocks: Md.RootContent[];
  itemNumbers: WeakMap<Md.ListItem, number[]>;
  visible: number[];
}

export interface ProjectionOptions {
  hasDefinition?: (identifier: string) => boolean;
}

function parseLegacyLabel(value: string): number[] | null {
  return parsePositiveList(value.trim());
}

function hasNonWhitespace(text: string): boolean {
  return /\S/.test(text);
}

function plainTextOf(node: Md.Nodes): string {
  if (node.type === "text" || node.type === "inlineCode" || node.type === "inlineMath") {
    return node.value;
  }
  if (node.type === "break") return "\n";
  if (node.type === "image" || node.type === "imageReference") return node.alt ?? "";
  if ("children" in node) {
    return (node.children as unknown as Md.Nodes[])
      .map((child) => plainTextOf(child))
      .join("");
  }
  return "";
}

export function projectCitationBlocks(
  blocks: readonly Md.RootContent[],
  resolver: CitationResolver | undefined,
  options: ProjectionOptions = {},
): CitationProjection {
  if (!resolver) {
    return { blocks: [...blocks], itemNumbers: new WeakMap(), visible: [] };
  }
  const itemNumbers = new WeakMap<Md.ListItem, number[]>();
  const visible = new Set<number>();

  const collectInto =
    (sink: number[] | undefined) =>
    (numbers: number[]) => {
      if (!sink) return;
      for (const number of numbers) {
        if (!sink.includes(number)) sink.push(number);
      }
    };

  const resolveMarkers = (url: string): number[] => {
    const parsed = parseCitationHref(url);
    return parsed ? resolveCitationRefs(parsed.refs, resolver) : [];
  };

  const projectPhrasing = (
    nodes: readonly Md.PhrasingContent[],
    inLink: boolean,
    collect: ((numbers: number[]) => void) | undefined,
  ): Md.PhrasingContent[] => {
    const output: Md.PhrasingContent[] = [];
    for (const node of nodes) {
      switch (node.type) {
        case "text": {
          if (inLink) {
            output.push({ ...node });
            break;
          }
          const scanned = stripLegacyCitationText(node.value, (index) =>
            resolver.resolveLegacy(index),
          );
          if (scanned.numbers.length > 0) collect?.(scanned.numbers);
          if (scanned.text !== node.value) {
            if (scanned.text) output.push({ ...node, value: scanned.text });
          } else {
            output.push({ ...node });
          }
          break;
        }
        case "link": {
          if (isCitationUrl(node.url)) {
            const numbers = resolveMarkers(node.url);
            if (numbers.length > 0) collect?.(numbers);
            const label = projectPhrasing(node.children, true, undefined);
            // A legacy `[claim](cite:1,3)` keeps its claim text; the new
            // empty-label `[](cite:t17:1,3)` contributes no body text.
            output.push(...label);
          } else {
            output.push({
              ...node,
              children: projectPhrasing(node.children, true, undefined),
            });
          }
          break;
        }
        case "linkReference": {
          const defined = options.hasDefinition?.(node.identifier.toUpperCase()) ?? false;
          if (!defined && !inLink) {
            const referenceIndices = parseLegacyLabel(node.identifier);
            if (referenceIndices !== null) {
              const labelPlain = node.children.map(plainTextOf).join("");
              const labelNumeric = parseLegacyLabel(labelPlain);
              const resolvedNumbers: number[] = [];
              const addResolved = (indices: number[]) => {
                for (const index of indices) {
                  const display = resolver.resolveLegacy(index);
                  if (display !== null && display > 0 && !resolvedNumbers.includes(display)) {
                    resolvedNumbers.push(display);
                  }
                }
              };
              if (node.referenceType === "full" && labelNumeric === null) {
                addResolved(referenceIndices);
                if (resolvedNumbers.length > 0) {
                  collect?.(resolvedNumbers);
                  output.push(...projectPhrasing(node.children, true, undefined));
                  break;
                }
              } else {
                if (node.referenceType === "full") addResolved(labelNumeric ?? []);
                addResolved(referenceIndices);
                if (resolvedNumbers.length > 0) {
                  collect?.(resolvedNumbers);
                  break;
                }
              }
            }
          }
          output.push({
            ...node,
            children: projectPhrasing(node.children, true, undefined),
          });
          break;
        }
        case "emphasis":
        case "strong":
        case "delete": {
          output.push({
            ...node,
            children: projectPhrasing(node.children, inLink, collect),
          });
          break;
        }
        case "image":
        case "imageReference":
        case "break":
        case "inlineCode":
        case "inlineMath":
        case "footnoteReference":
        case "html":
          output.push({ ...node });
          break;
        default:
          output.push({ ...node });
          break;
      }
    }
    return output;
  };

  const projectParagraph = (
    node: Md.Paragraph | Md.Heading,
    collect: ((numbers: number[]) => void) | undefined,
  ): Md.Paragraph | Md.Heading => ({
    ...node,
    children: projectPhrasing(node.children, false, collect),
  });

  const projectNode = (node: Md.RootContent): Md.RootContent | null => {
    switch (node.type) {
      case "paragraph":
      case "heading":
        return projectParagraph(node, undefined);
      case "list": {
        const children: Md.ListItem[] = [];
        for (const item of node.children) {
          const projected = projectListItem(item);
          if (projected) children.push(projected);
        }
        return { ...node, children };
      }
      case "blockquote": {
        const children = node.children
          .map(projectNode)
          .filter((child): child is Md.RootContent => child !== null);
        return { ...node, children: children as Md.Blockquote["children"] };
      }
      case "table": {
        const children: Md.TableRow[] = node.children.map((row) => ({
          ...row,
          children: row.children.map((cell) => ({
            ...cell,
            children: projectPhrasing(cell.children, false, undefined),
          })),
        }));
        return { ...node, children };
      }
      case "definition":
      case "footnoteDefinition":
      case "code":
      case "math":
      case "thematicBreak":
      case "html":
      case "yaml":
        return { ...node } as Md.RootContent;
      default:
        return { ...node } as Md.RootContent;
    }
  };

  const projectListItem = (item: Md.ListItem): Md.ListItem | null => {
    const numbers: number[] = [];
    const collect = collectInto(numbers);
    const children: Md.RootContent[] = [];
    let hasBody = false;
    for (const child of item.children) {
      if (child.type === "paragraph") {
        const before = plainTextOf(child);
        const projected = projectParagraph(child, collect);
        const after = plainTextOf(projected as Md.Paragraph);
        if (hasNonWhitespace(after)) hasBody = true;
        // A paragraph that held only markers disappears instead of leaving an
        // empty line before the item's badge.
        if (hasNonWhitespace(before) && !hasNonWhitespace(after)) continue;
        children.push(projected);
      } else {
        const projected = projectNode(child);
        if (projected) children.push(projected);
      }
    }
    const unique = [...new Set(numbers)].sort((left, right) => left - right);
    const projectedItem: Md.ListItem = {
      ...item,
      children: children as Md.ListItem["children"],
    };
    if (unique.length > 0 && hasBody) {
      itemNumbers.set(projectedItem, unique);
      for (const number of unique) visible.add(number);
    }
    return projectedItem;
  };

  const projectedBlocks: Md.RootContent[] = [];
  for (const block of blocks) {
    const projected = projectNode(block);
    if (projected) projectedBlocks.push(projected);
  }
  return {
    blocks: projectedBlocks,
    itemNumbers,
    visible: [...visible].sort((left, right) => left - right),
  };
}

/** Numbers rendered as list badges for one parsed Markdown answer. */
export function visibleCitationNumbersInRoot(
  root: Md.Root,
  resolver: CitationResolver,
): number[] {
  return projectCitationBlocks(root.children, resolver).visible;
}

const stripGfmOptions = { singleTilde: false };

function parseForStrip(text: string): Md.Root {
  return fromMarkdown(text, {
    extensions: [gfm(stripGfmOptions)],
    mdastExtensions: [gfmFromMarkdown()],
  });
}

/** Ranges occupied by `$...$` / `$$...$$` remain TeX on copy. */
function mathRanges(text: string): Array<{ start: number; end: number }> {
  const ranges: Array<{ start: number; end: number }> = [];
  const pattern = /\$\$[\s\S]*?\$\$|\$[^$\n]+\$/g;
  let match: RegExpExecArray | null;
  while ((match = pattern.exec(text)) !== null) {
    ranges.push({ start: match.index, end: match.index + match[0].length });
  }
  return ranges;
}

interface SourceEdit {
  start: number;
  end: number;
  replacement: string;
}

/**
 * Strip citation protocols from Markdown source without touching code,
 * formulas, normal links, definitions, arrays or escaped prose. Used by copy
 * actions and selection copy; rendering uses {@link projectCitationBlocks}.
 */
export function stripCitationMarkdown(text: string): string {
  if (!text.includes("cite:") && !text.includes("[")) return text;
  const root = parseForStrip(text);
  const definitions = new Set<string>();
  for (const child of root.children) {
    if (child.type === "definition") definitions.add(child.identifier.toUpperCase());
  }
  const edits: SourceEdit[] = [];
  const identity = (index: number) => index;

  const add = (node: Md.Node, replacement: string) => {
    const start = node.position?.start.offset;
    const end = node.position?.end.offset;
    if (start === undefined || end === undefined || end <= start) return;
    edits.push({ start, end, replacement });
  };

  const childRange = (children: readonly Md.Node[]): string => {
    const first = children[0]?.position?.start.offset;
    const last = children[children.length - 1]?.position?.end.offset;
    if (first === undefined || last === undefined) return "";
    return text.slice(first, last);
  };

  const visit = (node: Md.Nodes, inLink = false) => {
    switch (node.type) {
      case "text": {
        if (inLink) return;
        const start = node.position?.start.offset;
        const end = node.position?.end.offset;
        if (start === undefined || end === undefined) return;
        const raw = text.slice(start, end);
        const source = raw === node.value ? node.value : raw;
        const scanned = scanLegacyText(source, identity, source === raw);
        const protectedRanges = mathRanges(raw);
        for (const match of scanned.matches) {
          if (
            protectedRanges.some(
              (range) => match.start >= range.start && match.start < range.end,
            )
          ) {
            continue;
          }
          edits.push({
            start: start + match.start,
            end: start + match.end,
            replacement: match.replacement,
          });
        }
        return;
      }
      case "link": {
        if (isCitationUrl(node.url)) {
          add(
            node,
            node.children.length > 0 ? childRange(node.children) : "",
          );
          return;
        }
        for (const child of node.children) visit(child, true);
        return;
      }
      case "linkReference": {
        const defined = definitions.has(node.identifier.toUpperCase());
        if (!defined) {
          const indices = parseLegacyLabel(node.identifier);
          if (indices !== null) {
            const labelPlain = node.children.map(plainTextOf).join("");
            const labelNumeric = parseLegacyLabel(labelPlain);
            if (node.referenceType === "full" && labelNumeric === null) {
              add(node, childRange(node.children));
            } else {
              add(node, "");
            }
            return;
          }
        }
        for (const child of node.children) visit(child, true);
        return;
      }
      case "inlineCode":
      case "code":
      case "math":
      case "inlineMath":
      case "html":
      case "definition":
      case "footnoteDefinition":
      case "footnoteReference":
      case "image":
      case "imageReference":
      case "break":
        return;
      default: {
        if ("children" in node) {
          for (const child of node.children as Md.Nodes[]) visit(child);
        }
      }
    }
  };
  visit(root);
  if (edits.length === 0) return text;
  edits.sort((left, right) => right.start - left.start || right.end - left.end);
  let output = text;
  let lastStart = Number.POSITIVE_INFINITY;
  for (const edit of edits) {
    if (edit.end > lastStart) continue;
    output = output.slice(0, edit.start) + edit.replacement + output.slice(edit.end);
    lastStart = edit.start;
  }
  return output;
}
