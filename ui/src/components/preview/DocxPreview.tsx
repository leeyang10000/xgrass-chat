import { useEffect, useMemo, useState } from "react";
import { useLocale } from "../../lib/locale";
import { PreviewSkeleton } from "../../lib/skeleton";

const ALLOWED_TAGS = new Set([
  "A", "B", "BLOCKQUOTE", "BR", "CAPTION", "CODE", "DD", "DEL", "DIV", "DL", "DT",
  "EM", "H1", "H2", "H3", "H4", "H5", "H6", "HR", "I", "IMG", "LI", "OL", "P",
  "PRE", "S", "SPAN", "STRONG", "SUB", "SUP", "TABLE", "TBODY", "TD", "TFOOT",
  "TH", "THEAD", "TR", "U", "UL",
]);

/** Tags whose contents must be dropped with them, not unwrapped. */
const DROP_TAGS = new Set(["SCRIPT", "STYLE", "IFRAME", "OBJECT", "EMBED", "LINK", "META"]);

function safeHref(value: string): boolean {
  const trimmed = value.trim().toLowerCase();
  return (
    trimmed.startsWith("http://") ||
    trimmed.startsWith("https://") ||
    trimmed.startsWith("mailto:") ||
    trimmed.startsWith("#")
  );
}

function safeImageSrc(value: string): boolean {
  const trimmed = value.trim().toLowerCase();
  return trimmed.startsWith("data:image/") || trimmed.startsWith("blob:");
}

/**
 * Mammoth emits a small HTML dialect (paragraphs, headings, lists, tables,
 * emphasis, links, data-URI images). Strip everything outside that allowlist,
 * including every attribute except safe `href`/`src`/`alt`, so a hand-crafted
 * document cannot smuggle markup into the overlay.
 */
export function sanitizeDocxHtml(html: string): string {
  const parsed = new DOMParser().parseFromString(html, "text/html");
  const walker = parsed.createTreeWalker(parsed.body, NodeFilter.SHOW_ELEMENT);
  const elements: Element[] = [];
  while (walker.nextNode()) elements.push(walker.currentNode as Element);
  for (const element of elements) {
    if (DROP_TAGS.has(element.tagName)) {
      element.remove();
      continue;
    }
    if (!ALLOWED_TAGS.has(element.tagName)) {
      element.replaceWith(...Array.from(element.childNodes));
      continue;
    }
    for (const attribute of Array.from(element.attributes)) {
      const name = attribute.name.toLowerCase();
      const keep =
        (name === "href" && element.tagName === "A" && safeHref(attribute.value)) ||
        (name === "src" && element.tagName === "IMG" && safeImageSrc(attribute.value)) ||
        (name === "alt" && element.tagName === "IMG");
      if (!keep) element.removeAttribute(attribute.name);
    }
    if (element.tagName === "A") {
      element.setAttribute("target", "_blank");
      element.setAttribute("rel", "noopener noreferrer");
    }
  }
  return parsed.body.innerHTML;
}

/** Word documents via Mammoth's HTML conversion, sanitized for rendering. */
export function DocxPreview({ bytes }: { bytes: ArrayBuffer }) {
  const { t } = useLocale();
  const [html, setHtml] = useState("");
  const [error, setError] = useState("");

  useEffect(() => {
    let cancelled = false;
    setHtml("");
    setError("");
    void (async () => {
      try {
        type MammothModule = {
          convertToHtml: (input: { arrayBuffer: ArrayBuffer }) => Promise<{ value: string }>;
          default?: MammothModule;
        };
        const module = (await import("mammoth")) as unknown as MammothModule;
        const mammoth = module.default ?? module;
        const result = await mammoth.convertToHtml({ arrayBuffer: bytes });
        if (!cancelled) setHtml(sanitizeDocxHtml(result.value));
      } catch (reason) {
        if (!cancelled) setError((reason as Error)?.message || String(reason));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [bytes]);

  const rendered = useMemo(() => ({ __html: html }), [html]);

  if (error) return <div className="attachment-preview-note">{error}</div>;
  if (!html) return <PreviewSkeleton label={t("attachment.loading")} />;
  return (
    <div
      className="attachment-preview-docx"
      // Sanitized by sanitizeDocxHtml above: allowlisted tags and attributes only.
      dangerouslySetInnerHTML={rendered}
    />
  );
}
