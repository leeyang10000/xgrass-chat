/**
 * Untrusted assistant-Markdown renderer over the direct mdast pipeline:
 * `parse.ts` grammars, the incremental streaming parser, and `render.tsx`.
 * While a message streams, all but the trailing two blocks freeze as cached
 * React elements and only the source tail behind them re-parses per chunk,
 * so per-chunk work tracks the tail size instead of the whole reply.
 */

import { memo, useMemo, useRef } from "react";
import type { ReactNode } from "react";
import clsx from "clsx";
import { fencePreviewName } from "../preview";
import { copyMarkdownSelection } from "./copy-tex";
import { sanitizeStreamingCitations } from "../citations";
import { transport } from "../transport";
import { IncrementalMarkdownParser } from "./incremental";
import { parseGfm, parseGfmWithMath } from "./parse";
import {
  collectReferenceTargets,
  createReferenceTargets,
  renderBlocks,
  renderFootnoteSection,
  wrapBlockChildren,
} from "./render";
import type {
  MarkdownLabels,
  MarkdownRenderContext,
  ReferenceTargets,
} from "./render";
import type { Citation } from "../types";
import type { CitationResolver } from "./list-citations";
import type { TaskMentionRef } from "../lib/taskMentions";
import "katex/dist/katex.min.css";
import "./tokens.css";
import css from "./MarkdownText.module.css";

export type { MarkdownCodeLabels, MarkdownLabels } from "./render";

/** One settled full render: parse with math, resolve references, append the footnote section. */
function renderSettled(
  text: string,
  labels: MarkdownLabels,
  omitHtml: boolean,
  citations: readonly Citation[] | undefined,
  citationResolver: CitationResolver | undefined,
  tasks: readonly TaskMentionRef[] | undefined,
): ReactNode[] {
  const root = parseGfmWithMath(text);
  const targets = createReferenceTargets();
  collectReferenceTargets(root.children, targets);
  const context: MarkdownRenderContext = {
    streaming: false,
    labels,
    omitHtml,
    citations,
    citationResolver,
    tasks,
    targets,
    footnoteOrder: [],
    footnoteCounts: new Map(),
  };
  const blocks = wrapBlockChildren(
    renderBlocks(
      root.children.map((node, index) => ({
        node,
        key: node.position?.start.offset ?? -(index + 1),
      })),
      context,
    ),
    false,
  );
  const section = renderFootnoteSection(context);
  return section === null ? blocks : [...blocks, "\n", section];
}

/**
 * Streaming render state for one growing message: the incremental parser,
 * the frozen blocks' cached elements, and the reference/footnote state their
 * rendering consumed.
 */
class StreamingRenderer {
  private readonly parser = new IncrementalMarkdownParser(parseGfm);
  private generation = -1;
  private frozenCount = 0;
  private frozenElements: ReactNode[] = [];
  private frozenTargets: ReferenceTargets = createReferenceTargets();
  private frozenFootnoteOrder: string[] = [];
  private frozenFootnoteCounts = new Map<string, number>();
  private lastText: string | null = null;
  private lastRendered: ReactNode[] = [];

  constructor(
    private readonly labels: MarkdownLabels,
    readonly omitHtml: boolean,
    readonly citations: readonly Citation[] | undefined,
    readonly citationResolver: CitationResolver | undefined,
    readonly tasks: readonly TaskMentionRef[] | undefined,
  ) {}

  /**
   * Render the current accumulated text. Idempotent per text value, so React
   * may re-execute the calling render freely.
   */
  render(text: string): ReactNode[] {
    const safe = sanitizeStreamingCitations(text, true);
    if (safe === this.lastText) return this.lastRendered;
    const { frozen, tail, generation } = this.parser.update(safe);
    if (generation !== this.generation) {
      this.generation = generation;
      this.frozenCount = 0;
      this.frozenElements = [];
      this.frozenTargets = createReferenceTargets();
      this.frozenFootnoteOrder = [];
      this.frozenFootnoteCounts = new Map();
    }
    const newlyFrozen = frozen.slice(this.frozenCount);
    collectReferenceTargets(
      newlyFrozen.map((block) => block.node),
      this.frozenTargets,
    );
    const frameTargets: ReferenceTargets = {
      definitions: new Map(this.frozenTargets.definitions),
      footnotes: new Map(this.frozenTargets.footnotes),
    };
    collectReferenceTargets(
      tail.map((block) => block.node),
      frameTargets,
    );
    if (newlyFrozen.length > 0) {
      const frozenContext: MarkdownRenderContext = {
        streaming: true,
        labels: this.labels,
        omitHtml: this.omitHtml,
        citations: this.citations,
        citationResolver: this.citationResolver,
        tasks: this.tasks,
        targets: frameTargets,
        footnoteOrder: this.frozenFootnoteOrder,
        footnoteCounts: this.frozenFootnoteCounts,
      };
      const batch = [...this.frozenElements];
      for (const element of renderBlocks(newlyFrozen, frozenContext)) {
        if (batch.length > 0) batch.push("\n");
        batch.push(element);
      }
      this.frozenElements = batch;
      this.frozenCount = frozen.length;
    }
    const tailContext: MarkdownRenderContext = {
      streaming: true,
      labels: this.labels,
      omitHtml: this.omitHtml,
      citations: this.citations,
      citationResolver: this.citationResolver,
      tasks: this.tasks,
      targets: frameTargets,
      footnoteOrder: [...this.frozenFootnoteOrder],
      footnoteCounts: new Map(this.frozenFootnoteCounts),
    };
    const children = [...this.frozenElements];
    for (const element of renderBlocks(tail, tailContext)) {
      if (children.length > 0) children.push("\n");
      children.push(element);
    }
    const section = renderFootnoteSection(tailContext);
    if (section !== null) children.push("\n", section);
    this.lastText = safe;
    this.lastRendered = children;
    return this.lastRendered;
  }
}

