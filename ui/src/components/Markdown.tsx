import { memo } from "react";
import { MarkdownText, type MarkdownLabels } from "../markdown/MarkdownText";

const LABELS: MarkdownLabels = {
  code: {
    codeLabel: "代码块",
    copyLabel: "复制",
    copiedLabel: "已复制",
    wrapLabel: "自动换行",
    unwrapLabel: "取消换行",
  },
  footnotes: "脚注",
};

/**
 * Assistant Markdown over the Harness incremental mdast pipeline: GFM while
 * streaming with frozen completed blocks, then KaTeX + fenced math once the
 * turn settles. `streaming` keeps per-chunk work proportional to the tail.
 */
export const Markdown = memo(function Markdown({
  text,
  variant = "default",
  streaming = false,
}: {
  text: string;
  variant?: "default" | "compact";
  streaming?: boolean;
}) {
  return (
    <MarkdownText
      text={text}
      labels={LABELS}
      streaming={streaming}
      variant={variant === "compact" ? "compact" : "body"}
    />
  );
});
