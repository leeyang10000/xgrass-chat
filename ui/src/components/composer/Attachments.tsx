import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { FileCode2, FileImage, FileText, X } from "lucide-react";
import { useLocale } from "../../lib/locale";
import { ImageLightbox } from "../ImageLightbox";

const IMAGE_EXTENSIONS = new Set([
  "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "avif",
]);

const TEXT_EXTENSIONS = new Set([
  "txt", "md", "markdown", "json", "jsonc", "toml", "yaml", "yml", "xml",
  "csv", "tsv", "log", "ini", "conf", "cfg", "env", "html", "htm", "css",
  "scss", "less", "js", "jsx", "ts", "tsx", "mjs", "cjs", "vue", "svelte",
  "py", "rs", "go", "java", "kt", "kts", "c", "cc", "cpp", "h", "hpp",
  "cs", "rb", "php", "swift", "sh", "bash", "zsh", "ps1", "bat", "sql",
]);

function extensionOf(name: string): string {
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

function isTextFile(file: File): boolean {
  return (
    file.type.startsWith("text/") ||
    file.type.includes("json") ||
    file.type.includes("xml") ||
    TEXT_EXTENSIONS.has(extensionOf(file.name))
  );
}

function FileGlyph({ file, size = 12 }: { file: File; size?: number }) {
  if (isImageFile(file)) return <FileImage size={size} strokeWidth={1.7} aria-hidden="true" />;
  if (TEXT_EXTENSIONS.has(extensionOf(file.name))) {
    return <FileCode2 size={size} strokeWidth={1.7} aria-hidden="true" />;
  }
  return <FileText size={size} strokeWidth={1.7} aria-hidden="true" />;
}

/** One image tile with a translucent remove button over its top-right corner. */
function ImageAttachment({
  file,
  onPreview,
  onRemove,
}: {
  file: File;
  onPreview: (file: File, url: string) => void;
  onRemove: (file: File) => void;
}) {
  const { t } = useLocale();
  const [url, setUrl] = useState("");

  useEffect(() => {
    const next = URL.createObjectURL(file);
    setUrl(next);
    return () => URL.revokeObjectURL(next);
  }, [file]);

  return (
    <div className="attachment-thumb">
      <button
        type="button"
        className="attachment-thumb-open"
        title={t("attachment.previewName", { name: file.name })}
        aria-label={t("attachment.previewName", { name: file.name })}
        disabled={!url}
        onClick={() => url && onPreview(file, url)}
      >
        {url ? <img src={url} alt={file.name} /> : null}
      </button>
      <button
        type="button"
        className="attachment-thumb-remove"
        aria-label={t("attachment.removeName", { name: file.name })}
        title={t("common.remove")}
        onClick={() => onRemove(file)}
      >
        <X size={12} strokeWidth={2.2} aria-hidden="true" />
      </button>
    </div>
  );
}

function FileAttachment({
  file,
  onPreview,
  onRemove,
}: {
  file: File;
  onPreview: (file: File, url: string) => void;
  onRemove: (file: File) => void;
}) {
  const { t } = useLocale();
  const extension = extensionOf(file.name).toUpperCase();
  return (
    <span className="attachment-file">
      <button
        type="button"
        className="attachment-file-open"
        title={t("attachment.previewName", { name: file.name })}
        aria-label={t("attachment.previewName", { name: file.name })}
        onClick={() => onPreview(file, "")}
      >
        <span className="attachment-file-icon">
          <FileGlyph file={file} size={22} />
        </span>
        <span className="attachment-file-body">
          <span className="attachment-file-name">{file.name}</span>
          <span className="attachment-file-meta">
            {extension || t("common.file")} {formatBytes(file.size)}
          </span>
        </span>
      </button>
      <button
        type="button"
        className="attachment-remove"
        aria-label={t("attachment.removeName", { name: file.name })}
        title={t("common.remove")}
        onClick={() => onRemove(file)}
      >
        <X size={12} strokeWidth={2.2} aria-hidden="true" />
      </button>
    </span>
  );
}

/** A simple preview: image, short text contents, or a file-name card. */
function AttachmentPreview({
  file,
  url,
  onClose,
}: {
  file: File;
  url: string;
  onClose: () => void;
}) {
  const { t } = useLocale();
  const [text, setText] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const cancelled = useRef(false);
  const image = isImageFile(file);
  const textFile = !image && isTextFile(file);

  useEffect(() => {
    cancelled.current = false;
    if (!textFile) return;
    setLoading(true);
    void file
      .text()
      .then((value) => {
        if (cancelled.current) return;
        setText(value.length > 40000 ? `${value.slice(0, 40000)}\n\n…` : value);
      })
      .catch(() => {
        if (!cancelled.current) setText(null);
      })
      .finally(() => {
        if (!cancelled.current) setLoading(false);
      });
    return () => {
      cancelled.current = true;
    };
  }, [file, textFile]);

  useEffect(() => {
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    document.addEventListener("keydown", handleKey);
    return () => document.removeEventListener("keydown", handleKey);
  }, [onClose]);

  return (
    <div
      className="attachment-preview-overlay"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        className="attachment-preview-card"
        role="dialog"
        aria-modal="true"
        aria-label={file.name}
      >
        <header className="attachment-preview-head">
          <span className="attachment-preview-title" title={file.name}>
            {file.name}
          </span>
          <span className="attachment-preview-size">{formatBytes(file.size)}</span>
          <button
            type="button"
            className="attachment-preview-close"
            aria-label={t("attachment.closePreview")}
            title={t("common.close")}
            onClick={onClose}
          >
            <X size={15} strokeWidth={1.9} aria-hidden="true" />
          </button>
        </header>
        <div className="attachment-preview-body" data-kind={image ? "image" : textFile ? "text" : "file"}>
          {image && url ? (
            <img className="attachment-preview-image" src={url} alt={file.name} />
          ) : textFile ? (
            loading ? (
              <div className="attachment-preview-note">{t("attachment.reading")}</div>
            ) : text !== null ? (
              <pre className="attachment-preview-text">{text}</pre>
            ) : (
              <div className="attachment-preview-note">{t("attachment.unreadable")}</div>
            )
          ) : (
            <div className="attachment-preview-file">
              <FileGlyph file={file} size={34} />
              <span className="attachment-preview-file-name">{file.name}</span>
              <span className="attachment-preview-file-meta">
                {extensionOf(file.name).toUpperCase() || t("common.file")} · {formatBytes(file.size)}
              </span>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

/** The pending-file rail above the input, aligned with the harness composer. */
export function Attachments({
  files,
  onRemove,
}: {
  files: File[];
  onRemove: (file: File) => void;
}) {
  const { t } = useLocale();
  const [preview, setPreview] = useState<{ file: File; url: string } | null>(null);
  const railRef = useRef<HTMLDivElement>(null);
  const countRef = useRef<number | null>(null);
  const itemKeys = useMemo(
    () => files.map((file) => `${file.name}-${file.size}-${file.lastModified}`),
    [files],
  );

  // The rail scrolls horizontally only: a vertical wheel becomes a horizontal
  // step instead of scrolling the conversation behind the composer. React's
  // root wheel listener is passive, so this needs a native non-passive one.
  useEffect(() => {
    const rail = railRef.current;
    if (!rail) return;
    const onWheel = (event: WheelEvent) => {
      if (event.deltaY === 0) return;
      const scale =
        event.deltaMode === WheelEvent.DOM_DELTA_LINE
          ? 16
          : event.deltaMode === WheelEvent.DOM_DELTA_PAGE
            ? rail.clientWidth
            : 1;
      event.preventDefault();
      rail.scrollBy({
        left:
          event.deltaX !== 0
            ? event.deltaX * scale
            : Math.sign(event.deltaY) * Math.min(Math.abs(event.deltaY) * scale, 60),
        behavior: "auto",
      });
    };
    rail.addEventListener("wheel", onWheel, { passive: false });
    return () => rail.removeEventListener("wheel", onWheel);
  }, []);

  // A newly added attachment lands at the rail's end: reveal it.
  useLayoutEffect(() => {
    const rail = railRef.current;
    const grew = countRef.current !== null && files.length > countRef.current;
    countRef.current = files.length;
    if (rail && grew) rail.scrollLeft = rail.scrollWidth;
  }, [files.length]);

  // Removing the previewed file revokes its object URL; close the overlay
  // instead of leaving a broken image behind.
  useEffect(() => {
    if (preview && !files.includes(preview.file)) setPreview(null);
  }, [files, preview]);

  const openPreview = (file: File, url: string) => {
    setPreview({ file, url });
  };

  return (
    <>
      <div ref={railRef} className="attachment-list" aria-label={t("attachment.pending")}>
        {files.map((file, index) =>
          isImageFile(file) ? (
            <ImageAttachment
              key={itemKeys[index]}
              file={file}
              onPreview={openPreview}
              onRemove={onRemove}
            />
          ) : (
            <FileAttachment
              key={itemKeys[index]}
              file={file}
              onPreview={openPreview}
              onRemove={onRemove}
            />
          ),
        )}
      </div>
      {preview ? (
        isImageFile(preview.file) && preview.url ? (
          <ImageLightbox
            src={preview.url}
            alt={preview.file.name}
            onClose={() => setPreview(null)}
          />
        ) : (
          <AttachmentPreview
            file={preview.file}
            url={preview.url}
            onClose={() => setPreview(null)}
          />
        )
      ) : null}
    </>
  );
}
