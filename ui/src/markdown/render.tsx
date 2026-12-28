/**
 * Direct mdast→React markdown renderer. Replaces the react-markdown /
 * remark-rehype pipeline with one switch over parsed nodes so streaming can
 * cache frozen blocks as React elements.
 *
 * External links reject executable and embedded-document protocols; the
 * Markdown host opens `http(s)` in the system browser. Images accept absolute
 * HTTP(S) plus absolute local image paths served through the attachment
 * route; raw HTML renders as literal text (no HTML enters the DOM). KaTeX
 * runs without trusted commands.
 */

import { Fragment, createElement } from "react";
import type { Key, ReactNode } from "react";
import clsx from "clsx";
import type * as Md from "mdast";
import { normalizeUri } from "micromark-util-sanitize-uri";
import { imageSrc, localImagePathFor } from "./image-src";
import { useAttachmentUrl } from "../lib/useAttachmentUrl";
import { FenceCodeBlock, FenceMathBlock } from "./FenceBlocks";
import { renderTexToReact } from "./katex";
import type {} from "./math";
import type { PositionedBlock } from "./incremental";
import {
  citationIndices,
  citationNumberIndices,
  splitCitationText,
} from "../citations";
import type { Citation } from "../types";
import { CitationChip } from "../components/CitationChip";
import { TaskMention } from "../components/TaskMention";
import {
  splitTaskMentions,
  type TaskMentionRef,
} from "../lib/taskMentions";
import css from "./MarkdownText.module.css";

/** Copy-button labels forwarded to fence code blocks. */
export interface MarkdownCodeLabels {
  /** Code-block banner title when the fence has no language. */
  codeLabel: string;
  /** Copy-button idle label. */
  copyLabel: string;
  /** Copy-button label during the post-copy confirmation window. */
  copiedLabel: string;
  /** HTML preview-button label, shown on `html`/`htm` fences. */
  previewLabel: string;
  /** Wrap-toggle label while wrapping is on. */
  wrapLabel: string;
  /** Wrap-toggle label while wrapping is off. */
  unwrapLabel: string;
  /** Collapse-button label while the block is expanded. */
  collapseLabel: string;
  /** Expand-button label while the block is collapsed. */
  expandLabel: string;
}

/** Localized chrome for a Markdown document. */
export interface MarkdownLabels {
  code: MarkdownCodeLabels;
  footnotes: string;
}

function sanitizeUrl(url: string): string {
  if (/^(?:[\\/]|\.{1,2}[\\/]|[a-z]:[\\/])/i.test(url)) return "";
  try {
    switch (new URL(url).protocol) {
      case "javascript:":
      case "vbscript:":
      case "data:":
      case "blob:":
        return "";
      default:
        return url;
    }
  } catch {
    // Relative and otherwise unparsable destinations are disallowed alongside
    // disallowed protocols; new URL() has no other failure mode for strings.
    return "";
  }
}

/** Link/image reference targets collected from a document (first definition per identifier wins, as in CommonMark). */
export interface ReferenceTargets {
  /** Link/image definitions keyed by upper-cased identifier. */
  definitions: Map<string, Md.Definition>;
  /** Footnote definitions keyed by upper-cased identifier. */
  footnotes: Map<string, Md.FootnoteDefinition>;
}

/**
 * Create an empty {@link ReferenceTargets}.
 * @returns Fresh empty maps.
 */
export function createReferenceTargets(): ReferenceTargets {
  return { definitions: new Map(), footnotes: new Map() };
}

/**
 * Record every definition and footnote definition under `nodes` into
 * `targets`, depth-first, keeping the first definition per identifier.
 */
export function collectReferenceTargets(
  nodes: readonly Md.RootContent[],
  targets: ReferenceTargets,
): void {
  for (const node of nodes) {
    if (node.type === "definition") {
      const id = node.identifier.toUpperCase();
      if (!targets.definitions.has(id)) targets.definitions.set(id, node);
    } else if (node.type === "footnoteDefinition") {
      const id = node.identifier.toUpperCase();
      if (!targets.footnotes.has(id)) targets.footnotes.set(id, node);
    }
    if ("children" in node) collectReferenceTargets(node.children, targets);
  }
}

/**
 * One render pass's state: immutable options and targets plus the footnote
 * numbering accumulated in document order while references render.
 */
