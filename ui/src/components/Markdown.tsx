import { memo, useCallback, useMemo, useState } from "react";
import { MarkdownText, type MarkdownLabels } from "../markdown/MarkdownText";
import { useLocale } from "../lib/locale";
import type { Citation } from "../types";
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
  textInteractionSource = false,
}: {
  text: string;
  variant?: "default" | "compact";
  streaming?: boolean;
  citations?: readonly Citation[];
  textInteractionSource?: boolean;
}) {
  const { t } = useLocale();
  const [preview, setPreview] = useState<{ src: string; alt: string } | null>(null);
  const openImage = useCallback((src: string, alt: string) => {
    setPreview({ src, alt });
  }, []);
  // The streaming renderer keys off label identity; a fresh object every token
  // would reset its frozen prefix, so rebuild only when the locale changes.
  const labels = useMemo<MarkdownLabels>(
    () => ({
      code: {
        codeLabel: t("markdown.code"),
        copyLabel: t("markdown.copy"),
        copiedLabel: t("markdown.copied"),
        wrapLabel: t("markdown.wrap"),
        unwrapLabel: t("markdown.unwrap"),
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
        onImageClick={openImage}
        textInteractionSource={textInteractionSource}
      />
      {preview ? (
        <ImageLightbox
          src={preview.src}
          alt={preview.alt}
          onClose={() => setPreview(null)}
        />
      ) : null}
    </>
  );
});
