import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import {
  Check,
  Copy,
  ExternalLink,
  FileCode2,
  FileImage,
  FileText,
  Music,
  Video,
  X,
} from "lucide-react";
import { HarnessError } from "../harnessClient";
import { useLocale } from "../lib/locale";
import { toast } from "../lib/toast";
import { PreviewSkeleton } from "../lib/skeleton";
import { useClipboardCopy } from "../lib/useClipboardCopy";
import {
  grammarLoadCount,
  highlightToHtml,
  subscribeGrammarLoaded,
} from "../markdown/highlight";
import {
  HTML_PREVIEW_EXTENSIONS,
  SVG_PREVIEW_EXTENSIONS,
  archiveFormat,
  extensionOf,
  isSupportedArchive,
  mimeForExtension,
  previewKind,
  type PreviewKind,
} from "../preview";
import { transport } from "../transport";
import { dialogPortalTarget, useDialogChrome } from "../lib/useDialogChrome";
import { useAttachmentUrl } from "../lib/useAttachmentUrl";
import { Markdown } from "./Markdown";
import { AudioPlayer } from "./AudioPlayer";
import { ImageZoomStage } from "./ImageLightbox";
import { MediaPlayer } from "./MediaPlayer";
import { ArchivePreview } from "./preview/ArchivePreview";
import { DocxPreview } from "./preview/DocxPreview";
import { PdfPreview } from "./preview/PdfPreview";
import { SlidesPreview } from "./preview/SlidesPreview";
import { SpreadsheetPreview } from "./preview/SpreadsheetPreview";

export { isImageFile } from "../preview";
export { extensionOf, previewKind };
export type { PreviewKind };

/** Largest file the byte routes and parsers accept. */
export const PREVIEW_MAX_BYTES = 64 * 1024 * 1024;
/** Code/text previews stop at this many characters. */
const TEXT_MAX_CHARS = 40_000;

/**
 * The HTML preview frame is sandboxed without `allow-same-origin`, so its
 * origin is opaque and touching `localStorage` / `sessionStorage` throws a
 * SecurityError. A page that reads them at top level (e.g. a saved best
 * score) would abort its whole script and render dead. This shim, injected
 * ahead of the page's own scripts, backs both with in-memory storage.
 */
const STORAGE_SHIM = `<style>:where(html,body){margin:0}</style><script>(function(){function make(){var d={};return{getItem:function(k){return Object.prototype.hasOwnProperty.call(d,k)?d[k]:null},setItem:function(k,v){d[k]=String(v)},removeItem:function(k){delete d[k]},clear:function(){d={}},key:function(i){return Object.keys(d)[i]||null},get length(){return Object.keys(d).length}}}['localStorage','sessionStorage'].forEach(function(n){try{void window[n].getItem('x')}catch(e){try{Object.defineProperty(window,n,{value:make(),configurable:true})}catch(_){}}})})();</script>`;

