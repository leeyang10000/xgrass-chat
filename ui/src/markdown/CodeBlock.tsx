import { Fragment, useCallback, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { ReactNode, Ref } from "react";
import clsx from "clsx";
import { copyText } from "../clipboard";
import type { MarkdownCodeLabels } from "./render";
import {
  StreamingHighlightSession,
  grammarLoadCount,
  highlightToHtml,
  subscribeGrammarLoaded,
  supportsHighlighting,
} from "./highlight";
import type { HighlightSpan, StreamingHighlightFrame } from "./highlight";
import { useViewportHighlighting } from "./useViewportHighlighting";
import { useCodeBlockCollapsedDefault } from "../lib/presentation-context";
import css from "./CodeBlock.module.css";

export interface CodeBlockProps {
  /** The source text, rendered verbatim (trailing newline trimmed for display). */
  code: string;
  /** Grammar hint (markdown fence info string); unknown = plain. */
  lang?: string | undefined;
  /**
   * The code is still growing: highlight through a per-instance session that
   * re-tokenizes only appended text and keeps completed line groups untouched.
   */
  streaming?: boolean | undefined;
  /** Extra class merged onto the wrapper. */
  className?: string | undefined;
  /** Ref for the stable source-content wrapper. */
  contentRef?: Ref<HTMLDivElement> | undefined;
  /** Localized code-block chrome. */
  labels: MarkdownCodeLabels;
}

/**
 * The `pre` attributes shiki's HTML arm emits for the css-variables theme,
 * mirrored so the streaming arm's tree is interchangeable with the settled swap.
 */
const SHIKI_PRE_PROPS = {
  className: "shiki css-variables",
  style: { backgroundColor: "var(--shiki-background)", color: "var(--shiki-foreground)" },
  tabIndex: 0,
} as const;

/** Completed-line group size; React reconciles groups while the DOM remains line-for-line identical. */
const STREAMING_LINE_GROUP_SIZE = 32;

function renderLine(line: readonly HighlightSpan[], index: number): ReactNode {
  return (
    <Fragment key={index}>
      {index > 0 && "\n"}
      <span className="line">
        {line.map((span, spanIndex) => (
          <span key={spanIndex} style={span.style}>
            {span.text}
          </span>
        ))}
      </span>
    </Fragment>
  );
}

/** Header banner: the language label, wrap toggle, copy and collapse actions. */
function CodeBanner({
  lang,
  wrapped,
  copied,
  collapsed,
  labels,
  onCopy,
  onWrap,
  onToggleCollapse,
}: {
  readonly lang: string | undefined;
  readonly wrapped: boolean;
  readonly copied: boolean;
  readonly collapsed: boolean;
  readonly labels: MarkdownCodeLabels;
  readonly onCopy: () => void;
  readonly onWrap: (() => void) | undefined;
  readonly onToggleCollapse: () => void;
}) {
  return (
    <div className={css.banner} data-code-block-banner>
      <div className={css.infostring} data-text-interaction-exclude="">
        {lang !== undefined && supportsHighlighting(lang) ? lang : labels.codeLabel}
      </div>
      <div className={css.action}>
        {onWrap !== undefined ? (
          <button
            type="button"
            className={css.copyButton}
            aria-pressed={wrapped}
            onClick={onWrap}
          >
            {wrapped ? labels.unwrapLabel : labels.wrapLabel}
          </button>
        ) : null}
        <button type="button" className={css.copyButton} data-code-preview="">
          {labels.previewLabel}
        </button>
        <button type="button" className={css.copyButton} onClick={onCopy}>
          {copied ? labels.copiedLabel : labels.copyLabel}
        </button>
        <button
          type="button"
          className={css.copyButton}
          aria-expanded={!collapsed}
          onClick={onToggleCollapse}
        >
          {collapsed ? labels.expandLabel : labels.collapseLabel}
        </button>
      </div>
    </div>
  );
}

export function CodeBlock({
  code,
  lang,
  streaming,
  className,
  contentRef,
  labels,
}: CodeBlockProps) {
  const trimmed = code.endsWith("\n") ? code.slice(0, -1) : code;
  const rootRef = useRef<HTMLDivElement>(null);
  const highlighting = useViewportHighlighting(rootRef, lang);
  // Re-render when a lazy grammar finishes loading, so a fence that showed plain
  // text while its language's grammar imported picks up highlighting.
  const loaded = useSyncExternalStore(subscribeGrammarLoaded, grammarLoadCount, grammarLoadCount);
  // Streaming state lives in refs mutated inside the memo: the session's caches
  // carry across chunks only because the owner keys this instance stably while
  // the fence grows.
  const sessionRef = useRef<StreamingHighlightSession | null>(null);
  const lineCacheRef = useRef<{
    code: string;
    lang: string | undefined;
    generation: number;
    frame: StreamingHighlightFrame;
    groups: ReactNode[];
    pending: ReactNode[];
    nextLine: number;
    body: ReactNode;
  } | null>(null);
  const settledRef = useRef(false);
  const streamedBody = useMemo(() => {
    if (!highlighting) {
      sessionRef.current = null;
      lineCacheRef.current = null;
      settledRef.current = false;
      return undefined;
    }
    if (streaming !== true) {
      const previous = lineCacheRef.current;
      if (previous !== null && previous.code === trimmed && previous.lang === lang) {
        settledRef.current = true;
        return previous.body;
      }
      sessionRef.current = null;
      lineCacheRef.current = null;
      settledRef.current = true;
      return undefined;
    }
    if (settledRef.current) {
      sessionRef.current = null;
      lineCacheRef.current = null;
      settledRef.current = false;
    }
    sessionRef.current ??= new StreamingHighlightSession();
    const frame = sessionRef.current.updateFrame(trimmed, lang);
    if (frame === undefined) {
      lineCacheRef.current = null;
      return undefined;
    }
    const previous = lineCacheRef.current;
    if (previous?.frame === frame && previous.code === trimmed && previous.lang === lang) {
      return previous.body;
    }
    const sameGeneration = previous?.generation === frame.generation;
    const groups = sameGeneration ? [...previous.groups] : [];
    let pending = sameGeneration ? [...previous.pending] : [];
    let nextLine = sameGeneration ? previous.nextLine : 0;
    for (const line of frame.appended) {
      pending.push(renderLine(line, nextLine));
      nextLine += 1;
      if (pending.length !== STREAMING_LINE_GROUP_SIZE) continue;
      const start = nextLine - pending.length;
      groups.push(<Fragment key={start}>{pending}</Fragment>);
      pending = [];
    }
    const tail = frame.tail.map((line, index) => renderLine(line, nextLine + index));
    const tailGroup = <Fragment key={nextLine - pending.length}>{[...pending, ...tail]}</Fragment>;
    const body = (
      <pre {...SHIKI_PRE_PROPS}>
        <code>
          {groups}
          {tailGroup}
        </code>
      </pre>
    );
    lineCacheRef.current = {
      code: trimmed,
      lang,
      generation: frame.generation,
      frame,
      groups,
      pending,
      nextLine,
      body,
    };
    return body;
  }, [streaming, highlighting, trimmed, lang, loaded]);
  const html = useMemo(
    () =>
      highlighting && streaming !== true && streamedBody === undefined
        ? highlightToHtml(trimmed, lang)
        : undefined,
    [streaming, highlighting, streamedBody, trimmed, lang, loaded],
  );
  const [copied, setCopied] = useState(false);
  const [wrapped, setWrapped] = useState(true);
  const [collapsed, setCollapsed] = useState(useCodeBlockCollapsedDefault());

  const onCopy = useCallback(() => {
    if (copied) return;
    const text = rootRef.current?.querySelector("pre")?.textContent ?? trimmed;
    void copyText(text).then((ok) => {
      if (!ok) return;
      setCopied(true);
      window.setTimeout(() => {
        setCopied(false);
      }, 1000);
    });
  }, [copied, trimmed]);
  const toggleWrapped = useCallback((): void => {
    setWrapped((value) => !value);
  }, []);
  const toggleCollapsed = useCallback((): void => {
    setCollapsed((value) => !value);
  }, []);

  const body =
    streamedBody !== undefined ? (
      streamedBody
    ) : html === undefined ? (
      <pre className={css.plain}>
        <code>
          {trimmed.split("\n").map((line, index) => (
            <Fragment key={index}>
              {index > 0 && "\n"}
              <span className="line">{line}</span>
            </Fragment>
          ))}
        </code>
      </pre>
    ) : (
      <div dangerouslySetInnerHTML={{ __html: html }} />
    );

  return (
    <div
      ref={rootRef}
      className={clsx(css.block, "md-code-block", className)}
      data-code-lang={lang === undefined ? undefined : lang.toLowerCase()}
      data-code-wrap={wrapped}
      data-code-collapsed={collapsed}
    >
      <div className={css.bannerWrap}>
        <CodeBanner
          lang={lang}
          wrapped={wrapped}
          copied={copied}
          collapsed={collapsed}
          labels={labels}
          onCopy={onCopy}
          onWrap={toggleWrapped}
          onToggleCollapse={toggleCollapsed}
        />
      </div>
      <div ref={contentRef} className={css.content} data-code-block-content>
        {body}
      </div>
    </div>
  );
}