export interface MarkdownRenderContext {
  /** Streaming arm: fences highlight incrementally as they grow; TeX stays literal until the settled pass. */
  readonly streaming: boolean;
  /** Localized fence copy-button labels. */
  readonly labels: MarkdownLabels;
  /** Inside a blockquote's children: tables there always fill the quote's width. */
  readonly inBlockquote?: boolean;
  /** Raw HTML renders nothing instead of literal text. */
  readonly omitHtml: boolean;
  /** Inside an anchor's children: interactive mentions must not nest there. */
  readonly inLink?: boolean;
  /** Web sources this turn can cite from `cite:n` links. */
  readonly citations?: readonly Citation[];
  /** Dispatched tasks this turn can highlight as `任务 #13 · name`. */
  readonly tasks?: readonly TaskMentionRef[];
  /** Reference targets visible to this pass. */
  readonly targets: ReferenceTargets;
  /** Footnote identifiers in first-reference order; a footnote's number is its 1-based index here. */
  readonly footnoteOrder: string[];
  /** References rendered per identifier; drives the section's back-reference count. */
  readonly footnoteCounts: Map<string, number>;
}

/**
 * Render top-level blocks. Nodes that render nothing (definitions, unmapped
 * types) are dropped rather than kept as null placeholders.
 */
export function renderBlocks(
  blocks: readonly PositionedBlock[],
  context: MarkdownRenderContext,
): ReactNode[] {
  return blocks
    .map((block) => renderNode(block.node, block.key, context))
    .filter((element) => element !== null);
}

/**
 * Interleave the newline text nodes the replaced pipeline emitted between
 * block-level children.
 */
export function wrapBlockChildren(elements: readonly ReactNode[], edges: boolean): ReactNode[] {
  const wrapped: ReactNode[] = [];
  for (const element of elements) {
    if (edges || wrapped.length > 0) wrapped.push("\n");
    wrapped.push(element);
  }
  if (edges && elements.length > 0) wrapped.push("\n");
  return wrapped;
}

/**
 * A block child rendered for a parent that must tell paragraphs apart from
 * other blocks.
 */
type BlockEntry = { paragraph: ReactNode[] } | { element: ReactNode };

/** Render container children into {@link BlockEntry} values, dropping empty renders. */
function renderBlockEntries(
  blocks: readonly Md.RootContent[],
  context: MarkdownRenderContext,
): BlockEntry[] {
  const entries: BlockEntry[] = [];
  for (const [index, block] of blocks.entries()) {
    if (block.type === "paragraph") {
      entries.push({ paragraph: renderChildren(block.children, context) });
    } else {
      const element = renderNode(block, index, context);
      if (element !== null) entries.push({ element });
    }
  }
  return entries;
}

function renderChildren(
  nodes: readonly Md.RootContent[],
  context: MarkdownRenderContext,
): ReactNode[] {
  return nodes.map((node, index) => renderNode(node, index, context));
}

function renderNode(node: Md.RootContent, key: Key, context: MarkdownRenderContext): ReactNode {
  switch (node.type) {
    case "text":
      return renderInlineText(node.value, key, context);
    case "paragraph":
      return <p key={key}>{renderChildren(node.children, context)}</p>;
    case "heading":
      return createElement(`h${node.depth}`, { key }, ...renderChildren(node.children, context));
    case "blockquote":
      return (
        <blockquote key={key}>
          {wrapBlockChildren(
            renderChildren(node.children, { ...context, inBlockquote: true }).filter(
              (child) => child !== null,
            ),
            true,
          )}
        </blockquote>
      );
    case "thematicBreak":
      return <hr key={key} />;
    case "break":
      return (
        <Fragment key={key}>
          <br />
          {"\n"}
        </Fragment>
      );
    case "strong":
      return <strong key={key}>{renderChildren(node.children, context)}</strong>;
    case "emphasis":
      return <em key={key}>{renderChildren(node.children, context)}</em>;
    case "delete":
      return <del key={key}>{renderChildren(node.children, context)}</del>;
    case "inlineCode": {
      // Parity with mdast-util-to-hast: inline code renders line endings as spaces.
      const value = node.value.replace(/\r?\n|\r/g, " ");
      // An inline-code token that is entirely an absolute HTTP(S) URL keeps
      // its code chrome and gains the same safe external anchor as a link.
      const href = inlineCodeHttpUrl(value);
      if (href !== undefined) return <code key={key}>{renderSafeLink(href, [value], "link")}</code>;
      return <code key={key}>{value}</code>;
    }
    case "html":
      return context.omitHtml ? null : node.value;
    case "code":
      return renderCode(node, key, context);
    case "math":
      return <Fragment key={key}>{renderTexToReact(node.value, true)}</Fragment>;
    case "inlineMath":
      return <Fragment key={key}>{renderTexToReact(node.value, false)}</Fragment>;
    case "list":
      return renderList(node, key, context);
    case "listItem":
      return renderListItem(node, listItemLoose(node), key, context);
    case "table":
      return renderTable(node, key, context);
    case "link":
      return renderAnchor(
        node.url,
        renderChildren(node.children, { ...context, inLink: true }),
        key,
        context,
        !anchorWrapsOnlyImages(node.children),
      );
    case "linkReference":
      return renderLinkReference(node, key, context);
    case "image":
      return renderImage(node.url, node.alt ?? "", key);
    case "imageReference":
      return renderImageReference(node, key, context);
    case "footnoteReference":
      return renderFootnoteReference(node, key, context);
    case "definition":
    case "footnoteDefinition":
      return null;
    default:
      return null;
  }
}

