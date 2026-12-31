import { memo, useCallback, useMemo, useState } from "react";
import { MarkdownText, type MarkdownLabels } from "../markdown/MarkdownText";
import { useLocale } from "../lib/locale";
import type { Citation } from "../types";
import type { CitationResolver } from "../markdown/list-citations";
import type { TaskMentionRef } from "../lib/taskMentions";
import { FilePreview } from "./FilePreview";
import { ImageLightbox } from "./ImageLightbox";

/**
 * Assistant Markdown over the Harness incremental mdast pipeline: GFM while
 * streaming with frozen completed blocks, then KaTeX + fenced math once the
 * turn settles. `streaming` keeps per-chunk work proportional to the tail.
 */
export const Markdown = memo(function Markdown({
  text,
  variant = "default",
  streaming = false,
  citations,
  citationResolver,
  tasks,
  textInteractionSource = false,
}: {
  text: string;
  variant?: "default" | "compact";
  streaming?: boolean;
  citations?: readonly Citation[];
  citationResolver?: CitationResolver;
  tasks?: readonly TaskMentionRef[];
  textInteractionSource?: boolean;
}) {
  const { t } = useLocale();
  const [preview, setPreview] = useState<{ src: string; alt: string } | null>(null);
  const [codePreview, setCodePreview] = useState<{ name: string; content: string } | null>(null);
  const openImage = useCallback((src: string, alt: string) => {
    setPreview({ src, alt });
  }, []);
  const openCodePreview = useCallback((name: string, content: string) => {
    setCodePreview({ name, content });
  }, []);
  // The streaming renderer keys off label identity; a fresh object every token
  // would reset its frozen prefix, so rebuild only when the locale changes.
  const labels = useMemo<MarkdownLabels>(
    () => ({
      code: {
        codeLabel: t("markdown.code"),
        copyLabel: t("markdown.copy"),
        copiedLabel: t("markdown.copied"),
        previewLabel: t("common.preview"),
        wrapLabel: t("markdown.wrap"),
        unwrapLabel: t("markdown.unwrap"),
        collapseLabel: t("markdown.collapse"),
        expandLabel: t("markdown.expand"),
      },
      footnotes: t("markdown.footnotes"),
    }),
    [t],
  );
  return (
    <>
      <MarkdownText
        text={text}
        labels={labels}
        streaming={streaming}
        variant={variant === "compact" ? "compact" : "body"}
        citations={citations}
        citationResolver={citationResolver}
        tasks={tasks}
        onImageClick={openImage}
        onCodePreview={openCodePreview}
        textInteractionSource={textInteractionSource}
      />
      {preview ? (
        <ImageLightbox
          src={preview.src}
          alt={preview.alt}
          onClose={() => setPreview(null)}
        />
      ) : null}
      {codePreview ? (
        <FilePreview
          name={codePreview.name}
          content={codePreview.content}
          onClose={() => setCodePreview(null)}
        />
      ) : null}
    </>
  );
});