/**
 * Render untrusted assistant-authored Markdown as semantic React elements.
 * `streaming` parses incrementally across chunks and highlights fences as they
 * grow (each fence re-tokenizes only appended text; TeX stays literal until
 * the finalize swap so incomplete formulae never flash errors).
 */
export const MarkdownText = memo(function MarkdownText({
  text,
  streaming = false,
  labels,
  variant = "body",
  omitHtml = false,
  citations,
  citationResolver,
  tasks,
  onImageClick,
  onCodePreview,
  textInteractionSource = false,
}: {
  text: string;
  streaming?: boolean;
  labels: MarkdownLabels;
  variant?: "body" | "compact";
  omitHtml?: boolean;
  citations?: readonly Citation[];
  citationResolver?: CitationResolver;
  tasks?: readonly TaskMentionRef[];
  onImageClick?: (src: string, alt: string) => void;
  onCodePreview?: (name: string, content: string) => void;
  textInteractionSource?: boolean;
}) {
  const streamRef = useRef<StreamingRenderer | null>(null);
  const streamLabelsRef = useRef<MarkdownLabels>(labels);
  const streamCitationsRef = useRef<readonly Citation[] | undefined>(citations);
  const streamResolverRef = useRef<CitationResolver | undefined>(citationResolver);
  const streamTasksRef = useRef<readonly TaskMentionRef[] | undefined>(tasks);
  const children = useMemo(() => {
    if (!streaming) {
      streamRef.current = null;
      return renderSettled(text, labels, omitHtml, citations, citationResolver, tasks);
    }
    if (
      streamRef.current === null ||
      streamLabelsRef.current !== labels ||
      streamRef.current.omitHtml !== omitHtml ||
      streamCitationsRef.current !== citations ||
      streamResolverRef.current !== citationResolver ||
      streamTasksRef.current !== tasks
    ) {
      streamRef.current = new StreamingRenderer(
        labels,
        omitHtml,
        citations,
        citationResolver,
        tasks,
      );
      streamLabelsRef.current = labels;
      streamCitationsRef.current = citations;
      streamResolverRef.current = citationResolver;
      streamTasksRef.current = tasks;
    }
    return streamRef.current.render(text);
  }, [text, streaming, labels, omitHtml, citations, citationResolver, tasks]);
  return (
    <div
      className={clsx("markdown", css.markdown, variant === "compact" && css.compact)}
      data-text-interaction-source={textInteractionSource ? "" : undefined}
      data-markdown-variant={variant === "compact" ? variant : undefined}
      onCopy={(event) => {
        copyMarkdownSelection(event.nativeEvent, event.currentTarget);
      }}
      onClick={(event) => {
        const target = event.target;
        if (onCodePreview && target instanceof Element) {
          const preview = target.closest("[data-code-preview]");
          if (preview !== null && event.currentTarget.contains(preview)) {
            const block = preview.closest(".md-code-block");
            const lang = block?.getAttribute("data-code-lang") ?? undefined;
            const content = block?.querySelector("pre")?.textContent ?? "";
            if (content.length > 0) {
              event.preventDefault();
              onCodePreview(fencePreviewName(lang), content);
              return;
            }
          }
        }
        const anchor =
          target instanceof Element ? target.closest("a[href]") : null;
        const href =
          anchor instanceof HTMLAnchorElement
            ? anchor.getAttribute("href") ?? ""
            : "";
        const external = /^https?:\/\//i.test(href);
        if (target instanceof HTMLImageElement && onImageClick) {
          event.preventDefault();
          onImageClick(target.currentSrc || target.src, target.alt);
          return;
        }
        if (!external) return;
        // Webview `target=_blank` keeps the page inside the app; hand external
        // destinations to the OS browser instead.
        event.preventDefault();
        void transport.openUrl(href).catch(() => {});
      }}
    >
      {children}
    </div>
  );
});