function renderCode(node: Md.Code, key: Key, context: MarkdownRenderContext): ReactNode {
  const language = node.lang ?? undefined;
  if (node.value === "") {
    return (
      <pre key={key}>
        <code className={language === undefined ? undefined : `language-${language}`} />
      </pre>
    );
  }
  const lang = language === undefined ? undefined : /^[\w-]+/.exec(language)?.[0];
  if (lang === undefined) {
    return (
      <FenceCodeBlock key={key} code={node.value} streaming={context.streaming} labels={context.labels.code} />
    );
  }
  if (!context.streaming && lang.toLowerCase() === "math") {
    return <FenceMathBlock key={key} code={node.value} />;
  }
  return (
    <FenceCodeBlock
      key={key}
      lang={lang}
      code={node.value}
      streaming={context.streaming}
      labels={context.labels.code}
    />
  );
}

/** A list is loose when it or any of its items is spread; every item then keeps its paragraphs. */
function listLoose(list: Md.List): boolean {
  return (list.spread ?? false) || list.children.some(listItemLoose);
}

function listItemLoose(item: Md.ListItem): boolean {
  return item.spread ?? item.children.length > 1;
}

function renderList(node: Md.List, key: Key, context: MarkdownRenderContext): ReactNode {
  const loose = listLoose(node);
  const properties: { start?: number; className?: string } = {};
  if (typeof node.start === "number" && node.start !== 1) properties.start = node.start;
  if (node.children.some((item) => typeof item.checked === "boolean")) {
    properties.className = "contains-task-list";
  }
  return createElement(
    node.ordered === true ? "ol" : "ul",
    { key, ...properties },
    ...node.children.map((item, index) => renderListItem(item, loose, index, context)),
  );
}

function renderListItem(
  item: Md.ListItem,
  loose: boolean,
  key: Key,
  context: MarkdownRenderContext,
): ReactNode {
  const entries = renderBlockEntries(item.children, context);
  const task = typeof item.checked === "boolean";
  if (task) {
    const checkbox = (
      <input key="task-checkbox" type="checkbox" checked={item.checked === true} disabled />
    );
    const head = entries[0];
    if (head !== undefined && "paragraph" in head) {
      head.paragraph = head.paragraph.length > 0 ? [checkbox, " ", ...head.paragraph] : [checkbox];
    } else {
      entries.unshift({ paragraph: [checkbox] });
    }
  }
  const parts: ReactNode[] = [];
  for (const [index, entry] of entries.entries()) {
    const isParagraph = "paragraph" in entry;
    if (loose || index !== 0 || !isParagraph) parts.push("\n");
    if (!isParagraph) parts.push(entry.element);
    else if (loose) parts.push(<p key={`p-${index}`}>{entry.paragraph}</p>);
    else parts.push(<Fragment key={`p-${index}`}>{entry.paragraph}</Fragment>);
  }
  const tail = entries[entries.length - 1];
  if (tail !== undefined && (loose || !("paragraph" in tail))) parts.push("\n");
  return (
    <li key={key} className={task ? "task-list-item" : undefined}>
      {parts}
    </li>
  );
}

function renderTable(node: Md.Table, key: Key, context: MarkdownRenderContext): ReactNode {
  const align = node.align ?? null;
  const [headRow, ...bodyRows] = node.children;
  const columns = align === null ? (headRow?.children.length ?? 0) : align.length;
  const wide = columns >= 4 && context.inBlockquote !== true;
  return (
    <div
      key={key}
      className={clsx(css.tableScroll, wide ? "md-table-wide" : css.tableFill)}
      tabIndex={wide ? 0 : undefined}
    >
      <table>
        {headRow !== undefined && <thead>{renderTableRow(headRow, "th", align, 0, context)}</thead>}
        {bodyRows.length > 0 && (
          <tbody>
            {bodyRows.map((row, index) => renderTableRow(row, "td", align, index + 1, context))}
          </tbody>
        )}
      </table>
    </div>
  );
}

