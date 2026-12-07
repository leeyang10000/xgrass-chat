import { isValidElement, useState, type ReactNode } from "react";
import { memo } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import rehypeKatex from "rehype-katex";
import "katex/dist/katex.min.css";
import { remarkDisplayMath } from "../remark-display-math";
import { copyText } from "../clipboard";

// Live text parses GFM only. KaTeX runs once the turn settles, so a growing
// reply never re-typesets history on every token (and partial `$…$` never
// flashes a parse error).
const livePlugins = [remarkGfm];
const settledPlugins = [remarkGfm, remarkMath, remarkDisplayMath];
const settledRehype = [rehypeKatex];

function nodeText(node: ReactNode): string {
  if (typeof node === "string") return node;
  if (typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(nodeText).join("");
  if (isValidElement(node)) {
    return nodeText((node.props as { children?: ReactNode }).children);
  }
  return "";
}

/** Harness code-block chrome: a banner with the title, wrap toggle and copy. */
function CodeFence({ children }: { children?: ReactNode }) {
  const [wrapped, setWrapped] = useState(true);
  const [copied, setCopied] = useState(false);
  const code = nodeText(children).replace(/\n$/, "");

  const copy = () => {
    void copyText(code).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1000);
    });
  };

  return (
    <div className="md-code" data-wrap={wrapped}>
      <div className="md-code-head">
        <span className="md-code-title">代码块</span>
        <span className="md-code-actions">
          <button
            type="button"
            className="md-code-action"
            aria-pressed={wrapped}
            title={wrapped ? "关闭自动换行" : "自动换行"}
            onClick={() => setWrapped((value) => !value)}
          >
            自动换行
          </button>
          <button type="button" className="md-code-action" onClick={copy}>
            {copied ? "已复制" : "复制"}
          </button>
        </span>
      </div>
      <pre className="md-code-pre">{children}</pre>
    </div>
  );
}

const components: Components = {
  a: ({ children, ...props }) => (
    <a {...props} target="_blank" rel="noreferrer noopener">
      {children}
    </a>
  ),
  pre: ({ children }) => <CodeFence>{children}</CodeFence>,
};

/**
 * Assistant Markdown with GFM and KaTeX math (`$…$` / `$$…$$`).
 * `streaming` skips math while the text is still growing; a memoized render
 * also keeps settled history from re-parsing when only a live row changes.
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
    <div
      className={variant === "compact" ? "markdown compact" : "markdown"}
      data-markdown-variant={variant}
    >
      <ReactMarkdown
        remarkPlugins={streaming ? livePlugins : settledPlugins}
        rehypePlugins={streaming ? undefined : settledRehype}
        components={components}
      >
        {text}
      </ReactMarkdown>
    </div>
  );
});
