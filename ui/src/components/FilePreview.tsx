import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { Check, Copy, FileCode2, FileImage, FileText, Music, Video, X } from "lucide-react";
import { useLocale } from "../lib/locale";
import { useClipboardCopy } from "../lib/useClipboardCopy";
import {
  grammarLoadCount,
  highlightToHtml,
  subscribeGrammarLoaded,
} from "../markdown/highlight";
import { transport } from "../transport";
import { Markdown } from "./Markdown";
import { DocxPreview } from "./preview/DocxPreview";
import { PdfPreview } from "./preview/PdfPreview";
import { SlidesPreview } from "./preview/SlidesPreview";
import { SpreadsheetPreview } from "./preview/SpreadsheetPreview";

/** Largest file the byte routes and parsers accept. */
export const PREVIEW_MAX_BYTES = 64 * 1024 * 1024;
/** Code/text previews stop at this many characters. */
const TEXT_MAX_CHARS = 40_000;

const IMAGE_EXTENSIONS = new Set([
  "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "avif", "ico",
]);
const AUDIO_EXTENSIONS = new Set([
  "mp3", "wav", "ogg", "oga", "m4a", "aac", "flac", "opus", "weba", "mid", "midi",
]);
const VIDEO_EXTENSIONS = new Set([
  "mp4", "m4v", "webm", "mkv", "mov", "avi", "ogv", "wmv", "flv", "3gp",
]);
const TEXT_EXTENSIONS = new Set([
  "txt", "text", "md", "markdown", "json", "jsonc", "toml", "yaml", "yml", "xml",
  "csv", "tsv", "log", "ini", "conf", "cfg", "env", "html", "htm", "css",
  "scss", "less", "js", "jsx", "ts", "tsx", "mjs", "cjs", "vue", "svelte",
  "py", "rs", "go", "java", "kt", "kts", "c", "cc", "cpp", "h", "hpp",
  "cs", "rb", "php", "swift", "sh", "bash", "zsh", "ps1", "bat", "sql",
  "r", "lua", "pl", "pm", "dart", "scala", "clj", "ex", "exs", "hs", "fs",
  "vb", "graphql", "gql", "proto", "hcl", "tf", "nix", "gradle", "makefile", "mk",
]);

export type PreviewKind =
  | "audio"
  | "video"
  | "pdf"
  | "docx"
  | "xlsx"
  | "pptx"
  | "text"
  | "image"
  | "file";

export function extensionOf(name: string): string {
  const index = name.lastIndexOf(".");
  if (index <= 0 || index === name.length - 1) return "";
  return name.slice(index + 1).toLowerCase();
}