function renderTableRow(
  row: Md.TableRow,
  cellTag: "th" | "td",
  align: readonly Md.AlignType[] | null,
  key: Key,
  context: MarkdownRenderContext,
): ReactNode {
  const length = align === null ? row.children.length : align.length;
  const cells: ReactNode[] = [];
  for (let index = 0; index < length; index++) {
    const cell = row.children[index];
    const alignValue = align?.[index];
    cells.push(
      createElement(
        cellTag,
        { key: index, style: alignValue == null ? undefined : { textAlign: alignValue } },
        ...(cell === undefined ? [] : renderChildren(cell.children, context)),
      ),
    );
  }
  return <tr key={key}>{cells}</tr>;
}

function anchorWrapsOnlyImages(children: Md.PhrasingContent[]): boolean {
  return (
    children.length > 0 &&
    children.every((child) => child.type === "image" || child.type === "imageReference")
  );
}

/** Anchor over a safe absolute href. */
function renderSafeLink(href: string, children: ReactNode[], key: Key, glyph = false): ReactNode {
  const safeHref = sanitizeUrl(href);
  if (safeHref === "") return <Fragment key={key}>{children}</Fragment>;
  return (
    <a
      key={key}
      href={safeHref}
      target="_blank"
      rel="noreferrer noopener"
      onClick={(event) => {
        if (!/^https?:\/\//i.test(safeHref)) return;
        event.preventDefault();
      }}
    >
      {children}
    </a>
  );
}

function renderInlineText(
  value: string,
  key: Key,
  context: MarkdownRenderContext,
): ReactNode {
  const tasks = context.inLink ? undefined : context.tasks;
  const taskParts =
    tasks && tasks.length > 0 ? splitTaskMentions(value, tasks) : null;
  if (!taskParts || (taskParts.length === 1 && taskParts[0].kind === "text")) {
    return renderCitedText(value, key, context);
  }
  return (
    <Fragment key={key}>
      {taskParts.map((part, index) =>
        part.kind === "task" ? (
          <TaskMention key={`task-${index}`} task={part.task} />
        ) : (
          renderCitedText(part.value, `text-${index}`, context)
        ),
      )}
    </Fragment>
  );
}

function renderCitedText(
  value: string,
  key: Key,
  context: MarkdownRenderContext,
): ReactNode {
  const citations = context.citations;
  if (citations === undefined || citations.length === 0) return value;
  const parts = splitCitationText(value, citations);
  if (parts.length === 1 && parts[0].kind === "text") return value;
  return (
    <Fragment key={key}>
      {parts.map((part, index) =>
        part.kind === "text" ? (
          <Fragment key={`text-${index}`}>{part.value}</Fragment>
        ) : (
          <Fragment key={`cite-${index}`}>
            {part.label}
            <CitationChip indices={part.indices} citations={citations} />
          </Fragment>
        ),
      )}
    </Fragment>
  );
}

function renderAnchor(
  url: string,
  children: ReactNode[],
  key: Key,
  context: MarkdownRenderContext,
  glyph = true,
): ReactNode {
  const indices = citationIndices(url);
  if (indices !== null) {
    const citations = context.citations;
    if (citations === undefined || citations.length === 0) {
      return <Fragment key={key}>{children}</Fragment>;
    }
    return (
      <Fragment key={key}>
        {children}
        <CitationChip indices={indices} citations={citations} />
      </Fragment>
    );
  }
  return renderSafeLink(normalizeUri(url), children, key, glyph);
}

/**
 * The complete inline-code value when it is exactly an absolute HTTP(S) URL
 * (no surrounding whitespace); anything else stays inert code.
 */
function inlineCodeHttpUrl(value: string): string | undefined {
  if (value.trim() !== value) return undefined;
  try {
    const protocol = new URL(value).protocol;
    return protocol === "http:" || protocol === "https:" ? value : undefined;
  } catch {
    return undefined;
  }
}

function MarkdownImage({ url, alt }: { url: string; alt: string }) {
  const localPath = localImagePathFor(url);
  const src = imageSrc(url);
  const localUrl = useAttachmentUrl(localPath);
  if (src === undefined) {
    return <span className={css.imageAlt}>{alt}</span>;
  }
  if (localPath !== undefined) {
    if (!localUrl) {
      return <span className={css.imageAlt}>{alt}</span>;
    }
    return (
      <img
        className={css.image}
        src={localUrl}
        alt={alt}
        loading="lazy"
        decoding="async"
        referrerPolicy="no-referrer"
      />
    );
  }
  return (
    <img
      className={css.image}
      src={src}
      alt={alt}
      loading="lazy"
      decoding="async"
      referrerPolicy="no-referrer"
    />
  );
}

function renderImage(url: string, alt: string, key: Key): ReactNode {
  const src = imageSrc(url);
  if (src === undefined) return <span key={key} className={css.imageAlt}>{alt}</span>;
  return <MarkdownImage key={key} url={url} alt={alt} />;
}

/** The bracketed source text a reference reverts to when its definition is missing. */
function referenceSuffix(node: Md.LinkReference | Md.ImageReference): string {
  if (node.referenceType === "collapsed") return "][]";
  if (node.referenceType === "full") return `][${node.label ?? node.identifier}]`;
  return "]";
}

function renderLinkReference(
  node: Md.LinkReference,
  key: Key,
  context: MarkdownRenderContext,
): ReactNode {
  const definition = context.targets.definitions.get(node.identifier.toUpperCase());
  if (definition === undefined) {
    const indices = citationNumberIndices(node.identifier);
    const citations = context.citations;
    if (indices !== null && citations !== undefined && citations.length > 0) {
      // Only the numbers in this turn's catalogue become chips, so an unrelated
      // `[1]` footnote or `arr[1]` stays literal.
      const known = indices.filter((index) =>
        citations.some((citation) => citation.index === index),
      );
      if (known.length > 0) {
        // `[1]` / `[1,3]` show the chip alone; `[CoinGecko][1]` keeps its label.
        const label =
          node.referenceType === "full" ? renderChildren(node.children, context) : null;
        return (
          <Fragment key={key}>
            {label}
            <CitationChip indices={known} citations={citations} />
          </Fragment>
        );
      }
    }
    return (
      <Fragment key={key}>
        {"["}
        {renderChildren(node.children, context)}
        {referenceSuffix(node)}
      </Fragment>
    );
  }
  const rendered = renderChildren(node.children, { ...context, inLink: true });
  return renderAnchor(definition.url, rendered, key, context, !anchorWrapsOnlyImages(node.children));
}

function renderImageReference(
  node: Md.ImageReference,
  key: Key,
  context: MarkdownRenderContext,
): ReactNode {
  const definition = context.targets.definitions.get(node.identifier.toUpperCase());
  if (definition === undefined) return `![${node.alt ?? ""}${referenceSuffix(node)}`;
  return renderImage(definition.url, node.alt ?? "", key);
}

function renderFootnoteReference(
  node: Md.FootnoteReference,
  key: Key,
  context: MarkdownRenderContext,
): ReactNode {
  const id = node.identifier.toUpperCase();
  const seen = context.footnoteCounts.get(id);
  if (seen === undefined) context.footnoteOrder.push(id);
  context.footnoteCounts.set(id, (seen ?? 0) + 1);
  return <sup key={key}>{String(context.footnoteOrder.indexOf(id) + 1)}</sup>;
}

/**
 * Render the trailing footnote section for every footnote referenced during
 * the pass, in first-reference order, with one plain-text back-reference
 * marker per rendered reference.
 */
export function renderFootnoteSection(context: MarkdownRenderContext): ReactNode | null {
  const items: ReactNode[] = [];
  for (const id of context.footnoteOrder) {
    const definition = context.targets.footnotes.get(id);
    if (definition === undefined) continue;
    const count = context.footnoteCounts.get(id) ?? 0;
    const backrefs: ReactNode[] = [];
    for (let reference = 1; reference <= count; reference++) {
      if (backrefs.length > 0) backrefs.push(" ");
      backrefs.push("↩");
      if (reference > 1) backrefs.push(<sup key={`re-${reference}`}>{String(reference)}</sup>);
    }
    const entries = renderBlockEntries(definition.children, context);
    const tail = entries[entries.length - 1];
    const body: ReactNode[] = entries.map((entry, index) =>
      "paragraph" in entry ? (
        <p key={`p-${index}`}>
          {entry.paragraph}
          {entry === tail && (
            <>
              {" "}
              {backrefs}
            </>
          )}
        </p>
      ) : (
        entry.element
      ),
    );
    if (tail === undefined || !("paragraph" in tail)) body.push(...backrefs);
    items.push(
      <li key={id} id={`user-content-fn-${normalizeUri(id.toLowerCase())}`}>
        {wrapBlockChildren(body, true)}
      </li>,
    );
  }
  if (items.length === 0) return null;
  return (
    <section key="footnotes" data-footnotes className="footnotes">
      <h2 id="footnote-label" className="sr-only">
        {context.labels.footnotes}
      </h2>
      <ol>{items}</ol>
    </section>
  );
}
