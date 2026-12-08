import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { FileCode2, FileImage, FileText, X } from "lucide-react";
import { useLocale } from "../../lib/locale";
import {
  FilePreview,
  extensionOf,
  formatBytes,
  isImageFile,
} from "../FilePreview";
import { ImageLightbox } from "../ImageLightbox";

/** The code extensions that earn a code glyph instead of a generic file one. */
const CODE_EXTENSIONS = new Set([
  "ts", "tsx", "js", "jsx", "rs", "py", "go", "java", "c", "cc", "cpp", "h", "hpp",
  "cs", "rb", "php", "swift", "kt", "sh", "ps1", "css", "scss", "html", "json",
  "toml", "yaml", "yml", "md",
]);

function FileGlyph({ file, size = 12 }: { file: File; size?: number }) {
  if (isImageFile(file)) return <FileImage size={size} strokeWidth={1.7} aria-hidden="true" />;
  if (CODE_EXTENSIONS.has(extensionOf(file.name))) {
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
  onPreview: (file: File) => void;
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
        onClick={() => onPreview(file)}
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

  const openPreview = (file: File, url = "") => {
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
          <FilePreview
            name={preview.file.name}
            size={preview.file.size}
            file={preview.file}
            mime={preview.file.type}
            onClose={() => setPreview(null)}
          />
        )
      ) : null}
    </>
  );
}