export function formatBytes(size: number): string {
  if (!Number.isFinite(size) || size <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let value = size;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = value >= 10 || unit === 0 ? 0 : 1;
  return `${value.toFixed(digits)} ${units[unit]}`;
}

export function isImageFile(file: File): boolean {
  return file.type.startsWith("image/") || IMAGE_EXTENSIONS.has(extensionOf(file.name));
}

/** Resolve the preview renderer from the extension, falling back to MIME. */
export function previewKind(name: string, mime = ""): PreviewKind {
  const extension = extensionOf(name);
  if (IMAGE_EXTENSIONS.has(extension) || mime.startsWith("image/")) return "image";
  if (AUDIO_EXTENSIONS.has(extension) || mime.startsWith("audio/")) return "audio";
  if (VIDEO_EXTENSIONS.has(extension) || mime.startsWith("video/")) return "video";
  if (extension === "pdf" || mime === "application/pdf") return "pdf";
  if (
    extension === "docx" ||
    mime === "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
  ) {
    return "docx";
  }
  if (
    extension === "xlsx" ||
    mime === "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
  ) {
    return "xlsx";
  }
  if (
    extension === "pptx" ||
    mime === "application/vnd.openxmlformats-officedocument.presentationml.presentation"
  ) {
    return "pptx";
  }
  if (
    TEXT_EXTENSIONS.has(extension) ||
    mime.startsWith("text/") ||
    mime.includes("json") ||
    mime.includes("xml")
  ) {
    return "text";
  }
  return "file";
}

function needsBytes(kind: PreviewKind): boolean {
  return kind === "pdf" || kind === "docx" || kind === "xlsx" || kind === "pptx" || kind === "text";
}

async function sourceBytes(source: {
  file?: File | undefined;
  path?: string | undefined;
  src?: string | undefined;
}): Promise<ArrayBuffer> {
  if (source.file) return source.file.arrayBuffer();
  if (source.path) return transport.attachmentBytes(source.path);
  if (source.src) {
    const response = await fetch(source.src);
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    return response.arrayBuffer();
  }
  throw new Error("No preview source");
}

function SourceGlyph({ kind }: { kind: PreviewKind }) {
  if (kind === "image") return <FileImage size={34} strokeWidth={1.6} aria-hidden="true" />;
  if (kind === "audio") return <Music size={34} strokeWidth={1.6} aria-hidden="true" />;
  if (kind === "video") return <Video size={34} strokeWidth={1.6} aria-hidden="true" />;
  if (kind === "text") return <FileCode2 size={34} strokeWidth={1.6} aria-hidden="true" />;
  return <FileText size={34} strokeWidth={1.6} aria-hidden="true" />;
}

function TextPreview({
  name,
  bytes,
  text: provided,
}: {
  name: string;
  bytes?: ArrayBuffer;
  text?: string;
}) {
  const { t } = useLocale();
  const loaded = useSyncExternalStore(subscribeGrammarLoaded, grammarLoadCount, grammarLoadCount);
  const text = useMemo(() => {
    const decoded = provided ?? new TextDecoder("utf-8").decode(bytes);
    return decoded.length > TEXT_MAX_CHARS
      ? `${decoded.slice(0, TEXT_MAX_CHARS)}\n\n…`
      : decoded;
  }, [bytes, provided]);
  const extension = extensionOf(name);
  const markdown = extension === "md" || extension === "markdown";
  const html = useMemo(
    () => (markdown ? undefined : highlightToHtml(text, extension)),
    // `loaded` re-runs this once a lazy grammar registers.
    [text, extension, markdown, loaded],
  );

  if (text.length === 0) {
    return <div className="attachment-preview-note">{t("attachment.empty")}</div>;
  }
  if (markdown) {
    return (
      <div className="attachment-preview-markdown">
        <Markdown text={stripFrontmatter(text)} />
      </div>
    );
  }
  if (html !== undefined) {
    return (
      <div
        className="attachment-preview-shiki"
        // Shiki escapes every character of the source before emitting tokens.
        dangerouslySetInnerHTML={{ __html: html }}
      />
    );
  }
  return <pre className="attachment-preview-text">{text}</pre>;
}

/** Hide a leading YAML block; plan files store `name` / `overview` there. */
function stripFrontmatter(text: string): string {
  if (!text.startsWith("---")) return text;
  const match = /^---\r?\n[\s\S]*?\r?\n---\r?\n?/.exec(text);
  return match ? text.slice(match[0].length) : text;
}

/**
 * One overlay for every non-image attachment. The same component renders a
 * composer's pending `File` (bytes and object URLs live in this process) and a
 * transcript chip opened from history (`path` served by the shell).
 */
export function FilePreview({
  name,
  size,
  src,
  file,
  path,
  mime,
  content,
  onClose,
}: {
  name: string;
  size?: number;
  src?: string;
  file?: File;
  path?: string;
  mime?: string;
  /** Embedded text for a card whose file is no longer on disk. */
  content?: string;
  onClose: () => void;
}) {
  const { t } = useLocale();
  const { copied, onCopy } = useClipboardCopy(path ?? "");
  const kind = previewKind(name, mime ?? file?.type ?? "");
  const [mediaUrl, setMediaUrl] = useState("");
  const [bytes, setBytes] = useState<ArrayBuffer | null>(null);
  const [error, setError] = useState("");
  const closeRef = useRef<HTMLButtonElement>(null);
  const restoreRef = useRef<HTMLElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const embedded = kind === "text" && content !== undefined && !path && !file && !src;

  useEffect(() => {
    restoreRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    closeRef.current?.focus();
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        onCloseRef.current();
      }
      if (event.key === "Tab") {
        event.preventDefault();
        closeRef.current?.focus();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      restoreRef.current?.focus();
    };
  }, []);

  useEffect(() => {
    const previous = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = previous;
    };
  }, []);

  // Audio and video stream straight from a URL; only those two need one.
  useEffect(() => {
    if (kind !== "audio" && kind !== "video") return;
    if (file) {
      const url = URL.createObjectURL(file);
      setMediaUrl(url);
      return () => URL.revokeObjectURL(url);
    }
    setMediaUrl(src || (path ? transport.attachmentSrc(path) : ""));
  }, [kind, file, src, path]);

  useEffect(() => {
    if (!needsBytes(kind)) return;
    let cancelled = false;
    setBytes(null);
    setError("");
    if (embedded) return;
    if (size !== undefined && size > PREVIEW_MAX_BYTES) {
      setError(t("attachment.tooLarge", { size: formatBytes(PREVIEW_MAX_BYTES) }));
      return;
    }
    void sourceBytes({ file, path, src })
      .then((next) => {
        if (next.byteLength > PREVIEW_MAX_BYTES) {
          throw new Error(t("attachment.tooLarge", { size: formatBytes(PREVIEW_MAX_BYTES) }));
        }
        if (!cancelled) setBytes(next);
      })
      .catch((reason: unknown) => {
        if (!cancelled) setError((reason as Error)?.message || String(reason));
      });
    return () => {
      cancelled = true;
    };
  }, [kind, file, path, src, size, t, embedded]);

  const body = (() => {
    if (needsBytes(kind)) {
      if (kind === "text" && embedded) {
        return <TextPreview name={name} text={content} />;
      }
      if (error) {
        // A plan's file may have been removed after the session was recorded;
        // the embedded markdown still opens instead of showing a dead card.
        if (kind === "text" && content !== undefined) {
          return <TextPreview name={name} text={content} />;
        }
        return <div className="attachment-preview-note">{error}</div>;
      }
      if (!bytes) return <div className="attachment-preview-note">{t("attachment.loading")}</div>;
      if (kind === "pdf") return <PdfPreview bytes={bytes} />;
      if (kind === "docx") return <DocxPreview bytes={bytes} />;
      if (kind === "xlsx") return <SpreadsheetPreview bytes={bytes} />;
      if (kind === "pptx") return <SlidesPreview bytes={bytes} />;
      return <TextPreview name={name} bytes={bytes} />;
    }
    if (kind === "audio") {
      return mediaUrl ? (
        <audio className="attachment-preview-media" src={mediaUrl} controls preload="metadata" />
      ) : (
        <div className="attachment-preview-note">{t("attachment.noSource")}</div>
      );
    }
    if (kind === "video") {
      return mediaUrl ? (
        <video className="attachment-preview-media" src={mediaUrl} controls preload="metadata" />
      ) : (
        <div className="attachment-preview-note">{t("attachment.noSource")}</div>
      );
    }
    if (kind === "image" && (mediaUrl || src)) {
      return <img className="attachment-preview-image" src={mediaUrl || src} alt={name} />;
    }
    return (
      <div className="attachment-preview-file">
        <SourceGlyph kind={kind} />
        <span className="attachment-preview-file-name">{name}</span>
        <span className="attachment-preview-file-meta">
          {extensionOf(name).toUpperCase() || t("common.file")}
          {size ? ` · ${formatBytes(size)}` : ""}
        </span>
      </div>
    );
  })();

  return createPortal(
    <div
      className="attachment-preview-overlay"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        className="attachment-preview-card"
        data-kind={kind}
        role="dialog"
        aria-modal="true"
        aria-label={name}
      >
        <header className="attachment-preview-head">
          <span className="attachment-preview-title" title={name}>
            {name}
          </span>
          {size ? <span className="attachment-preview-size">{formatBytes(size)}</span> : null}
          {path ? (
            <button
              type="button"
              className="attachment-preview-copy"
              aria-label={copied ? t("common.copied") : t("plan.copyPath")}
              title={copied ? t("common.copied") : t("plan.copyPath")}
              onClick={onCopy}
            >
              {copied ? (
                <Check size={14} strokeWidth={1.9} aria-hidden="true" />
              ) : (
                <Copy size={14} strokeWidth={1.8} aria-hidden="true" />
              )}
              <span>{copied ? t("common.copied") : t("plan.copyPath")}</span>
            </button>
          ) : null}
          <button
            ref={closeRef}
            type="button"
            className="attachment-preview-close"
            aria-label={t("attachment.closePreview")}
            title={t("common.close")}
            onClick={onClose}
          >
            <X size={15} strokeWidth={1.9} aria-hidden="true" />
          </button>
        </header>
        <div className="attachment-preview-body" data-kind={kind}>
          {body}
        </div>
      </div>
    </div>,
    document.body,
  );
}