function withStorageShim(html: string): string {
  const head = /<head[^>]*>/i.exec(html);
  if (head) {
    const at = head.index + head[0].length;
    return html.slice(0, at) + STORAGE_SHIM + html.slice(at);
  }
  return STORAGE_SHIM + html;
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

type ViewMode = "preview" | "code";

const MARKDOWN_EXTENSIONS = new Set(["md", "markdown"]);

function isDualModeExtension(extension: string): boolean {
  return (
    HTML_PREVIEW_EXTENSIONS.has(extension) ||
    MARKDOWN_EXTENSIONS.has(extension) ||
    SVG_PREVIEW_EXTENSIONS.has(extension)
  );
}

function TextPreview({
  name,
  bytes,
  text: provided,
  viewMode,
}: {
  name: string;
  bytes?: ArrayBuffer;
  text?: string;
  viewMode: ViewMode;
}) {
  const { t } = useLocale();
  const loaded = useSyncExternalStore(subscribeGrammarLoaded, grammarLoadCount, grammarLoadCount);
  const fullText = useMemo(
    () => provided ?? new TextDecoder("utf-8").decode(bytes),
    [bytes, provided],
  );
  // Truncation only applies to the source / markdown views. An HTML preview
  // must receive the whole document: cutting it mid-`<script>` leaves the
  // frame with broken JS, so the page renders but never runs.
  const text = useMemo(
    () =>
      fullText.length > TEXT_MAX_CHARS
        ? `${fullText.slice(0, TEXT_MAX_CHARS)}\n\n…`
        : fullText,
    [fullText],
  );
  const extension = extensionOf(name);
  const markdown = MARKDOWN_EXTENSIONS.has(extension);
  const html = HTML_PREVIEW_EXTENSIONS.has(extension);
  const svg = SVG_PREVIEW_EXTENSIONS.has(extension);
  const showSource = viewMode === "code";
  // `loaded` re-runs this once a lazy grammar registers.
  const highlighted = useMemo(() => {
    const source = !(markdown || html || svg) || showSource;
    return source ? highlightToHtml(text, extension) : undefined;
  }, [text, extension, markdown, html, svg, showSource, loaded]);

  if (text.length === 0) {
    return <div className="attachment-preview-note">{t("attachment.empty")}</div>;
  }
  if (html && !showSource) {
    // The sandboxed frame gets its own origin, so a script in the document
    // cannot reach this window even though `allow-scripts` is set.
    return (
      <iframe
        className="attachment-preview-html"
        sandbox="allow-scripts"
        srcDoc={withStorageShim(fullText)}
        title={name}
      />
    );
  }
  if (svg && !showSource) {
    return (
      <iframe
        className="attachment-preview-html"
        sandbox=""
        srcDoc={fullText}
        title={name}
      />
    );
  }
  if (markdown && !showSource) {
    return (
      <div className="attachment-preview-markdown">
        <Markdown text={stripFrontmatter(text)} />
      </div>
    );
  }
  if (highlighted !== undefined) {
    return (
      <div
        className="attachment-preview-shiki"
        // Shiki escapes every character of the source before emitting tokens.
        dangerouslySetInnerHTML={{ __html: highlighted }}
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
 * Stream an image/audio/video source. `file` and `src` load directly; a
 * historical `path` goes through the asset protocol and, if that URL fails to
 * load, is retried as bytes over the same IPC route PDF previews use. That
 * covers asset-scope rejections and workspaces outside `$HOME`.
 */
function useMediaSource({
  active,
  file,
  src,
  path,
  mime,
  name,
}: {
  active: boolean;
  file?: File;
  src?: string;
  path?: string;
  mime?: string;
  name: string;
}): { src: string; onError: () => void } {
  const [fileUrl, setFileUrl] = useState("");
  const [fallback, setFallback] = useState("");
  // Only media previews need attachment bytes; archives/document previews use
  // their own metadata routes and must not trigger a 415 byte pre-fetch.
  const attachmentUrl = useAttachmentUrl(active ? path : undefined);
  const attempted = useRef(false);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  useEffect(() => {
    attempted.current = false;
    setFallback("");
  }, [file, src, path]);

  useEffect(() => {
    if (!active || !file) {
      setFileUrl("");
      return;
    }
    const url = URL.createObjectURL(file);
    setFileUrl(url);
    return () => URL.revokeObjectURL(url);
  }, [active, file]);

  // Path-only images resolve through the authenticated attachment loader
  // (a cached Blob URL once fetched, or the legacy relative route).
  const direct = file ? fileUrl : src || attachmentUrl || (path ? transport.attachmentSrc(path) : "");

  useEffect(() => {
    if (!fallback) return;
    return () => URL.revokeObjectURL(fallback);
  }, [fallback]);

  const onError = useCallback(() => {
    if (!path || attempted.current || fallback) return;
    attempted.current = true;
    void transport
      .attachmentBytes(path)
      .then((bytes) => {
        if (!mounted.current) return;
        const type = mime || mimeForExtension(name);
        const view = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
        setFallback(URL.createObjectURL(new Blob([view], type ? { type } : undefined)));
      })
      .catch(() => {
        // Keep the media element's own error state; the card still shows the file.
      });
  }, [fallback, mime, name, path]);

  return { src: fallback || direct, onError };
}

/**
 * Attachment / presented-file viewer. Desktop can open it as a right-pane tab
 * (`layout="pane"`) or as an overlay dialog, following General settings.
 */
export function FilePreview({
  name,
  size,
  src,
  file,
  path,
  mime,
  content,
  layout = "dialog",
  active = true,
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
  layout?: "dialog" | "pane";
  /** False while this pane tab is hidden so image fit waits for real size. */
  active?: boolean;
  onClose: () => void;
}) {
  const { t } = useLocale();
  const isPane = layout === "pane";
  useDialogChrome(!isPane);
  const { copied, onCopy } = useClipboardCopy(path ?? "");
  const extension = extensionOf(name);
  const embedded =
    content !== undefined && !path && !file && !src;
  // Attachment SVGs are images; a fence preview is source text we render.
  const kind =
    embedded && SVG_PREVIEW_EXTENSIONS.has(extension)
      ? "text"
      : previewKind(name, mime ?? file?.type ?? "");
  const canSwitchView = kind === "text" && isDualModeExtension(extension);
  const detectedArchive = archiveFormat(name);
  const unsupportedArchive =
    detectedArchive !== null && !isSupportedArchive(detectedArchive);
  const [viewMode, setViewMode] = useState<ViewMode>("preview");
  const [viewModeName, setViewModeName] = useState(name);
  // Adjusting during render avoids a frame of the previous file's mode.
  if (viewModeName !== name) {
    setViewModeName(name);
    setViewMode("preview");
  }
  const usesHls = (kind === "video" || kind === "audio") && Boolean(path);
  const media = useMediaSource({
    active: (kind === "image" || kind === "audio" || kind === "video") && !usesHls,
    file,
    src,
    path,
    mime,
    name,
  });
  const [bytes, setBytes] = useState<ArrayBuffer | null>(null);
  const [error, setError] = useState("");
  const closeRef = useRef<HTMLButtonElement>(null);
  const headRef = useRef<HTMLElement>(null);
  const cardRef = useRef<HTMLDivElement>(null);
  const overlayRef = useRef<HTMLDivElement>(null);
  const restoreRef = useRef<HTMLElement | null>(null);
  const closingRef = useRef(false);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const requestClose = useCallback(() => {
    if (closingRef.current) return;
    closingRef.current = true;
    if (isPane) {
      onCloseRef.current();
      return;
    }
    const overlay = overlayRef.current;
    if (overlay) {
      overlay.style.opacity = "0";
      overlay.style.pointerEvents = "none";
      const iframe = overlay.querySelector("iframe.attachment-preview-html");
      if (iframe instanceof HTMLIFrameElement) {
        // Stop a running srcDoc page (canvas/rAF/timers) before React unmounts
        // the frame — tearing that document down on the same tick as the
        // overlay freezes the UI for seconds in WebView2.
        iframe.src = "about:blank";
        iframe.removeAttribute("srcdoc");
      }
    }
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        onCloseRef.current();
      });
    });
  }, [isPane]);

  useEffect(() => {
    if (isPane) return;
    restoreRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (kind !== "audio" && kind !== "video") {
      closeRef.current?.focus();
    }
    const onKeyDown = (event: KeyboardEvent) => {
      const nestedModal = Array.from(document.querySelectorAll('[aria-modal="true"]')).find(
        (node) => node !== cardRef.current,
      );
      if (nestedModal) return;
      if (event.key === "Escape") {
        if (document.fullscreenElement) return;
        if (overlayRef.current?.classList.contains("is-player-fullscreen")) return;
        event.stopPropagation();
        requestClose();
      }
      if (event.key === "Tab") {
        const controls = Array.from(
          (cardRef.current ?? headRef.current)?.querySelectorAll<HTMLElement>(
            'button:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex="-1"])',
          ) ?? [],
        ).filter((node) => node.offsetParent !== null || node === document.activeElement);
        if (controls.length === 0) return;
        event.preventDefault();
        const current =
          document.activeElement instanceof HTMLElement
            ? controls.indexOf(document.activeElement)
            : -1;
        const step = event.shiftKey ? -1 : 1;
        const next =
          current === -1
            ? event.shiftKey
              ? controls.length - 1
              : 0
            : (current + step + controls.length) % controls.length;
        controls[next]?.focus();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      const node = restoreRef.current;
      restoreRef.current = null;
      if (node === null) return;
      // preventScroll: focusing the fence "Preview" button would otherwise
      // layout a huge highlighted document to scroll it into view.
      window.setTimeout(() => {
        node.focus({ preventScroll: true });
      }, 0);
    };
  }, [isPane, kind, requestClose]);

  useEffect(() => {
    if (isPane) return;
    const previous = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = previous;
    };
  }, [isPane]);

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
    if (kind === "archive") {
      return <ArchivePreview name={name} file={file} path={path} />;
    }
    if (needsBytes(kind)) {
      if (kind === "text" && embedded) {
        return <TextPreview name={name} text={content} viewMode={viewMode} />;
      }
      if (error) {
        // A plan's file may have been removed after the session was recorded;
        // the embedded markdown still opens instead of showing a dead card.
        if (kind === "text" && content !== undefined) {
          return <TextPreview name={name} text={content} viewMode={viewMode} />;
        }
        return <div className="attachment-preview-note">{error}</div>;
      }
      if (!bytes) return <PreviewSkeleton label={t("attachment.loading")} />;
      if (kind === "pdf") return <PdfPreview bytes={bytes} />;
      if (kind === "docx") return <DocxPreview bytes={bytes} />;
      if (kind === "xlsx") return <SpreadsheetPreview bytes={bytes} />;
      if (kind === "pptx") return <SlidesPreview bytes={bytes} />;
      return <TextPreview name={name} bytes={bytes} viewMode={viewMode} />;
    }
    if (kind === "audio" || kind === "video") {
      const openLabel = transport.capabilities().openExternalUrl
        ? t("attachment.openExternal")
        : t("attachment.openTab");
      const onOpen =
        path || file || content !== undefined
          ? () => {
              void transport
                .openInNewTab({ path, file, text: content, name, mime })
                .catch((openError: unknown) => {
                  const blocked =
                    openError instanceof HarnessError && openError.code === "popup_blocked";
                  toast.error(
                    blocked
                      ? t("attachment.popupBlocked")
                      : openError instanceof Error
                        ? openError.message
                        : t("attachment.unreadable"),
                  );
                });
            }
          : undefined;
      const playerProps = {
        name,
        onClose: requestClose,
        onOpen,
        onCopy: path ? onCopy : undefined,
        copied,
        openLabel,
      };
      if (kind === "audio") {
        if (usesHls && path) return <AudioPlayer path={path} {...playerProps} />;
        return media.src ? (
          <AudioPlayer src={media.src} onSrcError={media.onError} {...playerProps} />
        ) : (
          <div className="attachment-preview-note">{t("attachment.noSource")}</div>
        );
      }
      if (usesHls && path) return <MediaPlayer path={path} {...playerProps} />;
      return media.src ? (
        <MediaPlayer src={media.src} onSrcError={media.onError} {...playerProps} />
      ) : (
        <div className="attachment-preview-note">{t("attachment.noSource")}</div>
      );
    }
    if (kind === "image" && media.src) {
      return (
        <ImageZoomStage
          src={media.src}
          alt={name}
          embedded
          active={active}
          onError={media.onError}
        />
      );
    }
    return (
      <div className="attachment-preview-file">
        <SourceGlyph kind={kind} />
        <span className="attachment-preview-file-name">{name}</span>
        <span className="attachment-preview-file-meta">
          {extensionOf(name).toUpperCase() || t("common.file")}
          {size ? ` · ${formatBytes(size)}` : ""}
        </span>
        {unsupportedArchive ? (
          <span className="attachment-preview-file-note">
            {t("attachment.archiveUnsupported")}
          </span>
        ) : null}
      </div>
    );
  })();

  const htmlView =
    canSwitchView &&
    viewMode === "preview" &&
    (HTML_PREVIEW_EXTENSIONS.has(extension) || SVG_PREVIEW_EXTENSIONS.has(extension));

  const card = (
    <div
      ref={cardRef}
      className="attachment-preview-card"
      data-kind={kind}
      role={isPane ? undefined : "dialog"}
      aria-modal={isPane ? undefined : "true"}
      aria-label={name}
    >
      <header
        className="attachment-preview-head"
        ref={headRef}
        hidden={kind === "audio" || kind === "video"}
      >
        <span className="attachment-preview-title" title={name}>
          {name}
        </span>
        {size ? <span className="attachment-preview-size">{formatBytes(size)}</span> : null}
        {canSwitchView ? (
          <div
            className="attachment-preview-modes"
            role="group"
            aria-label={`${t("common.preview")} / ${t("common.code")}`}
          >
            <button
              type="button"
              className="attachment-preview-mode"
              aria-pressed={viewMode === "preview"}
              onClick={() => setViewMode("preview")}
            >
              {t("common.preview")}
            </button>
            <button
              type="button"
              className="attachment-preview-mode"
              aria-pressed={viewMode === "code"}
              onClick={() => setViewMode("code")}
            >
              {t("common.code")}
            </button>
          </div>
        ) : null}
        {path || file || content !== undefined ? (
          <button
            type="button"
            className="attachment-preview-action"
            aria-label={
              transport.capabilities().openExternalUrl
                ? t("attachment.openExternal")
                : t("attachment.openTab")
            }
            title={
              transport.capabilities().openExternalUrl
                ? t("attachment.openExternal")
                : t("attachment.openTab")
            }
            onClick={() => {
              void transport
                .openInNewTab({ path, file, text: content, name, mime })
                .catch((error: unknown) => {
                  const blocked =
                    error instanceof HarnessError && error.code === "popup_blocked";
                  toast.error(
                    blocked
                      ? t("attachment.popupBlocked")
                      : error instanceof Error
                        ? error.message
                        : t("attachment.unreadable"),
                  );
                });
            }}
          >
            <ExternalLink size={14} strokeWidth={1.8} aria-hidden="true" />
            <span>
              {transport.capabilities().openExternalUrl
                ? t("attachment.openExternal")
                : t("attachment.openTab")}
            </span>
          </button>
        ) : null}
        {path ? (
          <button
            type="button"
            className="attachment-preview-action"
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
        {isPane ? null : (
          <button
            ref={closeRef}
            type="button"
            className="attachment-preview-close"
            aria-label={t("attachment.closePreview")}
            title={t("common.close")}
            onClick={requestClose}
          >
            <X size={15} strokeWidth={1.9} aria-hidden="true" />
          </button>
        )}
      </header>
      <div
        className="attachment-preview-body"
        data-kind={kind}
        data-view={htmlView ? "html" : undefined}
      >
        {body}
      </div>
    </div>
  );

  if (isPane) {
    return (
      <div ref={overlayRef} className="attachment-preview-pane">
        {card}
      </div>
    );
  }

  return createPortal(
    <div
      ref={overlayRef}
      className="attachment-preview-overlay"
      onMouseDown={(event) => {
        if (event.target !== event.currentTarget) return;
        requestClose();
      }}
    >
      {card}
    </div>,
    dialogPortalTarget(),
  );
}
